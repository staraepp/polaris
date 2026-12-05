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
    // Whatever the user's own OpenCode is configured to use; the rest come from `opencode models`.
    ModelInfo { id: "default", name: "OpenCode default", provider: ProviderKind::OpenCode },
];

static DISCOVERED: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static LEAKED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// Gives a string the `'static` lifetime `ModelInfo` wants, once per distinct value.
fn intern(s: &str) -> &'static str {
    let mut all = LEAKED.lock().unwrap();
    if let Some(x) = all.iter().find(|x| **x == s) {
        return x;
    }
    let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
    all.push(leaked);
    leaked
}


/// Claude and GPT models run through Claude Code and Codex directly, not through OpenCode.
fn hidden_provider(prov: &str) -> bool {
    matches!(prov, "anthropic" | "openai")
}

fn opencode_list(extra: &str) -> Vec<ModelInfo> {
    parse_opencode_models(extra)
        .into_iter()
        .map(|(id, name)| ModelInfo { id: intern(&id), name: intern(&name), provider: ProviderKind::OpenCode })
        .collect()
}

/// Stores the output of `opencode models` (one `provider/model` per line), 
pub fn set_opencode_models(output: &str) {
    *DISCOVERED.write().unwrap() = opencode_list(output);
}

/// `(id, display name)` for each `provider/model` line.
pub fn parse_opencode_models(output: &str) -> Vec<(String, String)> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && !l.contains(char::is_whitespace) && !hidden_provider(l.split('/').next().unwrap_or("")) && seen.insert(l.to_owned()))
        .map(|l| {
            let (prov, model) = l.split_once('/').unwrap();
            (l.to_owned(), format!("{model} · {prov}"))
        })
        .collect()
}

/// Every model the pickers offer: the built-in ones plus what OpenCode reported.
pub fn models() -> Vec<ModelInfo> {
    let mut v = MODELS.to_vec();
    let found = DISCOVERED.read().unwrap();
    if found.is_empty() {
        drop(found);
        static KNOWN: std::sync::OnceLock<Vec<ModelInfo>> = std::sync::OnceLock::new();
        v.extend(KNOWN.get_or_init(|| opencode_list("")).iter().copied());
    } else {
        v.extend(found.iter().copied());
    }
    v
}

pub fn find_model(id: &str) -> Option<ModelInfo> {
    models().into_iter().find(|m| m.id == id)
}

/// The model shown when a thread has none picked.
pub fn default_model(p: ProviderKind) -> &'static ModelInfo {
    MODELS.iter().find(|m| m.provider == p).expect("every provider has a model")
}

pub fn model_name(p: ProviderKind, id: Option<&str>) -> String {
    match id {
        Some(id) => find_model(id).map(|m| m.name.to_owned()).unwrap_or_else(|| id.to_owned()),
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

    /// OpenCode's `permission` config for a non-interactive run (an "ask" would have nobody to answer).
    pub fn opencode_permission(self) -> serde_json::Value {
        let (edit, bash) = match self {
            Access::Supervised => ("deny", "deny"),
            Access::AutoEdits => ("allow", "deny"),
            Access::Auto | Access::Full => ("allow", "allow"),
        };
        serde_json::json!({"permission": {"edit": edit, "bash": bash}})
    }

    /// Codex's thread `sandbox`. Inside bubblewrap, Codex's own sandbox cannot nest, so only read-only stays.
    pub fn codex_sandbox(self, isolated: bool) -> &'static str {
        match (self, isolated) {
            // Isolated, the outer sandbox does the confining (read-only when supervised).
            (_, true) | (Access::Full, _) => "danger-full-access",
            (Access::Supervised, _) => "read-only",
            _ => "workspace-write",
        }
    }
}

impl std::fmt::Display for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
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
    fn parses_opencode_models() {
        let out = "anthropic/claude-sonnet-4\nopenrouter/foo/bar\nopencode/big-pickle\nopenai/gpt-5\nINFO something happened\n";
        let m = parse_opencode_models(out);
        assert_eq!(m, vec![("openrouter/foo/bar".to_owned(), "foo/bar · openrouter".to_owned()), ("opencode/big-pickle".to_owned(), "big-pickle · opencode".to_owned())]);
        set_opencode_models(out);
        let ids: Vec<_> = models().iter().filter(|m| m.provider == ProviderKind::OpenCode).map(|m| m.id).collect();
        assert!(ids.contains(&"opencode/big-pickle") && ids.contains(&"openrouter/foo/bar"));
        assert!(!ids.iter().any(|i| i.starts_with("anthropic/") || i.starts_with("openai/")));
    }

    #[test]
    fn levels_and_modes() {
        assert_eq!(effort_args(ProviderKind::Claude, "ultrathink"), (Some("high"), Some("ultrathink")));
        assert_eq!(effort_args(ProviderKind::Codex, "max").0, Some("xhigh"));
        assert_eq!(Access::Full.claude_mode(), "bypassPermissions");
        assert_eq!(Access::AutoEdits.codex_sandbox(true), "danger-full-access");
        assert_eq!(Access::Supervised.codex_sandbox(true), "danger-full-access", "the outer sandbox mounts the project read-only");
        assert_eq!(Access::Supervised.codex_sandbox(false), "read-only");
        assert_eq!(default_model(ProviderKind::Codex).id, "gpt-6-astra");
    }
}
