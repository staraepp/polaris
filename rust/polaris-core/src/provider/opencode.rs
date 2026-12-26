//! OpenCode: `opencode run --format json`, one JSON event per line on stdout.
//! One process per turn; the conversation continues with `--session <id>`.
//! A stopped turn gets SIGTERM, not SIGKILL: OpenCode 2.x marks a session as running
//! while a turn is going, and resumes every session still marked that way the next time
//! its server starts, so a killed turn would start again on its own later.

use super::{AgentEvent, TurnRequest, short};
use anyhow::{Context, Result};
use serde_json::Value;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;

/// The catalog entry that means "let OpenCode pick its configured model".
pub const DEFAULT_MODEL: &str = "default";

/// `opencode --version` → whether it is 2.0 or newer, whose `run` differs.
pub(crate) fn is_v2(version: &str) -> bool {
    let major = version.split_whitespace().last().unwrap_or_default().trim_start_matches('v').split('.').next().unwrap_or_default();
    major.parse::<u32>().is_ok_and(|m| m >= 2)
}

/// Read variants from the installed CLI, with a bounded probe so discovery can finish offline.
pub async fn refresh_variants(program: &std::path::Path, version: &str) {
    let mut cmd = crate::platform::acmd(program);
    let v2 = is_v2(version);
    if v2 {
        cmd.args(["api", "GET", "/api/model"]);
    } else {
        cmd.args(["models", "--verbose"]);
    }
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    let Ok(Ok(output)) = tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await else { return };
    if !output.status.success() {
        return;
    }
    if v2 {
        if let Ok(catalog) = serde_json::from_slice(&output.stdout) {
            crate::catalog::set_opencode_variants(&catalog);
        }
    } else {
        let catalog = verbose_catalog(&String::from_utf8_lossy(&output.stdout));
        crate::catalog::set_opencode_variants(&catalog);
    }
}

/// OpenCode 1.x prints each qualified model id followed by its JSON record.
fn verbose_catalog(output: &str) -> Value {
    let mut data = vec![];
    let mut rest = output.trim_start();
    while let Some((heading, tail)) = rest.split_once('\n') {
        rest = tail.trim_start();
        let Some((provider, id)) = heading.trim().split_once('/') else { continue };
        if heading.trim().contains(char::is_whitespace) {
            continue;
        }
        let mut stream = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
        let Some(Ok(model)) = stream.next() else { continue };
        rest = rest[stream.byte_offset()..].trim_start();
        let variants: Vec<_> = model["variants"].as_object().into_iter().flatten()
            .filter(|(_, value)| value["disabled"].as_bool() != Some(true))
            .map(|(id, _)| serde_json::json!({"id": id})).collect();
        data.push(serde_json::json!({"providerID": provider, "id": id, "variants": variants}));
    }
    serde_json::json!({"data": data})
}

fn args(req: &TurnRequest, v2: bool) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = vec!["run".into(), "--format".into(), "json".into()];
    // 2.x runs turns in a background service by default, which would sit outside
    // the sandbox and ignore this turn's permissions.
    if v2 {
        a.push("--standalone".into());
    }
    if let Some(id) = &req.session_id {
        a.push("--session".into());
        a.push(id.into());
    }
    // OpenCode's "variant" is its reasoning effort; only the ends are portable across models.
    let effort = req.effort.as_deref().filter(|&level| level != DEFAULT_MODEL);
    if let Some(m) = req.model.as_deref().filter(|m| *m != DEFAULT_MODEL) {
        a.push("--model".into());
        a.push(match effort.filter(|_| v2) {
            Some(v) => format!("{m}#{v}").into(),
            None => m.into(),
        });
    }
    if let Some(v) = effort.filter(|_| !v2) {
        a.push("--variant".into());
        a.push(v.into());
    }
    let prompt = crate::attachment::prompt_with_paths(&req.prompt, &req.attachments);
    a.push("--".into());
    a.push(prompt.into());
    a
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let program = super::program(req)
        .context("`opencode` was not found on PATH. Install OpenCode first.")?;
    let mut probe = match &req.remote {
        Some(r) => crate::remote::command(r, "opencode", &["--version".into()], &[], &req.project_dir.to_string_lossy())?,
        None => {
            let mut c = crate::platform::acmd(&program);
            c.arg("--version");
            c
        }
    };
    let version = probe.stdin(Stdio::null()).output().await;
    let v2 = version.is_ok_and(|o| is_v2(&String::from_utf8_lossy(&o.stdout)));
    let mut cmd = super::spawn_command(req, &program, &args(req, v2), &[("OPENCODE_CONFIG_CONTENT", req.access.opencode_permission().to_string())])?;
    let started_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
    let mut turn = Turn(Some(cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start opencode")?));
    let child = turn.0.as_mut().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        stderr.read_to_string(&mut s).await.ok();
        s
    });
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut session = None;
    let mut errored = false;
    let mut step_used = None;
    let mut started = std::collections::HashSet::new();

    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if session.is_none() {
            if let Some(id) = msg["sessionID"].as_str() {
                session = Some(id.to_owned());
                let _ = tx.send(AgentEvent::Session(id.to_owned()));
            }
        }
        let part = &msg["part"];
        match msg["type"].as_str() {
            Some("text") => {
                let t = part["text"].as_str().unwrap_or_default();
                if !t.is_empty() {
                    let _ = tx.send(AgentEvent::Text(t.to_owned()));
                }
            }
            Some("reasoning") => {
                let t = part["text"].as_str().unwrap_or_default();
                if !t.is_empty() {
                    let _ = tx.send(AgentEvent::Thinking(t.to_owned()));
                }
            }
            Some("tool_use") => {
                let id = part["callID"].as_str().or(part["id"].as_str()).unwrap_or_default().to_owned();
                let state = &part["state"];
                if started.insert(id.clone()) {
                    let name = tool_name(part["tool"].as_str().unwrap_or("tool"));
                    let _ = tx.send(AgentEvent::ToolUse { id: id.clone(), name, summary: summary(&state["input"]) });
                }
                match state["status"].as_str() {
                    Some("completed") => {
                        let out = state["output"].as_str().unwrap_or_default().to_owned();
                        let _ = tx.send(AgentEvent::ToolResult { id, output: out, is_error: false });
                    }
                    Some("error") => {
                        let out = state["error"].as_str().unwrap_or_default().to_owned();
                        let _ = tx.send(AgentEvent::ToolResult { id, output: out, is_error: true });
                    }
                    _ => {}
                }
            }
            Some("step_finish") => {
                let tokens = &part["tokens"];
                if let Some(AgentEvent::Context { used, window }) = step_context(tokens) {
                    step_used = used;
                    let _ = tx.send(AgentEvent::Context { used, window });
                }
                let model = req.model.clone().filter(|m| m != DEFAULT_MODEL).unwrap_or_else(|| "opencode".into());
                let _ = tx.send(AgentEvent::Cost {
                    model,
                    cost_usd: part["cost"].as_f64().unwrap_or(0.0),
                    input_tokens: tokens["input"].as_u64().unwrap_or(0),
                    output_tokens: tokens["output"].as_u64().unwrap_or(0),
                });
            }
            Some("error") => {
                errored = true;
                let e = &msg["error"];
                let m = e["data"]["message"].as_str().or(e["message"].as_str()).or(e["name"].as_str()).unwrap_or("opencode reported an error");
                let _ = tx.send(AgentEvent::Error(short(m, 400)));
            }
            _ => {}
        }
    }
    let status = child.wait().await?;
    if !status.success() && !errored {
        let err = err_task.await.unwrap_or_default();
        let m = if err.trim().is_empty() { format!("opencode exited with {status}") } else { short(err.trim(), 400) };
        let _ = tx.send(AgentEvent::Error(m));
    }
    if status.success() && !errored && v2 && req.remote.is_none()
        && let Some(session) = session
        && let Some((latest, cache_hit)) = session_context(&crate::import::opencode_data_dir().join("opencode.db"), &session, started_at)
        && let Some(AgentEvent::Context { used: Some(used), .. }) = step_context(&latest["tokens"])
    {
        let model = &latest["model"];
        let window = model_window(&program, &req.project_dir, model).await;
        let _ = tx.send(AgentEvent::OpenCodeContext { used: step_used.unwrap_or(used), window, cache_hit });
    }
    Ok(())
}

/// The turn's process. Dropped before it exits (the turn was stopped), it is asked to stop
/// so OpenCode records the interruption instead of resuming the turn on its next start.
struct Turn(Option<tokio::process::Child>);

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(child) = self.0.take() {
            crate::platform::terminate(child, std::time::Duration::from_secs(5));
        }
    }
}

/// OpenCode 2.x can omit step_finish from stdout. Read completed assistant
/// messages from its local session, newest first, without writing to the database.
fn session_context(path: &std::path::Path, session: &str, started_at: u64) -> Option<(Value, Option<f64>)> {
    let db = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    read_session_context(&db, session, started_at)
}

fn read_session_context(db: &rusqlite::Connection, session: &str, started_at: u64) -> Option<(Value, Option<f64>)> {
    let mut stmt = db.prepare("select data from session_message where session_id = ?1 and type = 'assistant' order by seq desc").ok()?;
    let rows = stmt.query_map([session], |row| row.get::<_, String>(0)).ok()?;
    let mut latest = None;
    let (mut prompt, mut read) = (0.0, 0.0);
    for row in rows {
        let Ok(message) = serde_json::from_str::<Value>(&row.ok()?) else { continue };
        let tokens = &message["tokens"];
        let Some(input) = tokens["input"].as_u64() else { continue };
        let cached = tokens["cache"]["read"].as_u64().unwrap_or_default() as f64;
        read += cached;
        prompt += input as f64 + cached + tokens["cache"]["write"].as_u64().unwrap_or_default() as f64;
        if latest.is_none() && message["time"]["created"].as_u64().is_some_and(|created| created >= started_at) {
            latest = Some(message);
        }
    }
    Some((latest?, (prompt > 0.0).then(|| 100.0 * read / prompt)))
}

async fn model_window(program: &std::path::Path, dir: &std::path::Path, model: &Value) -> Option<u64> {
    let mut cmd = crate::platform::acmd(program);
    cmd.current_dir(dir).args(["api", "GET", "/api/model"]).stdin(Stdio::null()).kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(5), cmd.output()).await.ok()?.ok()?;
    if !output.status.success() {
        return None;
    }
    context_limit(&serde_json::from_slice(&output.stdout).ok()?, model)
}

fn context_limit(catalog: &Value, model: &Value) -> Option<u64> {
    let provider = model["providerID"].as_str()?;
    let id = model["id"].as_str()?;
    catalog["data"].as_array()?.iter()
        .find(|entry| entry["providerID"].as_str() == Some(provider) && entry["id"].as_str() == Some(id))?
        ["limit"]["context"].as_u64().filter(|&n| n > 0)
}

/// Each step reports its own context, including cached tokens. Do not sum steps.
fn step_context(tokens: &Value) -> Option<AgentEvent> {
    let used = tokens["total"].as_u64().filter(|&total| total > 0).or_else(|| {
        let input = tokens["input"].as_u64()?;
        Some(
            input.saturating_add(tokens["output"].as_u64().unwrap_or(0))
                .saturating_add(tokens["reasoning"].as_u64().unwrap_or(0))
                .saturating_add(tokens["cache"]["read"].as_u64().unwrap_or(0))
                .saturating_add(tokens["cache"]["write"].as_u64().unwrap_or(0)),
        )
    })?;
    Some(AgentEvent::Context { used: Some(used), window: None })
}

/// OpenCode's lowercase tool ids, shown under the names the other drivers use.
fn tool_name(tool: &str) -> String {
    match tool {
        "bash" | "shell" => "Bash".into(),
        "edit" | "write" | "patch" => "Edit".into(),
        "read" => "Read".into(),
        "grep" => "Grep".into(),
        "glob" => "Glob".into(),
        other => other.to_owned(),
    }
}

fn summary(input: &Value) -> String {
    for key in ["command", "filePath", "pattern", "path", "url", "description"] {
        if let Some(s) = input[key].as_str() {
            return short(s, 160);
        }
    }
    if input.is_null() { String::new() } else { short(&input.to_string(), 120) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_and_summaries() {
        assert_eq!(tool_name("bash"), "Bash");
        assert_eq!(tool_name("webfetch"), "webfetch");
        assert_eq!(summary(&json!({"command":"ls -la"})), "ls -la");
        assert_eq!(summary(&Value::Null), "");
    }

    #[test]
    fn version_two_runs_standalone() {
        assert!(is_v2("opencode v2.4.5\n") && is_v2("2.0.0") && !is_v2("1.14.2") && !is_v2(""));
    }

    #[test]
    fn sends_exact_variant_and_leaves_default_alone() {
        let mut req = TurnRequest {
            provider: crate::model::ProviderKind::OpenCode,
            model: Some("opencode-go/example".into()),
            effort: Some("none".into()),
            service_tier: None,
            project_dir: ".".into(), prompt: "test".into(), attachments: vec![],
            session_id: None, access: Default::default(), sandbox: false, remote: None, acp: None,
        };
        assert!(args(&req, true).iter().any(|arg| arg == "opencode-go/example#none"));
        assert!(args(&req, false).windows(2).any(|pair| pair[0] == "--variant" && pair[1] == "none"));
        req.effort = Some("default".into());
        assert!(args(&req, true).iter().any(|arg| arg == "opencode-go/example"));
        assert!(!args(&req, false).iter().any(|arg| arg == "--variant"));
    }

    #[test]
    fn reports_step_context_with_cached_tokens() {
        let mut tokens = json!({"input": 100, "output": 20, "reasoning": 10, "cache": {"read": 1000, "write": 50}});
        assert_eq!(step_context(&tokens), Some(AgentEvent::Context { used: Some(1180), window: None }));
        tokens["total"] = json!(1170);
        assert_eq!(step_context(&tokens), Some(AgentEvent::Context { used: Some(1170), window: None }));
        assert_eq!(step_context(&Value::Null), None);
    }

    #[test]
    fn reads_current_context_and_session_cache_rate() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("create table session_message (session_id text, type text, seq integer, data text)").unwrap();
        for (seq, created, input, read, write) in [(1, 100, 50, 30, 20), (2, 200, 60, 40, 0)] {
            let message = json!({"time": {"created": created}, "tokens": {"input": input, "cache": {"read": read, "write": write}}});
            db.execute("insert into session_message values ('session', 'assistant', ?1, ?2)", rusqlite::params![seq, message.to_string()]).unwrap();
        }
        let (latest, rate) = read_session_context(&db, "session", 150).unwrap();
        assert_eq!(step_context(&latest["tokens"]), Some(AgentEvent::Context { used: Some(100), window: None }));
        assert_eq!(rate, Some(35.0));
        assert!(read_session_context(&db, "session", 201).is_none());
    }

    #[test]
    fn looks_up_context_limit_for_the_actual_provider_and_model() {
        let catalog = json!({"data": [
            {"providerID": "opencode", "id": "deepseek", "limit": {"context": 100000}},
            {"providerID": "opencode-go", "id": "deepseek", "limit": {"context": 1000000}}
        ]});
        assert_eq!(context_limit(&catalog, &json!({"providerID": "opencode-go", "id": "deepseek"})), Some(1000000));
        assert_eq!(context_limit(&catalog, &json!({"providerID": "other", "id": "deepseek"})), None);
    }
}
