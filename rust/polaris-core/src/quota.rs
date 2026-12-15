//! Usage for the agents besides Claude.
//!
//! - Antigravity: `agy usage --json`, the CLI's own quota report (no model call).
//! - OpenCode: `opencode stats --json` for the last 30 days of tokens, cost and
//!   models, and, when an OpenCode Go API key is stored, the Go plan's limits
//!   from the endpoint the Electron app uses (`openCodeUsageLimits.ts`).
//! - Codex: `codex app-server`'s `account/rateLimits/read`, as the Electron app's
//!   provider probe does (`CodexProvider.ts`); Codex asks OpenAI itself.

use crate::usage::{Window, get_with_token, parse_iso};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::PathBuf;
use std::time::Duration;

/// A CLI on `PATH` or in the usual per-user folders.
fn find(name: &str) -> Option<PathBuf> {
    let home = crate::platform::home();
    let path = crate::platform::join_path(&std::env::var("PATH").unwrap_or_default(), [".local/bin", ".opencode/bin", ".bun/bin", ".npm-global/bin"].map(|rel| home.join(rel)));
    crate::sandbox::find_in_path(name, &path)
}

async fn json_of(bin: &str, args: &[&str]) -> Result<Value> {
    let program = find(bin).with_context(|| format!("The `{bin}` CLI was not found"))?;
    let run = crate::platform::acmd(program).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    let out = tokio::time::timeout(Duration::from_secs(45), run).await.with_context(|| format!("`{bin}` did not answer in time"))??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("`{bin}` failed: {}", crate::provider::short(err.trim(), 160));
    }
    serde_json::from_slice(&out.stdout).with_context(|| format!("`{bin}` printed something unexpected; it may need an update or a sign-in"))
}

pub async fn antigravity() -> Result<Vec<Window>> {
    parse_antigravity(&json_of("agy", &["usage", "--json"]).await?)
}

pub fn parse_antigravity(v: &Value) -> Result<Vec<Window>> {
    let mut windows = vec![];
    for group in v["command"]["data"]["groups"].as_array().into_iter().flatten() {
        let name = group["name"].as_str().unwrap_or("Models").trim_end_matches(" Models").trim_end_matches(" models");
        for b in group["buckets"].as_array().into_iter().flatten() {
            let Some(left) = b["remaining_fraction"].as_f64() else { continue };
            let span = match b["window"].as_str() {
                Some("5h") => "Session (5 h)",
                Some("weekly") => "Weekly",
                _ => b["name"].as_str().unwrap_or("Limit"),
            };
            windows.push(Window {
                label: format!("{} · {span}", name.replace("Claude and GPT", "Claude/GPT")),
                used: ((1.0 - left) * 100.0).clamp(0.0, 100.0) as f32,
                // An untouched bucket reports the epoch: no reset to show.
                resets_at: b["reset_time"].as_str().and_then(|s| parse_iso(&s.replace('Z', "+00:00"))).filter(|t| *t > 0),
            });
        }
    }
    if windows.is_empty() {
        bail!("Antigravity reported no limits. Run `agy` once and sign in.");
    }
    Ok(windows)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenCode {
    pub sessions: u64,
    pub tokens: u64,
    pub cached: u64,
    pub cost: f64,
    /// (provider/model, steps, tokens), busiest first.
    pub models: Vec<(String, u64, u64)>,
    /// OpenCode Go plan limits; empty without a Go key or subscription.
    pub go: Vec<Window>,
}

fn tokens(v: &Value) -> u64 {
    ["input", "output", "reasoning"].iter().filter_map(|k| v[*k].as_u64()).sum()
}

pub fn parse_opencode(v: &Value) -> Result<OpenCode> {
    if !v["tokens"].is_object() {
        bail!("OpenCode reported no statistics");
    }
    let mut models: Vec<(String, u64, u64)> = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            let id = format!("{}/{}", m["model"]["providerID"].as_str().unwrap_or("?"), m["model"]["id"].as_str().unwrap_or("?"));
            (id, m["steps"].as_u64().unwrap_or(0), tokens(&m["tokens"]))
        })
        .collect();
    models.sort_by_key(|m| std::cmp::Reverse(m.2));
    Ok(OpenCode {
        sessions: v["sessions"].as_u64().unwrap_or(0),
        tokens: tokens(&v["tokens"]),
        cached: v["tokens"]["cache"]["read"].as_u64().unwrap_or(0),
        cost: v["cost"].as_f64().unwrap_or(0.0),
        models,
        go: vec![],
    })
}

/// The OpenCode Go API key, from where OpenCode keeps it.
fn go_key() -> Option<String> {
    let data = crate::import::opencode_data_dir();
    let api = |v: &Value| (v["type"] == "api" || v["type"] == "key").then(|| v["key"].as_str().map(str::to_owned)).flatten();
    let stored = std::fs::read_to_string(data.join("auth.json")).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
    if let Some(k) = stored.as_ref().and_then(|v| api(&v["opencode-go"])) {
        return Some(k);
    }
    let db = rusqlite::Connection::open_with_flags(data.join("opencode.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok();
    let from_db = db.and_then(|c| {
        c.query_row("select value from credential where integration_id = 'opencode-go' order by active desc, time_updated desc limit 1", [], |r| r.get::<_, String>(0)).ok()
    });
    from_db
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| api(&v))
        .or_else(|| std::env::var("OPENCODE_API_KEY").ok().filter(|k| !k.trim().is_empty()))
}

pub fn parse_go(body: &str) -> Vec<Window> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    [("rolling", "Go · Session"), ("weekly", "Go · Weekly"), ("monthly", "Go · Monthly")]
        .iter()
        .filter_map(|(key, label)| {
            let w = &v["usage"][*key];
            Some(Window {
                label: (*label).to_owned(),
                used: w["percent"].as_f64()?.clamp(0.0, 100.0) as f32,
                resets_at: w["resetsAt"].as_str().and_then(|s| parse_iso(&s.replace('Z', "+00:00"))),
            })
        })
        .collect()
}

pub async fn opencode() -> Result<OpenCode> {
    let mut usage = parse_opencode(&json_of("opencode", &["stats", "--json", "--days", "30", "--models", "--standalone"]).await?)?;
    if let Some(key) = go_key() {
        // A key without a Go subscription answers 403: then there are no limits to show.
        if let Ok((code, body)) = get_with_token(key.trim(), "https://opencode.ai/zen/go/v1/usage", &[], "OpenCode").await
            && code == "200"
        {
            usage.go = parse_go(&body);
        }
    }
    Ok(usage)
}

/// "Session (5 h)", "Weekly", or the window's length.
fn span_label(mins: u64) -> String {
    match mins {
        300 => "Session (5 h)".into(),
        10_080 => "Weekly".into(),
        m if m % 1440 == 0 => format!("{} d", m / 1440),
        m if m % 60 == 0 => format!("{} h", m / 60),
        m => format!("{m} min"),
    }
}

/// The `rateLimits` of `account/rateLimits/read` (or `account/rateLimits/updated`).
pub fn parse_codex(v: &Value) -> Vec<Window> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|k| {
            let w = &v[*k];
            Some(Window {
                label: w["windowDurationMins"].as_u64().map(span_label).unwrap_or_else(|| if *k == "primary" { "Session".into() } else { "Weekly".into() }),
                used: w["usedPercent"].as_f64()?.clamp(0.0, 100.0) as f32,
                resets_at: w["resetsAt"].as_u64().filter(|t| *t > 0),
            })
        })
        .collect()
}

pub async fn codex() -> Result<Vec<Window>> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let program = crate::provider::locate(crate::model::ProviderKind::Codex).context("The `codex` CLI was not found")?;
    let mut child = crate::platform::acmd(program)
        .arg("app-server")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("could not start codex")?;
    let mut stdin = child.stdin.take().context("codex stdin")?;
    let mut lines = BufReader::new(child.stdout.take().context("codex stdout")?).lines();
    let init = serde_json::json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"polaris","title":"Polaris","version":env!("CARGO_PKG_VERSION")}}});
    stdin.write_all(format!("{init}\n").as_bytes()).await?;
    let talk = async {
        while let Some(line) = lines.next_line().await? {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            match msg["id"].as_u64() {
                Some(1) => {
                    stdin.write_all(b"{\"method\":\"initialized\"}\n{\"id\":2,\"method\":\"account/rateLimits/read\",\"params\":null}\n").await?;
                }
                Some(2) => {
                    if let Some(e) = msg.get("error") {
                        bail!("Codex: {}", e["message"].as_str().unwrap_or("usage request failed"));
                    }
                    return Ok(parse_codex(&msg["result"]["rateLimits"]));
                }
                _ => {}
            }
        }
        bail!("Codex closed before it answered")
    };
    let windows = tokio::time::timeout(Duration::from_secs(20), talk).await.context("Codex did not answer the usage request")??;
    let _ = child.kill().await;
    if windows.is_empty() {
        bail!("Codex reported no limits. Sign in with a ChatGPT plan to see them.");
    }
    Ok(windows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn antigravity_buckets_become_windows() {
        let v = json!({"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[
            {"window":"weekly","remaining_fraction":0.49,"reset_time":"2026-12-11T04:43:03Z"},
            {"window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"}]}]}}});
        let w = parse_antigravity(&v).unwrap();
        assert_eq!(w[0].label, "Gemini · Weekly");
        assert!((w[0].used - 51.0).abs() < 0.01 && w[0].resets_at.is_some());
        assert_eq!((w[1].used, w[1].resets_at), (0.0, None));
        assert!(parse_antigravity(&json!({})).is_err());
    }

    #[test]
    fn codex_rate_limits() {
        let v = json!({"limitId":"codex","primary":{"usedPercent":61,"windowDurationMins":300,"resetsAt":1777429830},
            "secondary":{"usedPercent":23,"windowDurationMins":10080,"resetsAt":1777959590},"credits":null});
        let w = parse_codex(&v);
        assert_eq!(w.len(), 2);
        assert_eq!((w[0].label.as_str(), w[0].used, w[0].resets_at), ("Session (5 h)", 61.0, Some(1777429830)));
        assert_eq!((w[1].label.as_str(), w[1].used), ("Weekly", 23.0));
        assert!(parse_codex(&json!({"primary":null})).is_empty());
    }

    #[test]
    fn opencode_stats_and_go_limits() {
        let v = json!({"sessions":2,"cost":0.5,"tokens":{"input":10,"output":5,"reasoning":1,"cache":{"read":100}},
            "models":[{"model":{"id":"m","providerID":"p"},"steps":3,"tokens":{"input":10,"output":5,"reasoning":1}}]});
        let o = parse_opencode(&v).unwrap();
        assert_eq!((o.sessions, o.tokens, o.cached, o.models[0].clone()), (2, 16, 100, ("p/m".into(), 3, 16)));
        let go = parse_go(r#"{"usage":{"rolling":{"percent":12,"resetsAt":"2026-12-11T04:43:03.000Z"}}}"#);
        assert_eq!((go.len(), go[0].used), (1, 12.0));
        assert!(go[0].resets_at.is_some());
    }
}
