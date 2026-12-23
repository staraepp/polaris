//! Pi (`pi`, github.com/earendil-works/pi): its RPC mode, one JSON object per line over stdio. One
//! process per turn, continued with `--session`. Follows the Electron app's `PiRpc`/`PiAdapterV2`.
//!
//! Pi asks nobody before it acts: what an access level does not allow is left out of its tools.

use super::{AgentEvent, TurnRequest, short};
use crate::catalog::{self, Access, Listed};
use crate::model::ProviderKind;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::mpsc::UnboundedSender;

/// How long an answer to a command may take (not the turn itself).
const LIMIT: Duration = Duration::from_secs(45);

/// The only tools a level gets. `None`: all of Pi's, with those of the user's extensions.
fn tools(access: Access) -> Option<&'static str> {
    match access {
        Access::Full | Access::Auto => None,
        Access::AutoEdits => Some("read,grep,find,ls,edit,write"),
        Access::Supervised => Some("read,grep,find,ls"),
    }
}

fn args(access: Access, session: Option<&str>) -> Vec<OsString> {
    let mut a = vec!["--mode", "rpc"];
    if let Some(t) = tools(access) {
        a.extend(["--tools", t]);
    }
    if let Some(s) = session {
        a.extend(["--session", s]);
    }
    a.into_iter().map(Into::into).collect()
}

struct Rpc {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl Rpc {
    fn new(child: &mut Child) -> Result<Rpc> {
        Ok(Rpc { stdin: child.stdin.take().context("no stdin")?, lines: BufReader::new(child.stdout.take().context("no stdout")?).lines(), next_id: 0 })
    }

    async fn send(&mut self, v: &Value) -> Result<()> {
        self.stdin.write_all(format!("{v}\n").as_bytes()).await?;
        Ok(self.stdin.flush().await?)
    }

    /// The next message, with anything an extension asks the user declined (nobody sees it here).
    async fn next(&mut self) -> Result<Option<Value>> {
        while let Some(line) = self.lines.next_line().await? {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            if msg["type"] == "extension_ui_request" {
                if let Some(answer) = decline(&msg) {
                    self.send(&answer).await?;
                }
                continue;
            }
            return Ok(Some(msg));
        }
        Ok(None)
    }

    /// Sends a command and waits for its answer; events on the way go to `on_event`.
    async fn call(&mut self, mut command: Value, mut on_event: impl FnMut(&Value)) -> Result<Value> {
        self.next_id += 1;
        let id = format!("polaris-{}", self.next_id);
        command["id"] = json!(id);
        let name = command["type"].as_str().unwrap_or_default().to_owned();
        let answer = async {
            self.send(&command).await?;
            while let Some(msg) = self.next().await? {
                if msg["type"] != "response" {
                    on_event(&msg);
                } else if msg["id"] == id.as_str() {
                    if msg["success"] == true {
                        return Ok(msg["data"].clone());
                    }
                    bail!("{}", short(msg["error"].as_str().unwrap_or("Pi refused the command"), 400));
                }
            }
            bail!("Pi closed the connection")
        };
        match tokio::time::timeout(LIMIT, answer).await {
            Ok(r) => r,
            Err(_) => bail!("Pi gave no answer to `{name}` in {} s", LIMIT.as_secs()),
        }
    }
}

/// The answer to a dialog that waits for one; notices and status lines want none.
fn decline(request: &Value) -> Option<Value> {
    matches!(request["method"].as_str(), Some("select" | "confirm" | "input" | "editor")).then(|| json!({"type": "extension_ui_response", "id": request["id"], "cancelled": true}))
}

/// What a turn has come to so far.
#[derive(Default)]
struct Tally {
    settled: bool,
    /// The last reply's error. Pi tries again by itself, so only one that stays counts.
    error: Option<String>,
    cost: f64,
    input: u64,
    output: u64,
    model: Option<String>,
}

/// One event from Pi as ours.
fn map_event(e: &Value, tally: &mut Tally) -> Vec<AgentEvent> {
    match e["type"].as_str() {
        Some("message_update") => {
            let part = &e["assistantMessageEvent"];
            let Some(delta) = part["delta"].as_str().filter(|d| !d.is_empty()) else { return vec![] };
            match part["type"].as_str() {
                Some("text_delta") => vec![AgentEvent::Text(delta.to_owned())],
                Some("thinking_delta") => vec![AgentEvent::Thinking(delta.to_owned())],
                _ => vec![],
            }
        }
        Some("tool_execution_start") => {
            let Some(id) = e["toolCallId"].as_str() else { return vec![] };
            let name = e["toolName"].as_str().unwrap_or("tool");
            vec![AgentEvent::ToolUse { id: id.to_owned(), name: tool_name(name), summary: tool_summary(&e["args"]) }]
        }
        Some("tool_execution_end") => {
            let Some(id) = e["toolCallId"].as_str() else { return vec![] };
            let output = e["result"]["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
            vec![AgentEvent::ToolResult { id: id.to_owned(), output, is_error: e["isError"] == true }]
        }
        Some("message_end") if e["message"]["role"] == "assistant" => {
            let m = &e["message"];
            let n = |k: &str| m["usage"][k].as_u64().unwrap_or(0);
            tally.input += n("input") + n("cacheRead") + n("cacheWrite");
            tally.output += n("output");
            tally.cost += m["usage"]["cost"]["total"].as_f64().unwrap_or(0.0);
            tally.model = m["model"].as_str().map(str::to_owned).or(tally.model.take());
            tally.error = (m["stopReason"] == "error").then(|| short(m["errorMessage"].as_str().unwrap_or("the model reported an error"), 400));
            vec![]
        }
        Some("agent_settled") => {
            tally.settled = true;
            vec![]
        }
        _ => vec![],
    }
}

/// The names the UI knows from Claude Code.
fn tool_name(name: &str) -> String {
    match name {
        "bash" | "powershell" => "Bash",
        "read" | "ls" => "Read",
        "edit" => "Edit",
        "write" => "Write",
        "grep" => "Grep",
        "find" => "Glob",
        other => other,
    }
    .to_owned()
}

fn tool_summary(args: &Value) -> String {
    ["command", "path", "pattern", "query", "url"].iter().find_map(|k| args[*k].as_str().filter(|s| !s.is_empty())).map(|s| short(s, 160)).unwrap_or_default()
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let program = super::program(req).context("`pi` was not found on PATH. Install Pi first.")?;
    let mut child = super::spawn_command(req, &program, &args(req.access, req.session_id.as_deref()), &[])?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("could not start Pi")?;
    // Why it would not start (an unknown session, a broken extension) is only said here.
    let stderr = child.stderr.take().map(|mut e| {
        tokio::spawn(async move {
            let mut said = vec![];
            let mut buf = [0u8; 4096];
            while let Ok(n @ 1..) = e.read(&mut buf).await {
                said.extend_from_slice(&buf[..n]);
                let extra = said.len().saturating_sub(8192);
                said.drain(..extra);
            }
            String::from_utf8_lossy(&said).into_owned()
        })
    });
    let mut rpc = Rpc::new(&mut child)?;
    let result = converse(&mut rpc, req, tx).await;
    drop(rpc);
    let gone = matches!(child.try_wait(), Ok(Some(_)));
    let _ = child.kill().await;
    if let (Err(e), true, Some(said)) = (&result, gone, stderr) {
        let said = tokio::time::timeout(Duration::from_secs(1), said).await.ok().and_then(Result::ok).unwrap_or_default();
        if let Some(line) = said.lines().rev().map(crate::setup::plain).find(|l| !l.trim().is_empty()) {
            bail!("{e:#}: {}", short(&line, 400));
        }
    }
    result
}

async fn converse(rpc: &mut Rpc, req: &TurnRequest, tx: &UnboundedSender<AgentEvent>) -> Result<()> {
    let mut tally = Tally::default();
    let state = rpc.call(json!({"type": "get_state"}), |_| ()).await?;
    if let Some(id) = state["sessionId"].as_str() {
        let _ = tx.send(AgentEvent::Session(id.to_owned()));
    }
    if let Some((provider, model)) = catalog::own_id(ProviderKind::Pi, req.model.as_deref()).and_then(|m| m.split_once('/')) {
        rpc.call(json!({"type": "set_model", "provider": provider, "modelId": model}), |_| ()).await?;
    } else if state["model"].is_null() {
        bail!("Pi has no model to use. Run `pi` in a terminal and sign in with /login (Settings → Providers → Sign in).");
    }
    if let Some(level) = req.effort.as_deref() {
        rpc.call(json!({"type": "set_thinking_level", "level": level}), |_| ()).await?;
    }

    let mut prompt = json!({"type": "prompt", "message": crate::attachment::prompt_with_paths(&req.prompt, &req.attachments)});
    let images = req.attachments.iter().filter(|a| a.inline_image()).map(|a| Ok(json!({"type": "image", "data": a.base64()?, "mimeType": a.mime}))).collect::<Result<Vec<_>>>()?;
    if !images.is_empty() {
        prompt["images"] = json!(images);
    }
    let report = |e: &Value, tally: &mut Tally| {
        for ev in map_event(e, tally) {
            let _ = tx.send(ev);
        }
    };
    let accepted = rpc.call(prompt, |e| report(e, &mut tally)).await?;
    // "handled": an extension's command answered it, and no run follows.
    while !tally.settled && accepted["disposition"] != "handled" {
        let msg = rpc.next().await?.context("Pi closed the connection")?;
        report(&msg, &mut tally);
    }

    if tally.input + tally.output > 0 {
        let model = tally.model.take().unwrap_or_else(|| "pi".into());
        let _ = tx.send(AgentEvent::Cost { model, cost_usd: tally.cost, input_tokens: tally.input, output_tokens: tally.output });
    }
    if let Ok(stats) = rpc.call(json!({"type": "get_session_stats"}), |_| ()).await {
        let c = &stats["contextUsage"];
        if c.is_object() {
            let _ = tx.send(AgentEvent::Context { used: c["tokens"].as_u64(), window: c["contextWindow"].as_u64() });
        }
    }
    match tally.error {
        Some(e) => bail!("{e}"),
        None => Ok(()),
    }
}

/// The models of every provider Pi has a sign-in or key for. Reads its own files; no model is called.
pub async fn fetch_models(program: &Path) -> Result<Vec<Listed>> {
    let mut child = crate::platform::acmd(program)
        // Only the list: no session file is made for it.
        .args(["--mode", "rpc", "--no-session"])
        .env("PATH", crate::sandbox::path_for(program))
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut rpc = Rpc::new(&mut child)?;
    let answer = rpc.call(json!({"type": "get_available_models"}), |_| ()).await?;
    drop(rpc);
    let _ = child.kill().await;
    Ok(parse_models(&answer))
}

fn parse_models(answer: &Value) -> Vec<Listed> {
    let models = answer["models"].as_array().into_iter().flatten();
    models
        .filter_map(|m| {
            let (provider, id) = (m["provider"].as_str()?, m["id"].as_str()?);
            let name = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
            Some(Listed { id: format!("{provider}/{id}"), name: format!("{name} · {provider}"), levels: levels(m), default_level: None })
        })
        .collect()
}

/// A reasoning model takes the common levels unless its map says `null`, and the top two only when mapped.
fn levels(model: &Value) -> Vec<String> {
    if model["reasoning"] != true {
        return vec![];
    }
    let map = &model["thinkingLevelMap"];
    ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
        .iter()
        .filter(|l| match map.get(**l) {
            Some(v) => !v.is_null(),
            None => !matches!(**l, "xhigh" | "max"),
        })
        .map(|l| l.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_levels_limit_the_tools() {
        assert_eq!(args(Access::Full, None), ["--mode", "rpc"]);
        assert_eq!(args(Access::Supervised, Some("s1")), ["--mode", "rpc", "--tools", "read,grep,find,ls", "--session", "s1"]);
        assert!(!tools(Access::AutoEdits).unwrap().contains("bash") && tools(Access::AutoEdits).unwrap().contains("edit"));
    }

    /// Shortened from what Pi 1.10.0 writes.
    #[test]
    fn events_become_ours() {
        let mut t = Tally::default();
        let mut on = |e: Value| map_event(&e, &mut t);
        assert_eq!(on(json!({"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"let me"}})), [AgentEvent::Thinking("let me".into())]);
        assert_eq!(on(json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":1,"delta":"done"}})), [AgentEvent::Text("done".into())]);
        assert!(on(json!({"type":"message_update","assistantMessageEvent":{"type":"toolcall_delta","delta":"{"}})).is_empty());
        assert_eq!(on(json!({"type":"tool_execution_start","toolCallId":"c1","toolName":"bash","args":{"command":"ls"}})), [AgentEvent::ToolUse { id: "c1".into(), name: "Bash".into(), summary: "ls".into() }]);
        assert_eq!(on(json!({"type":"tool_execution_end","toolCallId":"c1","toolName":"bash","result":{"content":[{"type":"text","text":"hi"}]},"isError":false})), [AgentEvent::ToolResult { id: "c1".into(), output: "hi".into(), is_error: false }]);
        on(json!({"type":"message_end","message":{"role":"assistant","model":"m1","stopReason":"error","errorMessage":"overloaded","usage":{}}}));
        on(json!({"type":"agent_end","messages":[],"willRetry":true}));
        on(json!({"type":"message_end","message":{"role":"assistant","model":"m1","stopReason":"stop","usage":{"input":10,"output":5,"cacheRead":2,"cost":{"total":0.5}}}}));
        on(json!({"type":"agent_settled","aborted":false}));
        assert!(t.settled && t.error.is_none(), "a retry that worked is no error");
        assert_eq!((t.input, t.output, t.cost, t.model.as_deref()), (12, 5, 0.5, Some("m1")));
    }

    #[test]
    fn extension_dialogs_are_declined_and_notices_ignored() {
        assert_eq!(decline(&json!({"id":"u1","method":"confirm"})), Some(json!({"type":"extension_ui_response","id":"u1","cancelled":true})));
        assert_eq!(decline(&json!({"id":"u2","method":"notify"})), None);
    }

    #[test]
    fn models_and_their_levels() {
        let list = parse_models(&json!({"models":[
            {"id":"deepseek/v4","name":"DeepSeek V4","provider":"openrouter","reasoning":true,"thinkingLevelMap":{"off":"none","minimal":null,"low":null,"medium":null,"high":"high","xhigh":"xhigh","max":null}},
            {"id":"m1","provider":"mock","reasoning":true},
            {"id":"m2","provider":"mock","reasoning":false}]}));
        assert_eq!((list[0].id.as_str(), list[0].name.as_str()), ("openrouter/deepseek/v4", "DeepSeek V4 · openrouter"));
        assert_eq!(list[0].levels, ["off", "high", "xhigh"]);
        assert_eq!(list[1].levels, ["off", "minimal", "low", "medium", "high"]);
        assert!(list[2].levels.is_empty());
    }
}
