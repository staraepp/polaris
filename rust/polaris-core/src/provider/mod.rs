//! Drivers for the agent CLIs. Each one runs a turn and emits [`AgentEvent`]s.

pub mod acp;
pub mod acp_agent;
pub mod antigravity;
pub mod claude;
pub mod codex;
pub mod cursor;
pub mod grok;
pub mod opencode;
pub mod pi;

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
    /// Tokens in the context window now, and the window's size; either may be unknown.
    Context { used: Option<u64>, window: Option<u64> },
    OpenCodeContext { used: u64, window: Option<u64>, cache_hit: Option<f64> },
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
    /// Codex service tier override for the turn.
    pub service_tier: Option<String>,
    pub access: crate::catalog::Access,
    pub sandbox: bool,
    /// Run on this machine over ssh; `project_dir` is then a folder there.
    pub remote: Option<crate::remote::Remote>,
    /// The agent to run, for [`ProviderKind::Acp`].
    pub acp: Option<crate::model::AcpAgent>,
}

/// The agent program: found on this computer, or by name on the remote one.
fn program(req: &TurnRequest) -> Option<PathBuf> {
    program_named(req, req.provider.binary())
}

/// The same for a program that is not the provider's own (an ACP agent's command).
fn program_named(req: &TurnRequest, name: &str) -> Option<PathBuf> {
    match req.remote {
        Some(_) => Some(name.into()),
        None => locate_name(name),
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
        ProviderKind::Antigravity => antigravity::run(&req, &tx).await,
        ProviderKind::Cursor => cursor::run(&req, &tx).await,
        ProviderKind::Grok => grok::run(&req, &tx).await,
        ProviderKind::Pi => pi::run(&req, &tx).await,
        ProviderKind::Acp => acp_agent::run(&req, &tx).await,
    };
    if let Err(e) = result {
        let _ = tx.send(AgentEvent::Error(format!("{e:#}")));
    }
    let _ = tx.send(AgentEvent::Done);
}

/// Folders under `$HOME` where installers put programs. An app started from a
/// menu does not see what a shell adds to `PATH`.
fn home_bins(home: &std::path::Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [".local/bin", ".grok/bin", ".pi/agent/bin", ".opencode/bin", ".claude/local", ".cargo/bin", ".bun/bin", ".npm-global/bin", ".volta/bin", ".local/share/pnpm", ".asdf/shims", ".local/share/mise/shims"]
        .iter()
        .map(|rel| home.join(rel))
        .collect();
    if cfg!(windows) {
        dirs.extend(["AppData/Roaming/npm", "AppData/Local/Programs/OpenAI/Codex/bin", "AppData/Local/pnpm", "scoop/shims"].map(|rel| home.join(rel)));
    } else if cfg!(target_os = "macos") {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    // Node version managers keep one folder per version: newest first.
    for (root, bin) in [(".nvm/versions/node", "bin"), (".local/share/fnm/node-versions", "installation/bin")] {
        let mut versions: Vec<PathBuf> = std::fs::read_dir(home.join(root)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        versions.sort_by_key(|p| version_key(p));
        dirs.extend(versions.into_iter().rev().map(|v| v.join(bin)));
    }
    dirs
}

fn version_key(path: &std::path::Path) -> Vec<u32> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// Finds the agent binary on `$PATH` (or common install dirs).
pub fn locate(provider: ProviderKind) -> Option<PathBuf> {
    locate_name(provider.binary())
}

/// Finds a program by name on `$PATH` or in the usual install folders; an absolute path stands for itself.
pub fn locate_name(name: &str) -> Option<PathBuf> {
    let direct = std::path::Path::new(name);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_owned());
    }
    let path = crate::platform::join_path(&std::env::var("PATH").unwrap_or_default(), home_bins(&crate::platform::home()));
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

#[cfg(test)]
mod bin_tests {
    #[test]
    fn finds_node_manager_folders_newest_first() {
        let home = std::env::temp_dir().join(crate::model::new_id("bins"));
        for v in ["v9.1.0", "v24.2.0"] {
            std::fs::create_dir_all(home.join(".nvm/versions/node").join(v)).unwrap();
        }
        let dirs = super::home_bins(&home);
        let at = |v: &str| dirs.iter().position(|d| d.ends_with(format!(".nvm/versions/node/{v}/bin"))).unwrap();
        assert!(at("v24.2.0") < at("v9.1.0"));
        std::fs::remove_dir_all(home).ok();
    }
}
