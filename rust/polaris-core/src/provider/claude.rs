//! Claude Code: `claude -p --output-format stream-json`, one process per turn,
//! continued with `--resume <session>`.

use super::{AgentEvent, TurnRequest, short};
use anyhow::{Context, Result};
use serde_json::Value;
use std::ffi::OsString;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::UnboundedSender;

pub fn args(req: &TurnRequest) -> Vec<OsString> {
    let mut a: Vec<OsString> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode",
    ]
    .iter()
    .map(Into::into)
    .collect();
    a.push(req.access.claude_mode().into());
    if let Some(m) = &req.model {
        a.extend(["--model".into(), m.into()]);
    }
    let level = req.effort.as_deref().unwrap_or(crate::catalog::DEFAULT_LEVEL);
    if let Some(e) = crate::catalog::effort_args(req.provider, level).0 {
        a.extend(["--effort".into(), e.into()]);
    }
    if let Some(s) = &req.session_id {
        a.extend(["--resume".into(), s.into()]);
    }
    if !req.attachments.is_empty() {
        // The copies live outside the project; let the agent read them.
        a.extend(["--add-dir".into(), crate::attachment::dir().into()]);
    }
    if req.attachments.iter().any(|x| x.inline_image()) {
        a.extend(["--input-format".into(), "stream-json".into()]);
    }
    a
}

/// The first user message in `--input-format stream-json`: images, then the text.
pub fn user_message(text: &str, attachments: &[crate::attachment::Attachment]) -> Result<String> {
    let mut content: Vec<Value> = vec![];
    for a in attachments.iter().filter(|a| a.inline_image()) {
        content.push(serde_json::json!({
            "type": "image",
            "source": {"type": "base64", "media_type": a.mime, "data": a.base64()?},
        }));
    }
    content.push(serde_json::json!({"type": "text", "text": text}));
    let mut line = serde_json::json!({
        "type": "user",
        "message": {"role": "user", "content": content},
        "parent_tool_use_id": null,
    })
    .to_string();
    line.push('\n');
    Ok(line)
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let program = super::program(req)
        .context("`claude` was not found on PATH. Install Claude Code first.")?;
    let mut cmd = super::spawn_command(req, &program, &args(req), &[])?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start claude")?;

    // The prompt goes over stdin so it can never be mistaken for a flag. A
    // keyword level (ultrathink, ultracode) is a word at its start.
    let keyword = req.effort.as_deref().and_then(|l| crate::catalog::effort_args(req.provider, l).1);
    let mut stdin = child.stdin.take().unwrap();
    // Every attachment is named by path (the agent can open it); images also go inline.
    let prompt = crate::attachment::prompt_with_paths(&req.prompt, &req.attachments);
    if req.attachments.iter().any(|a| a.inline_image()) {
        let text = match keyword {
            Some(k) => format!("{k}\n\n{prompt}"),
            None => prompt,
        };
        stdin.write_all(user_message(&text, &req.attachments)?.as_bytes()).await?;
    } else {
        if let Some(k) = keyword {
            stdin.write_all(format!("{k}\n\n").as_bytes()).await?;
        }
        stdin.write_all(prompt.as_bytes()).await?;
    }
    drop(stdin);

    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut stderr, &mut s).await.ok();
        s
    });

    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut saw_result_error = false;
    while let Some(line) = lines.next_line().await? {
        for ev in parse_line(&line) {
            if matches!(ev, AgentEvent::Error(_)) {
                saw_result_error = true;
            }
            let _ = tx.send(ev);
        }
    }
    let status = child.wait().await?;
    let stderr = err_task.await.unwrap_or_default();
    if !status.success() && !saw_result_error {
        anyhow::bail!("claude exited with {status}: {}", short(&stderr, 400));
    }
    Ok(())
}

/// Turns one stream-json line into events. Text and thinking come from the
/// partial-message deltas; complete `assistant` messages only add tool calls.
pub fn parse_line(line: &str) -> Vec<AgentEvent> {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return vec![];
    };
    let mut out = vec![];
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            if let Some(id) = v["session_id"].as_str() {
                out.push(AgentEvent::Session(id.to_owned()));
            }
            if let Some(m) = v["model"].as_str() {
                out.push(AgentEvent::Model(m.to_owned()));
            }
        }
        Some("result") if v["is_error"].as_bool() != Some(true) => {
            if let Some(models) = v["modelUsage"].as_object().filter(|m| !m.is_empty()) {
                if let Some(window) = models.values().filter_map(|u| u["contextWindow"].as_u64()).max() {
                    out.push(AgentEvent::Context { used: None, window: Some(window) });
                }
                for (model, u) in models {
                    out.push(AgentEvent::Cost {
                        model: model.clone(),
                        cost_usd: u["costUSD"].as_f64().unwrap_or(0.0),
                        input_tokens: u["inputTokens"].as_u64().unwrap_or(0),
                        output_tokens: u["outputTokens"].as_u64().unwrap_or(0),
                    });
                }
            } else if let Some(cost) = v["total_cost_usd"].as_f64() {
                out.push(AgentEvent::Cost {
                    model: "claude".into(),
                    cost_usd: cost,
                    input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
                    output_tokens: v["usage"]["output_tokens"].as_u64().unwrap_or(0),
                });
            }
        }
        Some("stream_event") => {
            let d = &v["event"]["delta"];
            if v["event"]["type"] == "content_block_delta" {
                match d["type"].as_str() {
                    Some("text_delta") => out.push(AgentEvent::Text(str_of(&d["text"]))),
                    Some("thinking_delta") => out.push(AgentEvent::Thinking(str_of(&d["thinking"]))),
                    _ => {}
                }
            }
        }
        Some("assistant") => {
            // How full the context is after this message. Subagents have their own context: skip them.
            let u = &v["message"]["usage"];
            if v["parent_tool_use_id"].is_null() && u.is_object() {
                let used = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"].iter().map(|k| u[*k].as_u64().unwrap_or(0)).sum();
                out.push(AgentEvent::Context { used: Some(used), window: None });
            }
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_use" {
                    out.push(AgentEvent::ToolUse {
                        id: str_of(&block["id"]),
                        name: str_of(&block["name"]),
                        summary: tool_summary(&block["input"]),
                    });
                }
            }
        }
        Some("user") => {
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    out.push(AgentEvent::ToolResult {
                        id: str_of(&block["tool_use_id"]),
                        output: content_text(&block["content"]),
                        is_error: block["is_error"].as_bool().unwrap_or(false),
                    });
                }
            }
        }
        Some("result") if v["is_error"].as_bool() == Some(true) => {
            out.push(AgentEvent::Error(
                v["result"].as_str().unwrap_or("the turn failed").to_owned(),
            ));
        }
        _ => {}
    }
    out
}

fn str_of(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn content_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|i| i["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// One line describing a tool call: the most telling argument.
fn tool_summary(input: &Value) -> String {
    for key in ["command", "file_path", "path", "pattern", "url", "description", "query"] {
        if let Some(s) = input[key].as_str() {
            return short(s, 160);
        }
    }
    short(&input.to_string(), 160)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_model_and_cost() {
        let init = r#"{"type":"system","subtype":"init","session_id":"abc","model":"claude-opus-5-5"}"#;
        assert_eq!(parse_line(init), vec![AgentEvent::Session("abc".into()), AgentEvent::Model("claude-opus-5-5".into())]);
        let res = r#"{"type":"result","is_error":false,"total_cost_usd":0.5,"modelUsage":{"claude-opus-5-5":{"inputTokens":10,"outputTokens":20,"costUSD":0.5}}}"#;
        assert_eq!(
            parse_line(res),
            vec![AgentEvent::Cost { model: "claude-opus-5-5".into(), cost_usd: 0.5, input_tokens: 10, output_tokens: 20 }]
        );
    }

    #[test]
    fn reads_context_use() {
        let msg = r#"{"type":"assistant","parent_tool_use_id":null,"message":{"content":[],"usage":{"input_tokens":5,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":20}}}"#;
        assert_eq!(parse_line(msg), vec![AgentEvent::Context { used: Some(1125), window: None }]);
        let sub = r#"{"type":"assistant","parent_tool_use_id":"t1","message":{"content":[],"usage":{"input_tokens":5}}}"#;
        assert_eq!(parse_line(sub), vec![]);
        let res = r#"{"type":"result","is_error":false,"modelUsage":{"m":{"inputTokens":1,"outputTokens":2,"costUSD":0.1,"contextWindow":200000}}}"#;
        assert_eq!(parse_line(res)[0], AgentEvent::Context { used: None, window: Some(200000) });
    }

    #[test]
    fn parses_stream() {
        let init = r#"{"type":"system","subtype":"init","session_id":"abc"}"#;
        assert_eq!(parse_line(init), vec![AgentEvent::Session("abc".into())]);
        let d = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}}"#;
        assert_eq!(parse_line(d), vec![AgentEvent::Text("Hi".into())]);
        let tool = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls -la"}}]}}"#;
        assert_eq!(
            parse_line(tool),
            vec![AgentEvent::ToolUse { id: "t1".into(), name: "Bash".into(), summary: "ls -la".into() }]
        );
        let res = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok","is_error":false}]}}"#;
        assert_eq!(
            parse_line(res),
            vec![AgentEvent::ToolResult { id: "t1".into(), output: "ok".into(), is_error: false }]
        );
        assert!(parse_line("not json").is_empty());
    }
}
