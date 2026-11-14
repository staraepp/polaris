//! Models, reasoning levels and access modes offered in the composer.
//! Model ids come from the Electron app's `model-manifest.json`.

use crate::model::ProviderKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct ModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub provider: ProviderKind,
}

pub const MODELS: &[ModelInfo] = &[
    ModelInfo { id: "claude-opus-5-5", name: "Claude Opus 5.5", provider: ProviderKind::Claude },
    ModelInfo { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5", provider: ProviderKind::Claude },
    ModelInfo { id: "claude-fable-5-2", name: "Claude Fable 5.2", provider: ProviderKind::Claude },
    ModelInfo { id: "claude-haiku-5-5", name: "Claude Haiku 5.5", provider: ProviderKind::Claude },
    ModelInfo { id: "gpt-6-astra", name: "GPT-6 Astra", provider: ProviderKind::Codex },
    ModelInfo { id: "gpt-6.1-sol", name: "GPT-6.1 Sol", provider: ProviderKind::Codex },
    ModelInfo { id: "gpt-6-luna", name: "GPT-6 Luna", provider: ProviderKind::Codex },
    ModelInfo { id: "gpt-daybreak-blue-latest", name: "GPT Daybreak Blue", provider: ProviderKind::Codex },
    ModelInfo { id: "gpt-daybreak-red-latest", name: "GPT Daybreak Red", provider: ProviderKind::Codex },
    ModelInfo { id: "default", name: "OpenCode default", provider: ProviderKind::OpenCode },
    ModelInfo { id: "anthropic/claude-sonnet-5-5", name: "Claude Sonnet 5.5 (OpenCode)", provider: ProviderKind::OpenCode },
    ModelInfo { id: "openai/gpt-6-astra", name: "GPT-6 Astra (OpenCode)", provider: ProviderKind::OpenCode },
];

/// The model shown when a thread has none picked.
pub fn default_model(p: ProviderKind) -> &'static ModelInfo {
    MODELS.iter().find(|m| m.provider == p).expect("every provider has a model")
}

pub fn model_name(p: ProviderKind, id: Option<&str>) -> String {
    match id {
        Some(id) => MODELS.iter().find(|m| m.id == id).map(|m| m.name.to_owned()).unwrap_or_else(|| id.to_owned()),
        None => match p {
            ProviderKind::Claude => "Claude Sonnet 5.5".into(),
            ProviderKind::Codex => "Codex".into(),
            ProviderKind::OpenCode => "OpenCode".into(),
        },
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub id: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
}

/// Reasoning levels, as in the Electron picker. Medium is the default.
pub const LEVELS: &[Level] = &[
    Level { id: "low", label: "Low", hint: "" },
    Level { id: "medium", label: "Medium", hint: "" },
    Level { id: "high", label: "High", hint: "" },
    Level { id: "xhigh", label: "Extra High", hint: "" },
    Level { id: "max", label: "Max", hint: "" },
    Level { id: "ultracode", label: "Ultracode", hint: "xhigh effort plus multi-agent workflow orchestration" },
    Level { id: "ultrathink", label: "Ultrathink", hint: "" },
];

pub const DEFAULT_LEVEL: &str = "medium";

pub fn level_label(id: &str) -> &'static str {
    LEVELS.iter().find(|l| l.id == id).map(|l| l.label).unwrap_or("Medium")
}

/// What the CLI is told for a level: (`--effort` value, keyword to put in front of the prompt).
pub fn effort_args(provider: ProviderKind, level: &str) -> (Option<&'static str>, Option<&'static str>) {
    match (provider, level) {
        (_, "low") => (Some("low"), None),
        (_, "medium") => (Some("medium"), None),
        (_, "high") => (Some("high"), None),
        (_, "xhigh") => (Some("xhigh"), None),
        (ProviderKind::Claude, "max") => (Some("max"), None),
        (ProviderKind::Codex | ProviderKind::OpenCode, "max") => (Some("xhigh"), None),
        (_, "ultracode") => (Some("xhigh"), Some("ultracode")),
        (_, "ultrathink") => (Some("high"), Some("ultrathink")),
        _ => (Some("medium"), None),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Supervised,
    AutoEdits,
    Auto,
    Full,
}

impl Access {
    pub const ALL: [Access; 4] = [Access::Supervised, Access::AutoEdits, Access::Auto, Access::Full];

    pub fn label(self) -> &'static str {
        match self {
            Access::Supervised => "Supervised",
            Access::AutoEdits => "Auto-accept edits",
            Access::Auto => "Auto",
            Access::Full => "Full access",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Access::Supervised => "Ask before commands and file changes.",
            Access::AutoEdits => "Auto-approve edits, ask before other actions.",
            Access::Auto => "Supported providers approve routine actions; others still ask.",
            Access::Full => "Allow commands and edits without prompts.",
        }
    }

    /// Claude Code's `--permission-mode`.
    pub fn claude_mode(self) -> &'static str {
        match self {
            Access::Supervised => "manual",
            Access::AutoEdits => "acceptEdits",
            Access::Auto => "auto",
            Access::Full => "bypassPermissions",
        }
    }

    /// Codex's thread `sandbox`. Inside bubblewrap, Codex's own sandbox cannot nest, so only read-only stays.
    pub fn codex_sandbox(self, isolated: bool) -> &'static str {
        match (self, isolated) {
            (Access::Supervised, _) => "read-only",
            (Access::Full, _) | (_, true) => "danger-full-access",
            _ => "workspace-write",
        }
    }
}

impl Default for Access {
    fn default() -> Self {
        Access::Full
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_modes() {
        assert_eq!(effort_args(ProviderKind::Claude, "ultrathink"), (Some("high"), Some("ultrathink")));
        assert_eq!(effort_args(ProviderKind::Codex, "max").0, Some("xhigh"));
        assert_eq!(Access::Full.claude_mode(), "bypassPermissions");
        assert_eq!(Access::AutoEdits.codex_sandbox(true), "danger-full-access");
        assert_eq!(Access::Supervised.codex_sandbox(true), "read-only");
        assert_eq!(default_model(ProviderKind::Codex).id, "gpt-6-astra");
    }
}
