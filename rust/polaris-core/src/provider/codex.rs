//! Codex: `codex app-server`, JSON-RPC (one JSON object per line) over stdio.
//! One process per turn; the conversation continues with `thread/resume`.

use super::{AgentEvent, TurnRequest, short};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let program = super::program(req)
        .context("`codex` was not found on PATH. Install Codex first.")?;
    let mut cmd = super::spawn_command(req, &program, &["app-server".into()], &[])?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("could not start codex")?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    async fn send(stdin: &mut tokio::process::ChildStdin, v: Value) -> Result<()> {
        let mut s = v.to_string();
        s.push('\n');
        stdin.write_all(s.as_bytes()).await?;
        Ok(stdin.flush().await?)
    }

    send(&mut stdin, json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"polaris","title":"Polaris","version":env!("CARGO_PKG_VERSION")}}})).await?;

    // Codex's own sandbox cannot nest inside ours, so inside bubblewrap it runs
    // unrestricted; outside, it keeps its workspace-write sandbox.
    let sandbox_mode = req.access.codex_sandbox(req.sandbox);
    let cwd = req.project_dir.to_string_lossy().into_owned();

    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };

        // A request from the server (approvals, ...): we run with approvals off,
        // so refuse anything unexpected instead of hanging.
        if msg.get("method").is_some() && msg.get("id").is_some() {
            send(&mut stdin, json!({"id":msg["id"],"error":{"code":-32601,"message":"not supported"}})).await?;
            continue;
        }

        if let Some(err) = msg.get("error") {
            bail!("codex: {}", err["message"].as_str().unwrap_or("request failed"));
        }

        match msg["id"].as_u64() {
            Some(1) => {
                send(&mut stdin, json!({"method":"initialized"})).await?;
                let mut params = json!({
                    "cwd": cwd, "sandbox": sandbox_mode, "approvalPolicy": "never",
                });
                if let Some(m) = &req.model {
                    params["model"] = json!(m);
                }
                let (method, params) = match &req.session_id {
                    Some(id) => {
                        params["threadId"] = json!(id);
                        ("thread/resume", params)
                    }
                    None => ("thread/start", params),
                };
                send(&mut stdin, json!({"id":2,"method":method,"params":params})).await?;
            }
            Some(2) => {
                let id = msg["result"]["thread"]["id"].as_str().context("codex returned no thread id")?;
                let _ = tx.send(AgentEvent::Session(id.to_owned()));
                // Each attachment is named by path; images also go inline as data URLs.
                let prompt = crate::attachment::prompt_with_paths(&req.prompt, &req.attachments);
                let mut turn = json!({
                    "threadId": id,
                    "input":[{"type":"text","text":prompt,"text_elements":[]}],
                });
                for a in req.attachments.iter().filter(|a| a.inline_image()) {
                    turn["input"].as_array_mut().unwrap().push(json!({"type":"image","url":a.data_url()?}));
                }
                if let Some(tier) = &req.service_tier {
                    turn["serviceTier"] = json!(tier);
                }
                let level = req.effort.as_deref().unwrap_or(crate::catalog::DEFAULT_LEVEL);
                if let (Some(e), _) = crate::catalog::effort_args(req.provider, level) {
                    turn["effort"] = json!(e);
                }
                if let (_, Some(k)) = crate::catalog::effort_args(req.provider, level) {
                    turn["input"][0]["text"] = json!(format!("{k}\n\n{prompt}"));
                }
                send(&mut stdin, json!({"id":3,"method":"turn/start","params":turn})).await?;
            }
            _ => {}
        }

        let p = &msg["params"];
        match msg["method"].as_str() {
            Some("item/agentMessage/delta") => {
                let _ = tx.send(AgentEvent::Text(p["delta"].as_str().unwrap_or_default().into()));
            }
            Some("item/reasoning/summaryTextDelta") | Some("item/reasoning/textDelta") => {
                let _ = tx.send(AgentEvent::Thinking(p["delta"].as_str().unwrap_or_default().into()));
            }
            Some("item/started") => {
                if let Some((id, name, summary)) = tool_item(&p["item"]) {
                    let _ = tx.send(AgentEvent::ToolUse { id, name, summary });
                }
            }
            Some("item/completed") => {
                if let Some((id, _, _)) = tool_item(&p["item"]) {
                    let item = &p["item"];
                    let failed = item["status"] == "failed" || item["exitCode"].as_i64().is_some_and(|c| c != 0);
                    let _ = tx.send(AgentEvent::ToolResult {
                        id,
                        output: item["aggregatedOutput"].as_str().unwrap_or_default().to_owned(),
                        is_error: failed,
                    });
                }
            }
            Some("turn/completed") => {
                if p["turn"]["status"] != "failed" {
                    // Codex reports no price here; the turn is still counted under its model.
                    let model = req.model.clone().unwrap_or_else(|| "codex".into());
                    let tokens = &p["turn"]["usage"];
                    let _ = tx.send(AgentEvent::Cost {
                        model,
                        cost_usd: 0.0,
                        input_tokens: tokens["inputTokens"].as_u64().unwrap_or(0),
                        output_tokens: tokens["outputTokens"].as_u64().unwrap_or(0),
                    });
                }
                if p["turn"]["status"] == "failed" {
                    let m = p["turn"]["error"]["message"].as_str().unwrap_or("the turn failed");
                    let _ = tx.send(AgentEvent::Error(m.to_owned()));
                }
                break;
            }
            Some("error") if p["willRetry"] != true => {
                let _ = tx.send(AgentEvent::Error(
                    short(p["error"]["message"].as_str().unwrap_or("codex reported an error"), 400),
                ));
            }
            _ => {}
        }
    }
    drop(stdin);
    let _ = child.kill().await;
    Ok(())
}

/// The signed-in account's models, asked from a short-lived app-server:
/// (`(id, display name)` pairs, the server's default id, per-model reasoning levels).
/// Hidden models are left out by [`crate::catalog::parse_codex_models`]. Pages are followed
/// via `nextCursor`.
pub async fn fetch_models(program: &std::path::Path) -> Result<crate::catalog::CodexModels> {
    let mut cmd = crate::platform::acmd(program);
    cmd.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let mut child = cmd.spawn().context("could not start codex")?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    async fn send(stdin: &mut tokio::process::ChildStdin, v: Value) -> Result<()> {
        let mut s = v.to_string();
        s.push('\n');
        stdin.write_all(s.as_bytes()).await?;
        Ok(stdin.flush().await?)
    }

    send(&mut stdin, json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"polaris","title":"Polaris","version":env!("CARGO_PKG_VERSION")}}})).await?;

    let mut data: Vec<Value> = vec![];
    let mut want = 2u64;
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        if msg.get("method").is_some() && msg.get("id").is_some() {
            send(&mut stdin, json!({"id":msg["id"],"error":{"code":-32601,"message":"not supported"}})).await?;
            continue;
        }
        if let Some(err) = msg.get("error") {
            bail!("codex: {}", err["message"].as_str().unwrap_or("request failed"));
        }
        match msg["id"].as_u64() {
            Some(1) => {
                send(&mut stdin, json!({"method":"initialized"})).await?;
                send(&mut stdin, json!({"id":want,"method":"model/list","params":{}})).await?;
            }
            Some(id) if id == want => {
                if let Some(page) = msg["result"]["data"].as_array() {
                    data.extend(page.iter().cloned());
                }
                match msg["result"]["nextCursor"].as_str().filter(|c| !c.is_empty()) {
                    Some(next) if data.len() < 10_000 => {
                        want += 1;
                        send(&mut stdin, json!({"id":want,"method":"model/list","params":{"cursor":next}})).await?;
                    }
                    _ => break,
                }
            }
            _ => {}
        }
    }
    drop(stdin);
    let _ = child.kill().await;
    if data.is_empty() {
        bail!("codex returned no models");
    }
    Ok(crate::catalog::parse_codex_models(&json!({"data": data})))
}

/// Items that are tool calls rather than chat text: (id, name, summary).
fn tool_item(item: &Value) -> Option<(String, String, String)> {
    let ty = item["type"].as_str()?;
    if matches!(ty, "userMessage" | "agentMessage" | "reasoning" | "plan" | "hookPrompt") {
        return None;
    }
    let id = item["id"].as_str()?.to_owned();
    let summary = match ty {
        "commandExecution" => short(item["command"].as_str().unwrap_or_default(), 160),
        "fileChange" => item["changes"]
            .as_array()
            .map(|c| c.iter().filter_map(|x| x["path"].as_str()).collect::<Vec<_>>().join(", "))
            .map(|s| short(&s, 160))
            .unwrap_or_default(),
        _ => short(&item.to_string(), 120),
    };
    let name = match ty {
        "commandExecution" => "Bash".to_owned(),
        "fileChange" => "Edit".to_owned(),
        other => other.to_owned(),
    };
    Some((id, name, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_items() {
        let cmd = json!({"type":"commandExecution","id":"i1","command":"ls"});
        assert_eq!(tool_item(&cmd), Some(("i1".into(), "Bash".into(), "ls".into())));
        assert!(tool_item(&json!({"type":"agentMessage","id":"i2"})).is_none());
    }
}
