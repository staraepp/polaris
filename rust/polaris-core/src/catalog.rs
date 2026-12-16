//! Models, reasoning levels and access modes offered in the composer.
//! Claude ids come from the Electron app's `model-manifest.json`; Codex ids are
//! asked from the signed-in account's app-server (`model/list`) at startup.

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
];

/// OpenCode's own models (OpenCode Zen), which every OpenCode offers without setup. Listed even
/// without the CLI (locked then); `opencode models` adds what the user's OpenCode has on top.
pub const OPENCODE_MODELS: &[ModelInfo] = &[
    ModelInfo { id: "opencode/big-pickle", name: "Big Pickle", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/deepseek-v4.1-flash-free", name: "DeepSeek V4.1 Flash", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/flint-v1.1-free", name: "Flint V1.1", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/hy4-flash-free", name: "HY4 Flash", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/iceman-free", name: "Iceman", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/mimo-v2.6-flash-free", name: "MiMo V2.6 Flash", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/muse-ember-1.1-free", name: "Muse Ember 1.1", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/nemotron-3.5-lightning-free", name: "Nemotron 3.5 Lightning", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/nemotron-3.5-super-vl-free", name: "Nemotron 3.5 Super VL", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/subq-savant-1.4-free", name: "SubQ Savant 1.4", provider: ProviderKind::OpenCode },
    ModelInfo { id: "opencode/tidepool-alpha-free", name: "Tidepool Alpha", provider: ProviderKind::OpenCode },
];

/// Stands in for "an ACP agent" where a provider needs one default model; not listed in pickers.
pub const ACP_FALLBACK: ModelInfo = ModelInfo { id: "acp:", name: "ACP agent", provider: ProviderKind::Acp };

/// Stands in for "Codex chooses" where a default model is needed before the app-server's list
/// arrives; not listed in pickers, and a thread with no pick sends no model at all.
pub const CODEX_FALLBACK: ModelInfo = ModelInfo { id: "codex", name: "Codex default", provider: ProviderKind::Codex };

/// Antigravity picks its own model until one is chosen; `agy models` lists the rest.
pub const ANTIGRAVITY_MODELS: &[ModelInfo] = &[ModelInfo { id: "default", name: "Antigravity default", provider: ProviderKind::Antigravity }];

static DISCOVERED: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_ACP: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_AGY: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_CODEX: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_CODEX_DEFAULT: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);
static DISCOVERED_CODEX_EFFORTS: std::sync::RwLock<Vec<(&'static str, Vec<&'static str>)>> = std::sync::RwLock::new(Vec::new());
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

/// The registered ACP agents, as `(id, name)`: each is a pickable "model" `acp:<id>`.
pub fn set_acp_agents(agents: &[(String, String)]) {
    let list = agents.iter().map(|(id, name)| ModelInfo { id: intern(&format!("acp:{id}")), name: intern(name), provider: ProviderKind::Acp }).collect();
    *DISCOVERED_ACP.write().unwrap() = list;
}

/// Whether `agy models` has been read: it asks Google, so it is asked once per run.
pub fn antigravity_models_known() -> bool {
    !DISCOVERED_AGY.read().unwrap().is_empty()
}

/// Whether the app-server's model list has been read.
pub fn codex_models_known() -> bool {
    !DISCOVERED_CODEX.read().unwrap().is_empty()
}

/// Stores the signed-in account's Codex models, which one the server calls default, and the
/// reasoning levels each model reported supporting.
pub fn set_codex_models(list: &[(String, String)], default_id: Option<&str>, efforts: &[(String, Vec<String>)]) {
    *DISCOVERED_CODEX.write().unwrap() = list.iter().map(|(id, name)| ModelInfo { id: intern(id), name: intern(name), provider: ProviderKind::Codex }).collect();
    *DISCOVERED_CODEX_DEFAULT.write().unwrap() = default_id.map(intern);
    *DISCOVERED_CODEX_EFFORTS.write().unwrap() = efforts.iter().map(|(id, levels)| (intern(id), levels.iter().map(|l| intern(l)).collect())).collect();
}

/// The app-server's default Codex model, once its list has been read.
pub fn codex_default_id() -> Option<&'static str> {
    *DISCOVERED_CODEX_DEFAULT.read().unwrap()
}

/// Effort ids the picker has levels for; the server's `ultra` and `persistent` are modes of
/// their own, not levels, so they are not offered.
const CODEX_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// What `model/list` gives: `(id, display name)` pairs, the server's default id, and the
/// reasoning levels each model reported.
pub type CodexModels = (Vec<(String, String)>, Option<String>, Vec<(String, Vec<String>)>);

/// `(id, display name)` pairs, the default id, and per-model reasoning levels from a
/// `model/list` result; hidden models and duplicates are left out, and the display name
/// falls back to the id.
pub fn parse_codex_models(result: &serde_json::Value) -> CodexModels {
    let mut seen = std::collections::HashSet::new();
    let mut list = vec![];
    let mut default = None;
    let mut efforts = vec![];
    for m in result["data"].as_array().into_iter().flatten() {
        if m["hidden"].as_bool() == Some(true) {
            continue;
        }
        let Some(id) = m["id"].as_str().or_else(|| m["model"].as_str()) else { continue };
        if id.is_empty() || !seen.insert(id.to_owned()) {
            continue;
        }
        let name = m["displayName"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
        if m["isDefault"].as_bool() == Some(true) && default.is_none() {
            default = Some(id.to_owned());
        }
        list.push((id.to_owned(), name.to_owned()));
        let levels: Vec<String> = m["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["reasoningEffort"].as_str())
            .filter(|e| CODEX_EFFORTS.contains(e))
            .map(str::to_owned)
            .collect();
        if !levels.is_empty() {
            efforts.push((id.to_owned(), levels));
        }
    }
    (list, default, efforts)
}

/// Stores the output of `agy models`: a "Fetching…" line, then `id<TAB>name` per model.
pub fn set_antigravity_models(output: &str) {
    let list = parse_antigravity_models(output)
        .into_iter()
        .map(|(id, name)| ModelInfo { id: intern(&id), name: intern(&name), provider: ProviderKind::Antigravity })
        .collect();
    *DISCOVERED_AGY.write().unwrap() = list;
}

/// `(id, display name)` for each tab-separated line; anything else is progress text.
pub fn parse_antigravity_models(output: &str) -> Vec<(String, String)> {
    let mut seen = std::collections::HashSet::new();
    output
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(id, name)| (id.trim(), name.trim()))
        .filter(|(id, name)| !id.is_empty() && !name.is_empty() && !id.contains(char::is_whitespace) && seen.insert(id.to_string()))
        .map(|(id, name)| (id.to_owned(), name.to_owned()))
        .collect()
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

/// Every model the pickers offer: the built-in ones, OpenCode's own, then what else OpenCode reported.
pub fn models() -> Vec<ModelInfo> {
    let mut v = MODELS.to_vec();
    v.extend_from_slice(OPENCODE_MODELS);
    v.extend_from_slice(ANTIGRAVITY_MODELS);
    v.extend(DISCOVERED_AGY.read().unwrap().iter().copied());
    v.extend(DISCOVERED_CODEX.read().unwrap().iter().copied());
    v.extend(DISCOVERED_ACP.read().unwrap().iter().copied());
    let found = DISCOVERED.read().unwrap();
    v.extend(found.iter().filter(|m| !OPENCODE_MODELS.iter().any(|k| k.id == m.id)).copied());
    v
}

/// Which maker's logo an OpenCode model gets (`polaris-app/assets/models/`), from the model's
/// name first (`openrouter/google/gemini-…` is Gemini), then the provider before the `/`.
/// `None`: OpenCode's own logo.
pub fn model_logo(id: &str) -> Option<&'static str> {
    let id = id.to_ascii_lowercase();
    let model = id.rsplit('/').next().unwrap_or(&id);
    const BY_MODEL: &[(&str, &str)] = &[
        ("gemini", "gemini"),
        ("gemma", "gemma"),
        ("deepseek", "deepseek"),
        ("grok", "grok"),
        ("mistral", "mistral"),
        ("codestral", "mistral"),
        ("devstral", "mistral"),
        ("magistral", "mistral"),
        ("qwen", "qwen"),
        ("qwq", "qwen"),
        ("kimi", "kimi"),
        ("glm", "zhipu"),
        ("llama", "meta"),
        ("nemotron", "nvidia"),
        ("minimax", "minimax"),
        ("mimo", "xiaomimimo"),
        ("hunyuan", "hunyuan"),
        ("hy4", "hunyuan"),
        ("command", "cohere"),
        ("sonar", "perplexity"),
    ];
    const BY_PROVIDER: &[(&str, &str)] = &[
        ("google", "gemini"),
        ("xai", "grok"),
        ("mistral", "mistral"),
        ("deepseek", "deepseek"),
        ("moonshot", "kimi"),
        ("zhipu", "zhipu"),
        ("zai", "zhipu"),
        ("alibaba", "qwen"),
        ("meta", "meta"),
        ("nvidia", "nvidia"),
        ("minimax", "minimax"),
        ("xiaomi", "xiaomimimo"),
        ("openrouter", "openrouter"),
        ("ollama", "ollama"),
        ("groq", "groq"),
        ("cohere", "cohere"),
        ("perplexity", "perplexity"),
    ];
    if let Some((_, logo)) = BY_MODEL.iter().find(|(k, _)| model.starts_with(k) || model.contains(&format!("-{k}"))) {
        return Some(logo);
    }
    let prov = id.split('/').next().unwrap_or("");
    BY_PROVIDER.iter().find(|(k, _)| prov.starts_with(k)).map(|(_, l)| *l)
}

pub fn find_model(id: &str) -> Option<ModelInfo> {
    models().into_iter().find(|m| m.id == id)
}

/// The model shown when a thread has none picked.
pub fn default_model(p: ProviderKind) -> &'static ModelInfo {
    MODELS.iter().chain(OPENCODE_MODELS).chain(ANTIGRAVITY_MODELS).chain([&CODEX_FALLBACK, &ACP_FALLBACK]).find(|m| m.provider == p).expect("every provider has a model")
}

pub fn model_name(p: ProviderKind, id: Option<&str>) -> String {
    match id {
        // Threads from before OpenCode's models were listed used "default": OpenCode's own choice.
        Some("default") if p == ProviderKind::OpenCode => "OpenCode".into(),
        Some(id) => find_model(id).map(|m| m.name.to_owned()).unwrap_or_else(|| id.to_owned()),
        None => match p {
            ProviderKind::Claude => "Claude Sonnet 5.5".into(),
            ProviderKind::Codex => codex_default_id().and_then(find_model).map(|m| m.name.to_owned()).unwrap_or_else(|| "Codex".into()),
            ProviderKind::OpenCode => "OpenCode".into(),
            ProviderKind::Antigravity => "Antigravity".into(),
            ProviderKind::Acp => "ACP agent".into(),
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

/// Which reasoning levels each model offers, as `(provider, part of the model id, levels)`.
/// The first row whose provider matches and whose part is in the id wins; an empty part
/// matches every model of that provider (also a thread with no model picked).
/// Ultracode and Ultrathink are Claude Code keywords; Codex levels come from `model/list`
/// when known (this table is then only the fallback), and OpenCode's variants stop at `max`,
/// so those agents do not list what would repeat a level.
const MODEL_LEVELS: &[(ProviderKind, &str, &[&str])] = &[
    (ProviderKind::Claude, "opus", &["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"]),
    (ProviderKind::Claude, "fable", &["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"]),
    (ProviderKind::Claude, "haiku", &["low", "medium", "high"]),
    (ProviderKind::Claude, "", &["low", "medium", "high", "max", "ultrathink"]),
    (ProviderKind::Codex, "", &["low", "medium", "high", "xhigh", "max"]),
    (ProviderKind::OpenCode, "", &["low", "medium", "high", "max"]),
];

/// The reasoning levels the effort picker offers for a model, in `LEVELS` order.
/// A Codex model the app-server listed offers exactly the levels it reported.
pub fn levels_for(provider: ProviderKind, model: Option<&str>) -> Vec<&'static Level> {
    if provider == ProviderKind::Codex {
        let reported = model.and_then(|model| {
            let all = DISCOVERED_CODEX_EFFORTS.read().unwrap();
            all.iter().find(|(id, _)| id.eq_ignore_ascii_case(model)).map(|(_, levels)| levels.clone())
        });
        if let Some(levels) = reported.filter(|levels| !levels.is_empty()) {
            return LEVELS.iter().filter(|l| levels.contains(&l.id)).collect();
        }
    }
    let id = model.unwrap_or_default().to_ascii_lowercase();
    let ids = MODEL_LEVELS.iter().find(|(p, part, _)| *p == provider && id.contains(part)).map(|(_, _, l)| *l).unwrap_or(&["low", "medium", "high"]);
    LEVELS.iter().filter(|l| ids.contains(&l.id)).collect()
}

/// The level a turn runs with: the picked one when the model offers it, else the closest
/// one it does (Ultracode falls to Extra High or Max, Ultrathink to High), else Medium.
pub fn effective_level(provider: ProviderKind, model: Option<&str>, effort: Option<&str>) -> &'static str {
    let offered = levels_for(provider, model);
    let has = |id: &str| offered.iter().find(|l| l.id == id).map(|l| l.id);
    let wanted = effort.unwrap_or(DEFAULT_LEVEL);
    let fallbacks: &[&str] = match wanted {
        "ultracode" => &["ultracode", "xhigh", "max", "high"],
        "ultrathink" => &["ultrathink", "high"],
        "max" => &["max", "xhigh", "high"],
        "xhigh" => &["xhigh", "max", "high"],
        _ => &[],
    };
    has(wanted)
        .or_else(|| fallbacks.iter().find_map(|f| has(f)))
        .or_else(|| has(DEFAULT_LEVEL))
        .or_else(|| offered.first().map(|l| l.id))
        .unwrap_or(DEFAULT_LEVEL)
}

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
        (ProviderKind::Codex, "max") => (Some("max"), None),
        (ProviderKind::OpenCode, "max") => (Some("xhigh"), None),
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
        assert_eq!(ids.iter().filter(|i| **i == "opencode/big-pickle").count(), 1, "a default model found again is listed once");
        assert!(!ids.contains(&"default"), "no \"OpenCode default\" entry");
        assert_eq!(find_model("opencode/big-pickle").unwrap().name, "Big Pickle");
    }

    #[test]
    fn parses_antigravity_models() {
        let out = "Fetching available models...\ngemini-4-neon-high\tGemini 4 Neon (High)\nclaude-opus-5-5-low\tClaude Opus 5.5 (Low)\ngemini-4-neon-high\tduplicate\n";
        let m = parse_antigravity_models(out);
        assert_eq!(m.len(), 2, "progress text and repeats are dropped");
        assert_eq!(m[0], ("gemini-4-neon-high".to_owned(), "Gemini 4 Neon (High)".to_owned()));
        set_antigravity_models(out);
        let all = models();
        assert_eq!(all.iter().filter(|m| m.provider == ProviderKind::Antigravity).count(), 3, "default plus the two");
        assert_eq!(find_model("claude-opus-5-5-low").unwrap().provider, ProviderKind::Antigravity);
        assert_eq!(default_model(ProviderKind::Antigravity).id, "default");
    }

    #[test]
    fn model_logos() {
        assert_eq!(model_logo("google/gemini-3.6-flash"), Some("gemini"));
        assert_eq!(model_logo("openrouter/google/gemma-4-31b-it"), Some("gemma"));
        assert_eq!(model_logo("opencode/deepseek-v4.1-flash-free"), Some("deepseek"));
        assert_eq!(model_logo("opencode/nemotron-3.5-lightning-free"), Some("nvidia"));
        assert_eq!(model_logo("opencode/mimo-v2.6-flash-free"), Some("xiaomimimo"));
        assert_eq!(model_logo("xai/some-new-model"), Some("grok"));
        assert_eq!(model_logo("openrouter/acme/thing"), Some("openrouter"));
        assert_eq!(model_logo("opencode/big-pickle"), None);
    }

    #[test]
    fn levels_and_modes() {
        assert_eq!(effort_args(ProviderKind::Claude, "ultrathink"), (Some("high"), Some("ultrathink")));
        assert_eq!(effort_args(ProviderKind::Codex, "max").0, Some("max"));
        assert_eq!(Access::Full.claude_mode(), "bypassPermissions");
        assert_eq!(Access::AutoEdits.codex_sandbox(true), "danger-full-access");
        assert_eq!(Access::Supervised.codex_sandbox(true), "danger-full-access", "the outer sandbox mounts the project read-only");
        assert_eq!(Access::Supervised.codex_sandbox(false), "read-only");
        assert_eq!(default_model(ProviderKind::Codex).id, "codex");
    }

    #[test]
    fn levels_follow_the_model() {
        let ids = |p, m| levels_for(p, m).iter().map(|l| l.id).collect::<Vec<_>>();
        assert_eq!(ids(ProviderKind::Claude, Some("claude-opus-5-5")).len(), LEVELS.len(), "Opus offers every level");
        assert!(!ids(ProviderKind::Claude, Some("claude-sonnet-5-5")).contains(&"ultracode"));
        assert!(!ids(ProviderKind::Claude, Some("claude-haiku-5-5")).contains(&"max"));
        assert_eq!(ids(ProviderKind::Claude, None), ids(ProviderKind::Claude, Some("claude-sonnet-5-5")), "no pick is Sonnet");
        assert_eq!(ids(ProviderKind::Codex, Some("gpt-6.3-astra")), ["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(ids(ProviderKind::OpenCode, Some("opencode/big-pickle")), ["low", "medium", "high", "max"]);
        for m in models() {
            assert!(ids(m.provider, Some(m.id)).contains(&DEFAULT_LEVEL), "{} offers the default", m.id);
        }
    }

    #[test]
    fn codex_models_come_from_the_app_server_list() {
        let result = serde_json::json!({"data": [
            {"id": "gpt-x", "displayName": "GPT X", "hidden": false, "isDefault": true,
             "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "ultra"}, {"reasoningEffort": "max"}]},
            {"id": "gpt-y", "model": "gpt-y", "hidden": true},
            {"model": "gpt-z", "hidden": false},
            {"id": "gpt-x", "hidden": false},
        ]});
        let (list, default, efforts) = parse_codex_models(&result);
        assert_eq!(list, vec![("gpt-x".to_string(), "GPT X".to_string()), ("gpt-z".to_string(), "gpt-z".to_string())]);
        assert_eq!(default.as_deref(), Some("gpt-x"));
        assert_eq!(efforts, vec![("gpt-x".to_string(), vec!["low".to_string(), "max".to_string()])]);
    }

    #[test]
    fn a_level_the_model_lacks_falls_to_the_closest() {
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-opus-5-5"), Some("ultracode")), "ultracode");
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-sonnet-5-5"), Some("ultracode")), "max");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("ultracode")), "xhigh");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("max")), "max");
        assert_eq!(effective_level(ProviderKind::OpenCode, None, Some("xhigh")), "max");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("ultrathink")), "high");
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-haiku-5-5"), Some("max")), "high");
        assert_eq!(effective_level(ProviderKind::Claude, None, None), "medium");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("bogus")), "medium");
    }
}
