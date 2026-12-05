//! OpenCode: `opencode run --format json`, one JSON event per line on stdout.
//! One process per turn; the conversation continues with `--session <id>`.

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
    let effort = variant(req.effort.as_deref().unwrap_or(crate::catalog::DEFAULT_LEVEL));
    if let Some(m) = req.model.as_deref().filter(|m| *m != DEFAULT_MODEL) {
        a.push("--model".into());
        a.push(match effort.filter(|_| v2) {
            Some(v) => format!("{m}#{v}").into(),
            None => m.into(),
        });
    }
    let level = req.effort.as_deref().unwrap_or(crate::catalog::DEFAULT_LEVEL);
    if let Some(v) = effort.filter(|_| !v2) {
        a.push("--variant".into());
        a.push(v.into());
    }
    let prompt = crate::attachment::prompt_with_paths(&req.prompt, &req.attachments);
    let prompt = match crate::catalog::effort_args(req.provider, level).1 {
        Some(k) => format!("{k}\n\n{prompt}"),
        None => prompt,
    };
    a.push("--".into());
    a.push(prompt.into());
    a
}

fn variant(level: &str) -> Option<&'static str> {
    match level {
        "low" => Some("low"),
        "medium" => Some("medium"),
        "high" | "ultrathink" => Some("high"),
        "xhigh" | "max" | "ultracode" => Some("max"),
        _ => None,
    }
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let program = super::program(req)
        .context("`opencode` was not found on PATH. Install OpenCode first.")?;
    let mut probe = match &req.remote {
        Some(r) => crate::remote::command(r, "opencode", &["--version".into()], &[], &req.project_dir.to_string_lossy())?,
        None => {
            let mut c = tokio::process::Command::new(&program);
            c.arg("--version");
            c
        }
    };
    let version = probe.stdin(Stdio::null()).output().await;
    let v2 = version.is_ok_and(|o| is_v2(&String::from_utf8_lossy(&o.stdout)));
    let mut cmd = super::spawn_command(req, &program, &args(req, v2), &[("OPENCODE_CONFIG_CONTENT", req.access.opencode_permission().to_string())])?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start opencode")?;
    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        stderr.read_to_string(&mut s).await.ok();
        s
    });
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut session_sent = false;
    let mut errored = false;
    let mut started = std::collections::HashSet::new();

    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if !session_sent {
            if let Some(id) = msg["sessionID"].as_str() {
                session_sent = true;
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
    Ok(())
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
    fn variants() {
        assert_eq!(variant("medium"), Some("medium"));
        assert_eq!(variant("max"), Some("max"));
    }
}
