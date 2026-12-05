//! Usage for the agents besides Claude.
//!
//! - Antigravity: `agy usage --json`, the CLI's own quota report (no model call).
//! - OpenCode: `opencode stats --json` for the last 30 days of tokens, cost and
//!   models, and, when an OpenCode Go API key is stored, the Go plan's limits
//!   from the endpoint the Electron app uses (`openCodeUsageLimits.ts`).

use crate::usage::{Window, get_with_token, parse_iso};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

/// A CLI on `PATH` or in the usual per-user folders.
fn find(name: &str) -> Option<PathBuf> {
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME") {
        for rel in [".local/bin", ".opencode/bin", ".bun/bin", ".npm-global/bin"] {
            path.push(':');
            path.push_str(&Path::new(&home).join(rel).to_string_lossy());
        }
    }
    crate::sandbox::find_in_path(name, &path)
}

async fn json_of(bin: &str, args: &[&str]) -> Result<Value> {
    let program = find(bin).with_context(|| format!("The `{bin}` CLI was not found"))?;
    let run = Command::new(program).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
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
