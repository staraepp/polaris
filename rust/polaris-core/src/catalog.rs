//! Models, reasoning levels and access modes offered in the composer.
//! Claude ids come from the model catalog Claude Code keeps on disk (`claude_catalog_files`),
//! with `MODELS` as the fallback when there is none; Codex ids are asked from the signed-in
//! account's app-server (`model/list`) at startup.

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

/// Cursor, Grok Build and Pi run their own default until a model is picked; the rest of their
/// lists come from the CLI (`set_listed`).
pub const LISTED_DEFAULTS: &[ModelInfo] = &[
    ModelInfo { id: "cursor", name: "Cursor default", provider: ProviderKind::Cursor },
    ModelInfo { id: "grok", name: "Grok Build default", provider: ProviderKind::Grok },
    ModelInfo { id: "pi", name: "Pi default", provider: ProviderKind::Pi },
];

/// A model one of those CLIs offers, with the reasoning levels it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The CLI's own id.
    pub id: String,
    pub name: String,
    pub levels: Vec<String>,
    /// The level it runs with when none is picked, when the CLI says.
    pub default_level: Option<String>,
}

struct ListedModel {
    info: ModelInfo,
    levels: Vec<Level>,
    default_level: Option<&'static str>,
}

static LISTED: std::sync::RwLock<Vec<ListedModel>> = std::sync::RwLock::new(Vec::new());

/// These CLIs offer the same models as the other agents, so their ids carry the agent in front
/// (`cursor:gpt-5`, `pi:openai/gpt-5`): a model id must lead to one agent.
fn listed_prefix(p: ProviderKind) -> Option<&'static str> {
    match p {
        ProviderKind::Cursor => Some("cursor:"),
        ProviderKind::Grok => Some("grok:"),
        ProviderKind::Pi => Some("pi:"),
        _ => None,
    }
}

/// The id the CLI itself knows a picked model by; `None` for its default.
pub fn own_id(p: ProviderKind, model: Option<&str>) -> Option<&str> {
    model?.strip_prefix(listed_prefix(p)?).filter(|id| !id.is_empty())
}

/// Stores what a CLI offers, in place of what it offered before.
pub fn set_listed(p: ProviderKind, models: &[Listed]) {
    let Some(prefix) = listed_prefix(p) else { return };
    let mut seen = std::collections::HashSet::new();
    let found: Vec<ListedModel> = models
        .iter()
        // "default" and "auto" are what the entry above already stands for.
        .filter(|m| !m.id.is_empty() && !matches!(m.id.as_str(), "default" | "auto") && seen.insert(m.id.clone()))
        .map(|m| {
            let mut levels: Vec<Level> = vec![];
            for l in m.levels.iter().filter_map(|l| reported_level(l)) {
                if !levels.iter().any(|x| x.id == l.id) {
                    levels.push(l);
                }
            }
            levels.sort_by_key(|l| LEVELS.iter().position(|k| k.id == l.id).unwrap_or(LEVELS.len()));
            let default_level = m.default_level.as_deref().and_then(reported_level).map(|l| l.id).filter(|d| levels.iter().any(|l| l.id == *d));
            if !levels.is_empty() && default_level.is_none() {
                levels.insert(0, DEFAULT_OPTION);
            }
            ListedModel { info: ModelInfo { id: intern(&format!("{prefix}{}", m.id)), name: intern(&m.name), provider: p }, levels, default_level }
        })
        .collect();
    let mut all = LISTED.write().unwrap();
    all.retain(|m| m.info.provider != p);
    all.extend(found);
}

/// Whether a CLI's list has been read (asking may reach its maker's server, so it is asked once).
pub fn listed_known(p: ProviderKind) -> bool {
    LISTED.read().unwrap().iter().any(|m| m.info.provider == p)
}

static DISCOVERED: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_CLAUDE: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_ACP: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_AGY: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_CODEX: std::sync::RwLock<Vec<ModelInfo>> = std::sync::RwLock::new(Vec::new());
static DISCOVERED_CODEX_DEFAULT: std::sync::RwLock<Option<&'static str>> = std::sync::RwLock::new(None);
static CODEX_OPTIONS: std::sync::RwLock<Vec<CodexOptions>> = std::sync::RwLock::new(Vec::new());
static OPENCODE_VARIANTS: std::sync::RwLock<Vec<(String, Vec<Level>)>> = std::sync::RwLock::new(Vec::new());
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

/// Claude Code's cached model catalogs: `<config>/cache/model-catalog/*-cc.json`, newest first.
/// Claude Code fetches the catalog itself; this only reads its copy, so nothing leaves the machine.
pub fn claude_catalog_files() -> Vec<std::path::PathBuf> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| crate::platform::home().join(".claude"));
    let Ok(dir) = std::fs::read_dir(config.join("cache").join("model-catalog")) else { return vec![] };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with("-cc.json")))
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files.into_iter().map(|(_, p)| p).collect()
}

/// Reads the newest catalog Claude Code has cached; keeps the built-in list when there is none.
pub fn load_claude_models() {
    let list = claude_catalog_files().iter().filter_map(|p| std::fs::read_to_string(p).ok()).map(|s| parse_claude_catalog(&s)).find(|l| !l.is_empty());
    if let Some(list) = list {
        *DISCOVERED_CLAUDE.write().unwrap() = list.iter().map(|(id, name)| ModelInfo { id: intern(id), name: intern(name), provider: ProviderKind::Claude }).collect();
    }
}

/// `(id, display name)` of every selectable model in a Claude Code catalog (`catalog.config.models`),
/// current and older ones alike, newest version first. Disabled (retired) models are left out.
pub fn parse_claude_catalog(json: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let Some(models) = v.pointer("/catalog/config/models").and_then(|m| m.as_array()) else { return vec![] };
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(String, String)> = models
        .iter()
        .filter(|m| m.get("disabled").and_then(|d| d.as_bool()) != Some(true))
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.trim();
            if !id.starts_with("claude-") || !seen.insert(id.to_owned()) {
                return None;
            }
            let name = m.get("name").and_then(|n| n.as_str()).map(str::trim).filter(|n| !n.is_empty()).unwrap_or(id);
            let name = if name.starts_with("Claude") { name.to_owned() } else { format!("Claude {name}") };
            Some((id.to_owned(), name))
        })
        .collect();
    // Stable: models of one version keep the catalog's order.
    out.sort_by_key(|(id, _)| std::cmp::Reverse(claude_version(id)));
    out
}

/// `claude-opus-5-6` → (5, 6); `claude-opus-5` → (5, 0); `claude-haiku-4-5-20251001` → (4, 5).
fn claude_version(id: &str) -> (u32, u32) {
    let mut nums = id.split('-').skip_while(|p| p.parse::<u32>().is_err()).take(2).map_while(|p| (p.len() <= 2).then(|| p.parse::<u32>().ok()).flatten());
    (nums.next().unwrap_or(0), nums.next().unwrap_or(0))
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
pub fn set_codex_models(list: &[(String, String)], default_id: Option<&str>, options: Vec<CodexOptions>) {
    *CODEX_OPTIONS.write().unwrap() = options;
    *DISCOVERED_CODEX_DEFAULT.write().unwrap() = default_id.map(intern);
    *DISCOVERED_CODEX.write().unwrap() = list.iter().map(|(id, name)| ModelInfo { id: intern(id), name: intern(name), provider: ProviderKind::Codex }).collect();
}

/// The app-server's default Codex model, once its list has been read.
pub fn codex_default_id() -> Option<&'static str> {
    *DISCOVERED_CODEX_DEFAULT.read().unwrap()
}

#[derive(Debug)]
pub struct CodexOptions {
    id: String,
    efforts: Vec<Level>,
    default: Option<&'static str>,
    fast: Option<FastTier>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FastTier {
    pub id: &'static str,
    pub speed: &'static str,
}

pub fn fast_tier(model: Option<&str>) -> Option<FastTier> {
    let model = model.filter(|&id| id != CODEX_FALLBACK.id).or(codex_default_id())?;
    CODEX_OPTIONS.read().unwrap().iter().find(|m| m.id == model)?.fast
}

fn parse_fast_tier(model: &serde_json::Value) -> Option<FastTier> {
    if let Some(tier) = model["serviceTiers"].as_array().into_iter().flatten()
        .find(|tier| tier["name"].as_str().is_some_and(|name| name.eq_ignore_ascii_case("fast")))
        && let Some(id) = tier["id"].as_str().filter(|id| !id.is_empty())
    {
        let speed = tier["description"].as_str().unwrap_or_default().split(',').next().unwrap_or_default().trim();
        return Some(FastTier { id: intern(id), speed: if speed.ends_with("x speed") { intern(speed) } else { "Fast" } });
    }
    model["additionalSpeedTiers"].as_array().into_iter().flatten()
        .any(|tier| tier.as_str() == Some("fast"))
        .then_some(FastTier { id: "priority", speed: "Fast" })
}

pub type CodexModels = (Vec<(String, String)>, Option<String>, Vec<CodexOptions>);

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
        let levels = m["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["reasoningEffort"].as_str())
            .filter_map(reported_level);
        let mut unique = std::collections::HashSet::new();
        let efforts_for_model = levels.filter(|level| unique.insert(level.id)).collect();
        efforts.push(CodexOptions {
            id: id.to_owned(),
            efforts: efforts_for_model,
            default: m["defaultReasoningEffort"].as_str().and_then(reported_level).map(|l| l.id),
            fast: parse_fast_tier(m),
        });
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

/// Every model the pickers offer: Claude Code's (or the built-in ones), OpenCode's own, then what else OpenCode reported.
pub fn models() -> Vec<ModelInfo> {
    let claude = DISCOVERED_CLAUDE.read().unwrap();
    let mut v = if claude.is_empty() { MODELS.to_vec() } else { claude.clone() };
    drop(claude);
    v.extend_from_slice(OPENCODE_MODELS);
    v.extend_from_slice(ANTIGRAVITY_MODELS);
    v.extend(DISCOVERED_AGY.read().unwrap().iter().copied());
    v.extend(DISCOVERED_CODEX.read().unwrap().iter().copied());
    v.extend(DISCOVERED_ACP.read().unwrap().iter().copied());
    let found = DISCOVERED.read().unwrap();
    v.extend(found.iter().filter(|m| !OPENCODE_MODELS.iter().any(|k| k.id == m.id)).copied());
    v.extend_from_slice(LISTED_DEFAULTS);
    v.extend(LISTED.read().unwrap().iter().map(|m| m.info));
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
    MODELS.iter().chain(OPENCODE_MODELS).chain(ANTIGRAVITY_MODELS).chain(LISTED_DEFAULTS).chain([&CODEX_FALLBACK, &ACP_FALLBACK]).find(|m| m.provider == p).expect("every provider has a model")
}

/// A reported model id without what a CLI adds to the listed one: a context tag
/// (`claude-opus-5-5[1m]`) or a snapshot date (`claude-sonnet-5-5-20261001`).
fn base_id(id: &str) -> &str {
    let id = id.split_once('[').map_or(id, |(base, _)| base);
    match id.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    }
}

pub fn model_name(p: ProviderKind, id: Option<&str>) -> String {
    match id {
        // Threads from before OpenCode's models were listed used "default": OpenCode's own choice.
        Some("default") if p == ProviderKind::OpenCode => "OpenCode".into(),
        Some(id) => find_model(id)
            .or_else(|| find_model(base_id(id)))
            .map(|m| m.name.to_owned())
            .unwrap_or_else(|| own_id(p, Some(id)).unwrap_or(id).to_owned()),
        None => match p {
            ProviderKind::Claude => "Claude Sonnet 5.5".into(),
            ProviderKind::Codex => codex_default_id().and_then(find_model).map(|m| m.name.to_owned()).unwrap_or_else(|| "Codex".into()),
            ProviderKind::OpenCode => "OpenCode".into(),
            ProviderKind::Antigravity => "Antigravity".into(),
            ProviderKind::Acp => "ACP agent".into(),
            ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi => p.label().into(),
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
    Level { id: "none", label: "Off", hint: "" },
    Level { id: "off", label: "Off", hint: "" },
    Level { id: "minimal", label: "Minimal", hint: "" },
    Level { id: "low", label: "Low", hint: "" },
    Level { id: "medium", label: "Medium", hint: "" },
    Level { id: "high", label: "High", hint: "" },
    Level { id: "xhigh", label: "Extra High", hint: "" },
    Level { id: "max", label: "Max", hint: "" },
    Level { id: "ultra", label: "Ultra", hint: "" },
    Level { id: "persistent", label: "Persistent", hint: "" },
    Level { id: "thinking", label: "Thinking", hint: "" },
    Level { id: "ultracode", label: "Ultracode", hint: "xhigh effort plus multi-agent workflow orchestration" },
    Level { id: "ultrathink", label: "Ultrathink", hint: "" },
];

pub const DEFAULT_LEVEL: &str = "medium";

/// Which reasoning levels each model offers, as `(provider, part of the model id, levels)`.
/// The first row whose provider matches and whose part is in the id wins; an empty part
/// matches every model of that provider (also a thread with no model picked).
/// Ultracode and Ultrathink are Claude Code keywords; Codex levels come from `model/list`
/// when known (this table is then only the fallback). OpenCode uses its local catalog.
const MODEL_LEVELS: &[(ProviderKind, &str, &[&str])] = &[
    (ProviderKind::Claude, "opus", &["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"]),
    (ProviderKind::Claude, "fable", &["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"]),
    (ProviderKind::Claude, "haiku", &["low", "medium", "high"]),
    (ProviderKind::Claude, "", &["low", "medium", "high", "max", "ultrathink"]),
    (ProviderKind::Codex, "", &["low", "medium", "high", "xhigh", "max"]),
];

const DEFAULT_OPTION: Level = Level { id: "default", label: "Default", hint: "" };

fn reported_level(id: &str) -> Option<Level> {
    if id.is_empty() || id == "default" || id.contains(['#', '\n', '\r']) {
        return None;
    }
    if let Some(level) = LEVELS.iter().find(|level| level.id == id) {
        return Some(*level);
    }
    let label = id.replace(['-', '_'], " ");
    let mut chars = label.chars();
    let label = chars.next()?.to_uppercase().collect::<String>() + chars.as_str();
    Some(Level { id: intern(id), label: intern(&label), hint: "" })
}

/// OpenCode 2.x's local model API, including models with no variants.
pub fn set_opencode_variants(catalog: &serde_json::Value) {
    let Some(models) = catalog["data"].as_array() else { return };
    let parsed = models.iter().filter_map(|model| {
        let id = format!("{}/{}", model["providerID"].as_str()?, model["id"].as_str()?);
        let mut seen = std::collections::HashSet::new();
        let mut variants: Vec<_> = model["variants"].as_array().into_iter().flatten()
            .filter_map(|entry| reported_level(entry["id"].as_str()?))
            .filter(|level| seen.insert(level.id))
            .collect();
        variants.sort_by_key(|level| LEVELS.iter().position(|known| known.id == level.id).unwrap_or(LEVELS.len()));
        if !variants.is_empty() {
            variants.insert(0, DEFAULT_OPTION);
        }
        Some((id, variants))
    }).collect();
    *OPENCODE_VARIANTS.write().unwrap() = parsed;
}

/// Slider stops in display order. An empty list leaves effort to the provider.
pub fn levels_for(provider: ProviderKind, model: Option<&str>) -> Vec<Level> {
    match provider {
        ProviderKind::Codex => {
            if let Some(model) = model.filter(|&id| id != CODEX_FALLBACK.id).or(codex_default_id())
                && let Some(options) = CODEX_OPTIONS.read().unwrap().iter().find(|m| m.id == model)
            {
                return options.efforts.clone();
            }
        }
        ProviderKind::OpenCode => {
            return OPENCODE_VARIANTS.read().unwrap().iter()
                .find(|(id, _)| Some(id.as_str()) == model)
                .map(|(_, variants)| variants.clone()).unwrap_or_default();
        }
        ProviderKind::Acp => return vec![],
        ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi => {
            return LISTED.read().unwrap().iter().find(|m| Some(m.info.id) == model).map(|m| m.levels.clone()).unwrap_or_default();
        }
        _ => {}
    }
    let id = model.unwrap_or_default().to_ascii_lowercase();
    let ids = MODEL_LEVELS.iter().find(|(p, part, _)| *p == provider && id.contains(part)).map(|(_, _, l)| *l).unwrap_or(&["low", "medium", "high"]);
    LEVELS.iter().filter(|l| ids.contains(&l.id)).copied().collect()
}

/// The level a turn runs with: the picked one when the model offers it, else the closest
/// one it does (Ultracode falls to Extra High or Max, Ultrathink to High), else Medium.
pub fn effective_level(provider: ProviderKind, model: Option<&str>, effort: Option<&str>) -> &'static str {
    let offered = levels_for(provider, model);
    let has = |id: &str| offered.iter().find(|l| l.id == id).map(|l| l.id);
    let default = match provider {
        ProviderKind::OpenCode => "default",
        ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi => LISTED.read().unwrap().iter().find(|m| Some(m.info.id) == model).and_then(|m| m.default_level).unwrap_or("default"),
        ProviderKind::Codex => model.filter(|&id| id != CODEX_FALLBACK.id).or(codex_default_id())
            .and_then(|id| CODEX_OPTIONS.read().unwrap().iter().find(|m| m.id == id).and_then(|m| m.default))
            .unwrap_or(DEFAULT_LEVEL),
        _ => DEFAULT_LEVEL,
    };
    let wanted = effort.unwrap_or(default);
    let fallbacks: &[&str] = match wanted {
        "ultracode" => &["ultracode", "xhigh", "max", "high"],
        "ultrathink" => &["ultrathink", "high"],
        "max" => &["max", "xhigh", "high"],
        "xhigh" => &["xhigh", "max", "high"],
        _ => &[],
    };
    has(wanted)
        .or_else(|| fallbacks.iter().find_map(|f| has(f)))
        .or_else(|| has(default))
        .or_else(|| offered.first().map(|l| l.id))
        .unwrap_or("default")
}

pub fn level_label(id: &str) -> &'static str {
    if id == "default" { DEFAULT_OPTION.label } else { reported_level(id).map_or("Default", |l| l.label) }
}

/// What the CLI is told for a level: (`--effort` value, keyword to put in front of the prompt).
pub fn effort_args(provider: ProviderKind, level: &str) -> (Option<&str>, Option<&'static str>) {
    match (provider, level) {
        (_, "default") => (None, None),
        (ProviderKind::Codex | ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi, level) => (Some(level), None),
        (_, "low") => (Some("low"), None),
        (_, "medium") => (Some("medium"), None),
        (_, "high") => (Some("high"), None),
        (_, "xhigh") => (Some("xhigh"), None),
        (ProviderKind::Claude, "max") => (Some("max"), None),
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
    #[test]
    fn reported_ids_name_the_listed_model() {
        use super::{ProviderKind, model_name};
        assert_eq!(model_name(ProviderKind::Claude, Some("claude-opus-5-5[1m]")), "Claude Opus 5.5");
        assert_eq!(model_name(ProviderKind::Claude, Some("claude-haiku-5-5-20261001")), "Claude Haiku 5.5");
        assert_eq!(model_name(ProviderKind::Claude, Some("claude-mystery-9")), "claude-mystery-9");
    }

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
    fn claude_models_come_from_claude_codes_catalog_newest_first() {
        let json = r#"{"version":2,"catalog":{"surface":"cc","config":{"models":[
            {"id":"claude-opus-5-5","name":"Opus 5.5","section":"main"},
            {"id":"claude-opus-5-6","name":"Opus 5.6","section":"main"},
            {"id":"claude-sonnet-5-6","name":"Sonnet 5.6","section":"main"},
            {"id":"claude-fable-5-2","name":"Fable 5.2","section":"main"},
            {"id":"claude-haiku-4-5-20251001","name":"Haiku 4.5","section":"overflow"},
            {"id":"claude-opus-5","name":"Opus 5","section":"overflow"},
            {"id":"claude-opus-5-6","name":"duplicate"},
            {"id":"claude-sonnet-4-6","name":"Sonnet 4.6","section":"deprecated","disabled":true}
        ]}}}"#;
        let got = parse_claude_catalog(json);
        let ids: Vec<&str> = got.iter().map(|(i, _)| i.as_str()).collect();
        assert_eq!(ids, ["claude-opus-5-6", "claude-sonnet-5-6", "claude-opus-5-5", "claude-fable-5-2", "claude-opus-5", "claude-haiku-4-5-20251001"]);
        assert_eq!(got[0].1, "Claude Opus 5.6");
        assert!(parse_claude_catalog("not json").is_empty());
        assert_eq!(claude_version("claude-opus-4-20250514"), (4, 0));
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
    fn listed_models_belong_to_one_agent_and_bring_their_levels() {
        let m = |id: &str, levels: &[&str], default: Option<&str>| Listed { id: id.into(), name: id.to_uppercase(), levels: levels.iter().map(|l| l.to_string()).collect(), default_level: default.map(Into::into) };
        let p = ProviderKind::Grok;
        assert_eq!(default_model(p).id, "grok");
        set_listed(p, &[m("default", &[], None), m("claude-opus-5-5", &["xhigh", "low", "high"], Some("high")), m("plain", &[], None), m("open", &["low"], None)]);
        assert_eq!(find_model("claude-opus-5-5").unwrap().provider, ProviderKind::Claude, "the same name elsewhere is not taken over");
        let id = Some("grok:claude-opus-5-5");
        assert_eq!(find_model(id.unwrap()).unwrap().provider, p);
        assert_eq!((own_id(p, id), own_id(p, Some("grok")), own_id(p, None), own_id(ProviderKind::Claude, Some("opus"))), (Some("claude-opus-5-5"), None, None, None));
        assert!(find_model("grok:default").is_none(), "its default is listed once");
        assert_eq!(levels_for(p, id).iter().map(|l| l.id).collect::<Vec<_>>(), ["low", "high", "xhigh"]);
        assert_eq!((effective_level(p, id, None), effective_level(p, id, Some("max"))), ("high", "xhigh"));
        assert!(levels_for(p, Some("grok:plain")).is_empty() && levels_for(p, None).is_empty());
        assert_eq!(effective_level(p, Some("grok:open"), None), "default", "no level is sent unless one is picked");
        assert_eq!(effort_args(p, "xhigh"), (Some("xhigh"), None));
        set_listed(p, &[]);
        assert!(!listed_known(p));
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
        assert_eq!(ids(ProviderKind::Claude, Some("claude-opus-5-5")), ["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"]);
        assert!(!ids(ProviderKind::Claude, Some("claude-sonnet-5-5")).contains(&"ultracode"));
        assert!(!ids(ProviderKind::Claude, Some("claude-haiku-5-5")).contains(&"max"));
        assert_eq!(ids(ProviderKind::Claude, None), ids(ProviderKind::Claude, Some("claude-sonnet-5-5")), "no pick is Sonnet");
        assert_eq!(ids(ProviderKind::Codex, Some("gpt-6.3-astra")), ["low", "medium", "high", "xhigh", "max"]);
        assert!(ids(ProviderKind::OpenCode, Some("opencode/big-pickle")).is_empty());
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
        assert_eq!(efforts[0].efforts.iter().map(|l| l.id).collect::<Vec<_>>(), ["low", "ultra", "max"]);
        assert!(efforts[1].efforts.is_empty());
    }

    #[test]
    fn opencode_variants_distinguish_off_from_the_default() {
        set_opencode_variants(&serde_json::json!({"data": [
            {"providerID": "opencode-go", "id": "test-off", "variants": [{"id": "high"}, {"id": "none"}]},
            {"providerID": "opencode-go", "id": "test-empty", "variants": []}
        ]}));
        let p = ProviderKind::OpenCode;
        let model = Some("opencode-go/test-off");
        assert_eq!(levels_for(p, model).iter().map(|l| l.id).collect::<Vec<_>>(), ["default", "none", "high"]);
        assert_eq!(effective_level(p, model, Some("medium")), "default");
        assert_eq!(effective_level(p, model, Some("none")), "none");
        assert_eq!(level_label("none"), "Off");
        assert!(levels_for(p, Some("opencode-go/test-empty")).is_empty());
    }

    #[test]
    fn codex_fast_uses_advertised_tier_and_speed() {
        let tier = parse_fast_tier(&serde_json::json!({"serviceTiers": [
            {"id": "priority", "name": "Fast", "description": "1.5x speed"}
        ]})).unwrap();
        assert_eq!(tier, FastTier { id: "priority", speed: "1.5x speed" });
        assert!(parse_fast_tier(&serde_json::json!({"serviceTiers": []})).is_none());
        assert_eq!(effort_args(ProviderKind::Codex, "none"), (Some("none"), None));
        assert_eq!(effort_args(ProviderKind::Codex, "default"), (None, None));
    }

    #[test]
    fn a_level_the_model_lacks_falls_to_the_closest() {
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-opus-5-5"), Some("ultracode")), "ultracode");
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-sonnet-5-5"), Some("ultracode")), "max");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("ultracode")), "xhigh");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("max")), "max");
        assert_eq!(effective_level(ProviderKind::OpenCode, None, Some("xhigh")), "default");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("ultrathink")), "high");
        assert_eq!(effective_level(ProviderKind::Claude, Some("claude-haiku-5-5"), Some("max")), "high");
        assert_eq!(effective_level(ProviderKind::Claude, None, None), "medium");
        assert_eq!(effective_level(ProviderKind::Codex, None, Some("bogus")), "medium");
    }
}
