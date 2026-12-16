//! A client for the Agent Client Protocol (ACP): JSON-RPC, one object per line, over an agent's
//! stdio. One process per turn, continued with `session/resume` (or `session/load`).
//!
//! Antigravity (`agy acp`) uses it first; registry agents will use the same code with another
//! [`AcpSpec`]. The flow follows the Electron app's `AcpSessionRuntime`/`AntigravityAcpSupport`:
//! `initialize` → `authenticate` → `session/new|resume` → model and mode → `session/prompt`,
//! turning `session/update` notifications into [`AgentEvent`]s.
//!
//! Polaris has no approval dialog (as with Codex and OpenCode), so a permission request is
//! answered from the thread's access level instead of waiting for someone: see [`pick_option`].

use super::{AgentEvent, TurnRequest, short};
use crate::catalog::Access;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ffi::OsString;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc::UnboundedSender;

/// How long the start-up calls may take. A sign-in that would open a browser never answers.
const SETUP_LIMIT: Duration = Duration::from_secs(45);

/// What differs between agents that speak ACP.
#[derive(Clone, Debug)]
pub struct AcpSpec {
    /// Shown in errors: "Antigravity".
    pub name: String,
    /// The program, when it is not the provider's own CLI.
    pub command: Option<String>,
    /// Arguments after the program: `["acp"]`.
    pub args: Vec<OsString>,
    /// Variables the agent is started with.
    pub env: Vec<(String, String)>,
    /// The `authenticate` method to use when the agent offers it.
    pub auth_method: Option<&'static str>,
    /// Said when the agent wants a sign-in it cannot do here.
    pub sign_in_hint: String,
    /// The agent's own mode for an access level (`session/set_mode`).
    pub mode_for: fn(Access) -> Option<&'static str>,
}

pub async fn run(req: &TurnRequest, tx: &UnboundedSender<AgentEvent>, spec: &AcpSpec) -> Result<()> {
    let name = spec.command.as_deref().unwrap_or(req.provider.binary());
    let program = super::program_named(req, name)
        .with_context(|| format!("`{name}` was not found on PATH. Install {} first.", spec.name))?;
    let envs: Vec<(&str, String)> = spec.env.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let mut cmd = super::spawn_command(req, &program, &spec.args, &envs)?;
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("could not start {}", spec.name))?;
    let mut conn = Conn {
        stdin: child.stdin.take().context("no stdin")?,
        lines: BufReader::new(child.stdout.take().context("no stdout")?).lines(),
        next_id: 0,
    };
    let mut turn = Turn { tx, access: req.access, tools: HashSet::new(), replaying: false };

    let init = conn
        .call_within("initialize", json!({
            "protocolVersion": 1,
            // No file-system or terminal methods: the agent uses its own tools in the folder.
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "polaris", "title": "Polaris", "version": env!("CARGO_PKG_VERSION")},
        }), &mut turn)
        .await
        .with_context(|| format!("{} did not start", spec.name))?;

    if let Some(method) = spec.auth_method.filter(|m| offers(&init, m)) {
        conn.call_within("authenticate", json!({"methodId": method}), &mut turn)
            .await
            .with_context(|| format!("{} is not signed in. {}", spec.name, spec.sign_in_hint))?;
    }

    let cwd = req.project_dir.to_string_lossy().into_owned();
    let caps = &init["agentCapabilities"];
    let (method, mut params) = match (&req.session_id, session_resume_method(caps)) {
        (Some(id), Some(m)) => (m, json!({"sessionId": id})),
        _ => ("session/new", json!({})),
    };
    params["cwd"] = json!(cwd);
    params["mcpServers"] = json!([]);
    // `session/load` replays the whole conversation as updates: those are not new output.
    turn.replaying = method == "session/load";
    let started = conn.call_within(method, params, &mut turn).await.with_context(|| format!("{} would not open the session", spec.name))?;
    turn.replaying = false;

    let session_id = started["sessionId"].as_str().or(req.session_id.as_deref()).context("the agent returned no session id")?.to_owned();
    let _ = tx.send(AgentEvent::Session(session_id.clone()));

    if let Some(model) = req.model.as_deref().filter(|m| !matches!(*m, "default" | "Default")) {
        select_model(&mut conn, &mut turn, &session_id, &started, model).await?;
    }
    if let Some(mode) = (spec.mode_for)(req.access) {
        // A mode the agent lacks is not a failure: permission requests are answered anyway.
        let _ = conn.call_within("session/set_mode", json!({"sessionId": session_id, "modeId": mode}), &mut turn).await;
    }

    let result = conn.call("session/prompt", json!({"sessionId": session_id, "prompt": prompt_blocks(req)?}), &mut turn).await?;
    if let Some((input, output)) = usage_of(&result) {
        let model = req.model.clone().unwrap_or_else(|| spec.name.to_ascii_lowercase());
        let _ = tx.send(AgentEvent::Cost { model, cost_usd: 0.0, input_tokens: input, output_tokens: output });
    }
    if let Some(note) = stop_note(result["stopReason"].as_str()) {
        let _ = tx.send(AgentEvent::Error(note.to_owned()));
    }
    drop(conn);
    let _ = child.kill().await;
    Ok(())
}

/// What an ACP prompt carries: the text (attachments named by path) and each inline image.
fn prompt_blocks(req: &TurnRequest) -> Result<Value> {
    let mut blocks = vec![json!({"type": "text", "text": crate::attachment::prompt_with_paths(&req.prompt, &req.attachments)})];
    for a in req.attachments.iter().filter(|a| a.inline_image()) {
        blocks.push(json!({"type": "image", "data": a.base64()?, "mimeType": a.mime}));
    }
    Ok(Value::Array(blocks))
}

fn offers(init: &Value, method: &str) -> bool {
    init["authMethods"].as_array().is_some_and(|m| m.iter().any(|x| x["id"] == method))
}

/// `session/resume` continues without replaying; `session/load` is the older way.
fn session_resume_method(caps: &Value) -> Option<&'static str> {
    if !caps["sessionCapabilities"]["resume"].is_null() {
        Some("session/resume")
    } else if caps["loadSession"] == true {
        Some("session/load")
    } else {
        None
    }
}

/// Picks the thread's model: through the agent's `model` config option when it has one, else
/// `session/set_model`. A model the account does not offer is an error, not a quiet fallback.
async fn select_model(conn: &mut Conn, turn: &mut Turn<'_>, session: &str, started: &Value, model: &str) -> Result<()> {
    let options = model_values(started);
    if !options.is_empty() && !options.iter().any(|o| o == model) {
        bail!("The model `{model}` is not available for this account. Pick another one.");
    }
    if started["configOptions"].as_array().is_some_and(|o| o.iter().any(|x| x["id"] == "model")) {
        conn.call_within("session/set_config_option", json!({"sessionId": session, "configId": "model", "value": model}), turn).await?;
    } else {
        conn.call_within("session/set_model", json!({"sessionId": session, "modelId": model}), turn).await?;
    }
    Ok(())
}

/// The model ids a new session offers, from its config option or its `models` list.
fn model_values(started: &Value) -> Vec<String> {
    let mut out = vec![];
    if let Some(opts) = started["configOptions"].as_array() {
        for o in opts.iter().filter(|o| o["id"] == "model") {
            for e in o["options"].as_array().into_iter().flatten() {
                match e["options"].as_array() {
                    Some(group) => out.extend(group.iter().filter_map(|g| g["value"].as_str().map(str::to_owned))),
                    None => out.extend(e["value"].as_str().map(str::to_owned)),
                }
            }
        }
    }
    out.extend(started["models"]["availableModels"].as_array().into_iter().flatten().filter_map(|m| m["modelId"].as_str().map(str::to_owned)));
    out
}

fn usage_of(result: &Value) -> Option<(u64, u64)> {
    let u = [&result["usage"], &result["_meta"]["usage"]].into_iter().find(|u| u.is_object())?;
    let n = |keys: &[&str]| keys.iter().find_map(|k| u[*k].as_u64()).unwrap_or(0);
    let (input, output) = (n(&["inputTokens", "input_tokens"]), n(&["outputTokens", "output_tokens"]));
    (input + output > 0).then_some((input, output))
}

/// A turn that did not end normally says why. `end_turn` is silent.
fn stop_note(reason: Option<&str>) -> Option<&'static str> {
    match reason {
        Some("max_tokens") => Some("The agent stopped: it reached its output limit."),
        Some("max_turn_requests") => Some("The agent stopped: it reached its limit of steps for one turn."),
        Some("refusal") => Some("The agent declined to continue."),
        _ => None,
    }
}

struct Conn {
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

/// What a running turn needs to answer the agent and report to the UI.
struct Turn<'a> {
    tx: &'a UnboundedSender<AgentEvent>,
    access: Access,
    /// Tool calls already announced.
    tools: HashSet<String>,
    /// Updates are history being replayed, not output.
    replaying: bool,
}

impl Conn {
    async fn send(&mut self, v: Value) -> Result<()> {
        let mut s = v.to_string();
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).await?;
        Ok(self.stdin.flush().await?)
    }

    /// Sends a request and reads until its answer, handling whatever else arrives meanwhile.
    async fn call(&mut self, method: &str, params: Value, turn: &mut Turn<'_>) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        while let Some(line) = self.lines.next_line().await? {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
            if msg["method"].is_string() {
                match msg.get("id") {
                    Some(req_id) => {
                        let reply = answer_request(&msg["method"], &msg["params"], req_id, turn);
                        self.send(reply).await?;
                    }
                    None => notification(&msg, turn),
                }
            } else if msg["id"] == id {
                if let Some(e) = msg.get("error").filter(|e| !e.is_null()) {
                    bail!("{}", short(e["message"].as_str().unwrap_or("the agent reported an error"), 400));
                }
                return Ok(msg["result"].clone());
            }
        }
        bail!("the agent closed the connection")
    }

    async fn call_within(&mut self, method: &str, params: Value, turn: &mut Turn<'_>) -> Result<Value> {
        match tokio::time::timeout(SETUP_LIMIT, self.call(method, params, turn)).await {
            Ok(r) => r,
            Err(_) => bail!("no answer to `{method}` in {} s", SETUP_LIMIT.as_secs()),
        }
    }
}

/// The agent asked us for something: the JSON-RPC message that answers it.
fn answer_request(method: &Value, params: &Value, id: &Value, turn: &Turn<'_>) -> Value {
    match method.as_str() {
        Some("session/request_permission") => json!({"jsonrpc": "2.0", "id": id, "result": permission_outcome(params, turn.access)}),
        _ => json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "not supported"}}),
    }
}

fn permission_outcome(params: &Value, access: Access) -> Value {
    match pick_option(params, access) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

/// Which of a permission request's options to take. Nobody is there to ask, so the access level
/// decides: Full and Auto allow, Auto-accept edits allows edits only, Supervised refuses (as
/// OpenCode's `deny` does). A question the agent asks (`interaction_…`) is cancelled.
pub fn pick_option(params: &Value, access: Access) -> Option<String> {
    if params["toolCall"]["toolCallId"].as_str().is_some_and(|id| id.starts_with("interaction_")) {
        return None;
    }
    let allow = match access {
        Access::Full | Access::Auto => true,
        Access::AutoEdits => params["toolCall"]["kind"] == "edit",
        Access::Supervised => false,
    };
    let kinds: &[&str] = if allow { &["allow_once", "allow_always"] } else { &["reject_once", "reject_always"] };
    let options = params["options"].as_array()?;
    kinds
        .iter()
        .find_map(|k| options.iter().find(|o| o["kind"] == *k && o["optionId"].as_str().is_some_and(|i| !i.trim().is_empty())))
        .and_then(|o| o["optionId"].as_str().map(str::to_owned))
}

fn notification(msg: &Value, turn: &mut Turn<'_>) {
    if msg["method"] != "session/update" || turn.replaying {
        return;
    }
    for e in map_update(&msg["params"]["update"], &mut turn.tools) {
        let _ = turn.tx.send(e);
    }
}

/// One `session/update` as events. `tools` remembers which calls were announced.
pub fn map_update(u: &Value, tools: &mut HashSet<String>) -> Vec<AgentEvent> {
    let text = || u["content"]["text"].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
    match u["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => text().map(AgentEvent::Text).into_iter().collect(),
        Some("agent_thought_chunk") => text().map(AgentEvent::Thinking).into_iter().collect(),
        Some("tool_call") | Some("tool_call_update") => tool_events(u, tools),
        Some("usage_update") => {
            vec![AgentEvent::Context { used: u["used"].as_u64(), window: u["size"].as_u64() }]
        }
        _ => vec![],
    }
}

fn tool_events(u: &Value, tools: &mut HashSet<String>) -> Vec<AgentEvent> {
    let Some(id) = u["toolCallId"].as_str() else { return vec![] };
    let mut out = vec![];
    if tools.insert(id.to_owned()) {
        out.push(AgentEvent::ToolUse { id: id.to_owned(), name: tool_name(u), summary: tool_summary(u) });
    }
    let failed = u["status"] == "failed";
    if failed || u["status"] == "completed" {
        out.push(AgentEvent::ToolResult { id: id.to_owned(), output: tool_output(u), is_error: failed });
    }
    out
}

/// The names the UI already knows from Claude Code, by ACP's tool kind.
fn tool_name(u: &Value) -> String {
    match u["kind"].as_str() {
        Some("execute") => "Bash".into(),
        Some("edit" | "delete" | "move") => "Edit".into(),
        Some("read") => "Read".into(),
        Some("search") => "Grep".into(),
        Some("fetch") => "WebFetch".into(),
        Some("think") => "Think".into(),
        _ => short(u["title"].as_str().unwrap_or("tool"), 40),
    }
}

fn tool_summary(u: &Value) -> String {
    let raw = &u["rawInput"];
    for key in ["command", "CommandLine", "command_line", "commandLine", "path", "file_path", "url", "query"] {
        if let Some(s) = raw[key].as_str().filter(|s| !s.is_empty()) {
            return short(s, 160);
        }
    }
    if let Some(path) = u["locations"][0]["path"].as_str() {
        return short(path, 160);
    }
    short(u["title"].as_str().unwrap_or_default(), 160)
}

fn tool_output(u: &Value) -> String {
    let mut out = String::new();
    for c in u["content"].as_array().into_iter().flatten() {
        match c["type"].as_str() {
            Some("content") => out.push_str(c["content"]["text"].as_str().unwrap_or_default()),
            Some("diff") => out.push_str(&format!("{}\n", c["path"].as_str().unwrap_or_default())),
            Some("terminal") => {}
            _ => {}
        }
    }
    if out.is_empty() {
        for key in ["combinedOutput", "combined_output", "output"] {
            if let Some(s) = u["rawOutput"][key].as_str() {
                return s.to_owned();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> HashSet<String> {
        HashSet::new()
    }

    #[test]
    fn text_and_thoughts() {
        let m = json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}});
        assert_eq!(map_update(&m, &mut tools()), vec![AgentEvent::Text("Hi".into())]);
        let t = json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"hm"}});
        assert_eq!(map_update(&t, &mut tools()), vec![AgentEvent::Thinking("hm".into())]);
        assert!(map_update(&json!({"sessionUpdate":"agent_message_chunk","content":{"text":""}}), &mut tools()).is_empty());
        assert!(map_update(&json!({"sessionUpdate":"user_message_chunk","content":{"text":"x"}}), &mut tools()).is_empty());
    }

    #[test]
    fn a_tool_is_announced_once_and_finished() {
        let mut seen = tools();
        let start = json!({"sessionUpdate":"tool_call","toolCallId":"t1","kind":"execute","title":"Run ls","status":"pending","rawInput":{"command":"ls -la"}});
        assert_eq!(map_update(&start, &mut seen), vec![AgentEvent::ToolUse { id: "t1".into(), name: "Bash".into(), summary: "ls -la".into() }]);
        let running = json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"in_progress"});
        assert!(map_update(&running, &mut seen).is_empty());
        let done = json!({"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"a\nb"}}]});
        assert_eq!(map_update(&done, &mut seen), vec![AgentEvent::ToolResult { id: "t1".into(), output: "a\nb".into(), is_error: false }]);
    }

    #[test]
    fn an_update_for_an_unseen_tool_announces_it_and_a_failure_is_an_error() {
        let failed = json!({"sessionUpdate":"tool_call_update","toolCallId":"t2","kind":"edit","title":"Edit a.rs","status":"failed","locations":[{"path":"/p/a.rs"}],"rawOutput":{"output":"no such file"}});
        let ev = map_update(&failed, &mut tools());
        assert_eq!(ev[0], AgentEvent::ToolUse { id: "t2".into(), name: "Edit".into(), summary: "/p/a.rs".into() });
        assert_eq!(ev[1], AgentEvent::ToolResult { id: "t2".into(), output: "no such file".into(), is_error: true });
    }

    fn request(kind: &str, id: &str) -> Value {
        json!({"toolCall":{"toolCallId":id,"kind":kind},"options":[
            {"optionId":"a1","kind":"allow_once"},{"optionId":"a2","kind":"allow_always"},{"optionId":"r1","kind":"reject_once"}]})
    }

    #[test]
    fn permissions_follow_the_access_level() {
        assert_eq!(pick_option(&request("execute", "t"), Access::Full).as_deref(), Some("a1"));
        assert_eq!(pick_option(&request("execute", "t"), Access::Auto).as_deref(), Some("a1"));
        assert_eq!(pick_option(&request("edit", "t"), Access::AutoEdits).as_deref(), Some("a1"));
        assert_eq!(pick_option(&request("execute", "t"), Access::AutoEdits).as_deref(), Some("r1"));
        assert_eq!(pick_option(&request("edit", "t"), Access::Supervised).as_deref(), Some("r1"));
        assert_eq!(pick_option(&request("execute", "interaction_1"), Access::Full), None, "a question is cancelled, not approved");
        let only_allow = json!({"toolCall":{"toolCallId":"t","kind":"edit"},"options":[{"optionId":"a1","kind":"allow_once"}]});
        assert_eq!(pick_option(&only_allow, Access::Supervised), None, "nothing to refuse with: cancel");
        assert_eq!(permission_outcome(&request("edit", "t"), Access::Full), json!({"outcome":{"outcome":"selected","optionId":"a1"}}));
        assert_eq!(permission_outcome(&request("edit", "interaction_x"), Access::Full), json!({"outcome":{"outcome":"cancelled"}}));
    }

    #[test]
    fn resume_beats_load_and_models_come_from_either_list() {
        let both = json!({"loadSession":true,"sessionCapabilities":{"resume":{}}});
        assert_eq!(session_resume_method(&both), Some("session/resume"));
        assert_eq!(session_resume_method(&json!({"loadSession":true})), Some("session/load"));
        assert_eq!(session_resume_method(&json!({})), None);
        let started = json!({
            "configOptions":[{"id":"model","type":"select","options":[{"value":"m1"},{"name":"G","options":[{"value":"m2"}]}]}],
            "models":{"availableModels":[{"modelId":"m3"}]}});
        assert_eq!(model_values(&started), vec!["m1", "m2", "m3"]);
    }

    #[test]
    fn usage_and_stop_reasons() {
        assert_eq!(usage_of(&json!({"usage":{"inputTokens":10,"outputTokens":4}})), Some((10, 4)));
        assert_eq!(usage_of(&json!({"_meta":{"usage":{"input_tokens":3,"output_tokens":0}}})), Some((3, 0)));
        assert_eq!(usage_of(&json!({"stopReason":"end_turn"})), None);
        assert!(stop_note(Some("end_turn")).is_none() && stop_note(Some("refusal")).is_some());
    }

    /// `cat` echoes what it is sent, so the "agent" is a transcript written up front.
    #[tokio::test]
    async fn call_handles_notifications_while_waiting() {
        use tokio::io::AsyncWriteExt;
        if cfg!(windows) {
            return;
        }
        let mut child = tokio::process::Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().unwrap();
        let mut conn = Conn { stdin: child.stdin.take().unwrap(), lines: BufReader::new(child.stdout.take().unwrap()).lines(), next_id: 0 };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut turn = Turn { tx: &tx, access: Access::Full, tools: HashSet::new(), replaying: false };
        conn.stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"text\":\"hey\"}}}}\n").await.unwrap();
        conn.stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"stopReason\":\"end_turn\"}}\n").await.unwrap();
        let result = conn.call("session/prompt", json!({}), &mut turn).await.unwrap();
        assert_eq!(result["stopReason"], "end_turn");
        assert_eq!(rx.recv().await, Some(AgentEvent::Text("hey".into())));
    }
}
