use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Claude,
    Codex,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 2] = [ProviderKind::Claude, ProviderKind::Codex];

    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::Claude => "Claude Code",
            ProviderKind::Codex => "Codex",
        }
    }

    /// Models offered in the picker (first entry is the default).
    pub fn models(self) -> &'static [&'static str] {
        match self {
            ProviderKind::Claude => &["Default", "opus", "sonnet", "haiku"],
            ProviderKind::Codex => &["Default"],
        }
    }

    pub fn binary(self) -> &'static str {
        match self {
            ProviderKind::Claude => "claude",
            ProviderKind::Codex => "codex",
        }
    }
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// Hidden projects are kept (with their threads) but not listed in the sidebar.
    #[serde(default)]
    pub hidden: bool,
    /// Run agents for this project inside the bubblewrap sandbox.
    #[serde(default = "yes")]
    pub sandbox: bool,
    #[serde(default)]
    pub created_at: u64,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    User {
        text: String,
    },
    Assistant {
        text: String,
    },
    Thinking {
        text: String,
    },
    Tool {
        id: String,
        name: String,
        summary: String,
        output: Option<String>,
        is_error: bool,
    },
    Error {
        text: String,
    },
    /// Files this turn changed (diffed against the state when the turn began).
    Changes {
        files: Vec<FileChange>,
    },
    /// "Worked for 1m 23s" marker written when a turn ends.
    Worked {
        secs: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Thread {
    pub id: String,
    pub project_id: String,
    pub provider: ProviderKind,
    pub title: String,
    /// The provider's own session/thread id, used to resume the conversation.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Model override (`--model`); `None` is the provider's default.
    #[serde(default)]
    pub model: Option<String>,
    /// low / medium / high; `None` is the provider's default.
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub access: crate::catalog::Access,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub updated_at: u64,
}

/// App-wide settings (Settings page).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "yes")]
    pub dark: bool,
    /// Multiplies every text size (0.8 to 1.4).
    #[serde(default = "one")]
    pub text_scale: f32,
    #[serde(default = "claude")]
    pub default_provider: ProviderKind,
    #[serde(default = "yes")]
    pub confirm_delete: bool,
    #[serde(default = "yes")]
    pub open_last_thread: bool,
    #[serde(default = "yes")]
    pub show_right_panel: bool,
    #[serde(default = "yes")]
    pub new_projects_isolated: bool,
    /// Calm mode: no beams, orbs or hopping bots.
    #[serde(default)]
    pub calm: bool,
    #[serde(default = "yes")]
    pub composer_beam: bool,
    /// The subtle always-on beam around the composer (off by default, as in Electron).
    #[serde(default)]
    pub idle_beam: bool,
    /// Starred model ids.
    #[serde(default)]
    pub favorites: Vec<String>,
}

fn one() -> f32 {
    1.0
}
fn claude() -> ProviderKind {
    ProviderKind::Claude
}

impl Default for Settings {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

/// A Workspace document (plain text).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Doc {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub docs: Vec<Doc>,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub threads: Vec<Thread>,
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn new_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{prefix}-{nanos:x}-{:x}", N.fetch_add(1, Ordering::Relaxed))
}
