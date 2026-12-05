//! Drivers for the agent CLIs. Each one runs a turn and emits [`AgentEvent`]s.

pub mod claude;
pub mod codex;
pub mod opencode;

use crate::model::ProviderKind;
use std::path::PathBuf;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// The provider's own session id (save it to resume later).
    Session(String),
    Text(String),
    Thinking(String),
    ToolUse { id: String, name: String, summary: String },
    ToolResult { id: String, output: String, is_error: bool },
    /// The model the provider actually runs this turn.
    Model(String),
    /// What the turn cost for one model.
    Cost { model: String, cost_usd: f64, input_tokens: u64, output_tokens: u64 },
    Done,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct TurnRequest {
    pub provider: ProviderKind,
    pub project_dir: PathBuf,
    pub prompt: String,
    pub attachments: Vec<crate::attachment::Attachment>,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: crate::catalog::Access,
    pub sandbox: bool,
    /// Run on this machine over ssh; `project_dir` is then a folder there.
    pub remote: Option<crate::remote::Remote>,
}

/// The agent program: found on this computer, or by name on the remote one.
fn program(req: &TurnRequest) -> Option<PathBuf> {
    match req.remote {
        Some(_) => Some(req.provider.binary().into()),
        None => locate(req.provider),
    }
}

/// The one place a turn's process is built: over ssh, isolated, or plain.
fn spawn_command(req: &TurnRequest, program: &std::path::Path, args: &[std::ffi::OsString], envs: &[(&str, String)]) -> anyhow::Result<tokio::process::Command> {
    if let Some(remote) = &req.remote {
        return crate::remote::command(remote, &program.to_string_lossy(), args, envs, &req.project_dir.to_string_lossy());
    }
    let mut cmd = crate::sandbox::command(program, args, &req.project_dir, req.sandbox, req.access == crate::catalog::Access::Supervised)?;
    cmd.envs(envs.iter().map(|(k, v)| (k, v)));
    Ok(cmd)
}

/// Runs one turn to completion, sending events as they arrive.
/// Dropping the returned future kills the agent process.
pub async fn run_turn(req: TurnRequest, tx: UnboundedSender<AgentEvent>) {
    let result = match req.provider {
        ProviderKind::Claude => claude::run(&req, &tx).await,
        ProviderKind::Codex => codex::run(&req, &tx).await,
        ProviderKind::OpenCode => opencode::run(&req, &tx).await,
    };
    if let Err(e) = result {
        let _ = tx.send(AgentEvent::Error(format!("{e:#}")));
    }
    let _ = tx.send(AgentEvent::Done);
}

/// Finds the agent binary on `$PATH` (or common install dirs).
pub fn locate(provider: ProviderKind) -> Option<PathBuf> {
    let name = provider.binary();
    let mut path = std::env::var("PATH").unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for rel in [".local/bin", ".opencode/bin", ".cargo/bin", ".bun/bin", ".npm-global/bin"] {
            path.push(':');
            path.push_str(&home.join(rel).to_string_lossy());
        }
    }
    crate::sandbox::find_in_path(name, &path)
}

pub(crate) fn short(s: &str, max: usize) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let cut: String = one_line.chars().take(max).collect();
        format!("{cut}…")
    }
}
