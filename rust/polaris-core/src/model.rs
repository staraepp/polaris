use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Claude,
    Codex,
    #[serde(rename = "opencode")]
    OpenCode,
    /// Google's Antigravity CLI (`agy`), driven over ACP.
    Antigravity,
    /// The Cursor CLI (`cursor-agent`), driven over ACP.
    Cursor,
    /// Grok Build (`grok`), driven over ACP.
    Grok,
    /// The Pi coding agent (`pi`), driven over its own RPC mode.
    Pi,
    /// Any other agent that speaks ACP, added in Settings (`State::acp_agents`). The thread's
    /// model is `acp:<agent id>`. Not in [`ProviderKind::ALL`]: it has no CLI of its own to find.
    Acp,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 7] = [ProviderKind::Claude, ProviderKind::Codex, ProviderKind::OpenCode, ProviderKind::Antigravity, ProviderKind::Cursor, ProviderKind::Grok, ProviderKind::Pi];

    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::Claude => "Claude Code",
            ProviderKind::Codex => "Codex",
            ProviderKind::OpenCode => "OpenCode",
            ProviderKind::Antigravity => "Antigravity",
            ProviderKind::Cursor => "Cursor",
            ProviderKind::Grok => "Grok Build",
            ProviderKind::Pi => "Pi",
            ProviderKind::Acp => "ACP agent",
        }
    }

    /// Models offered in the picker (first entry is the default).
    pub fn models(self) -> &'static [&'static str] {
        match self {
            ProviderKind::Claude => &["Default", "opus", "sonnet", "haiku"],
            _ => &["Default"],
        }
    }

    pub fn binary(self) -> &'static str {
        match self {
            ProviderKind::Claude => "claude",
            ProviderKind::Codex => "codex",
            ProviderKind::OpenCode => "opencode",
            ProviderKind::Antigravity => "agy",
            ProviderKind::Cursor => "cursor-agent",
            ProviderKind::Grok => "grok",
            ProviderKind::Pi => "pi",
            ProviderKind::Acp => "acp",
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
    /// Run agents for this project inside the bubblewrap sandbox. Opt-in:
    /// the `sandbox` flag older state files carry never did anything.
    #[serde(default)]
    pub isolated: bool,
    #[serde(default)]
    pub created_at: u64,
    /// Set when the folder is on another machine. `path` then points nowhere,
    /// so nothing that works on local files can touch the wrong folder.
    #[serde(default)]
    pub remote: Option<RemoteDir>,
    /// The built-in "Computer" project: threads that work in your home folder, not in a project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computer: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<crate::attachment::Attachment>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fast: bool,
    #[serde(default)]
    pub access: crate::catalog::Access,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub updated_at: u64,
    /// Compressed context from an earlier chat, sent once ahead of the first prompt.
    #[serde(default)]
    pub seed: Option<String>,
    /// Settled (or un-settled) by hand; `None` settles after quiet days.
    #[serde(default)]
    pub settled: Option<bool>,
    #[serde(default)]
    pub snoozed_until: Option<u64>,
    #[serde(default)]
    pub snoozed_at: Option<u64>,
    /// What was typed in the composer and not sent yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft: String,
    /// Set on an agent added to another thread: that thread's id. The thread then shows
    /// this agent as one of its tabs, and lists (sidebar, palette, dashboard) leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    /// A git worktree this thread works in instead of the project folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeRef>,
}

/// The app's mascot (Settings → Appearance → Mascot).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mascot {
    /// The Polaris star: a 3D pet that reacts to what the agent does and likes being petted.
    #[default]
    Star,
    /// The Electron app's bots, with the activity orb while a turn runs.
    Orbie,
    /// Frogurt, the 3D frog.
    Frog,
}

impl Mascot {
    pub const ALL: [Mascot; 3] = [Mascot::Star, Mascot::Orbie, Mascot::Frog];

    pub fn label(self) -> &'static str {
        match self {
            Mascot::Star => "Polaris star",
            Mascot::Orbie => "Orbie",
            Mascot::Frog => "Frogurt",
        }
    }
}

/// A worktree made for a thread: where it is, its branch, and the branch it started from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorktreeRef {
    pub path: PathBuf,
    pub branch: String,
    #[serde(default)]
    pub base: Option<String>,
}

impl Thread {
    /// An empty thread.
    pub fn new(id: String, project_id: String, provider: ProviderKind, title: String, updated_at: u64) -> Thread {
        Thread { id, project_id, provider, title, session_id: None, model: None, effort: None, fast: false, access: Default::default(), messages: vec![], updated_at, seed: None, settled: None, snoozed_until: None, snoozed_at: None, draft: String::new(), lead: None, worktree: None }
    }

    /// The reasoning level a turn runs with: the picked one, or the closest its model offers.
    pub fn level(&self) -> &'static str {
        crate::catalog::effective_level(self.provider, self.model.as_deref(), self.effort.as_deref())
    }

    /// Fast is only available when this Codex model advertises the tier.
    pub fn fast_tier(&self) -> Option<crate::catalog::FastTier> {
        (self.provider == ProviderKind::Codex).then(|| crate::catalog::fast_tier(self.model.as_deref())).flatten()
    }

    pub fn reasoning_label(&self) -> String {
        let level = crate::catalog::level_label(self.level());
        if self.fast && self.fast_tier().is_some() { format!("{level}, Fast") } else { level.to_owned() }
    }

    /// New activity from the user brings the thread back to the inbox.
    pub fn revive(&mut self) {
        (self.settled, self.snoozed_until, self.snoozed_at) = (None, None, None);
    }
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
    #[serde(default)]
    pub isolate_new_projects: bool,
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
    /// A font the user uploaded; replaces the interface font (not code or diffs).
    #[serde(default)]
    pub custom_font: Option<CustomFont>,
    /// An installed font family picked from the list (an uploaded font wins over it).
    #[serde(default)]
    pub font_family: Option<String>,
    /// An installed monospace family picked for code, tool output and diffs (`None` keeps the system monospace).
    #[serde(default)]
    pub code_font_family: Option<String>,
    /// Text drawn slightly heavier, as macOS font smoothing (and the Electron app) draws it.
    #[serde(default = "yes")]
    pub font_smoothing: bool,
    /// Always show the composer's usage button, not just the percent left under 20 %.
    #[serde(default)]
    pub usage_always_show: bool,
    /// Discord Rich Presence while Polaris is open.
    #[serde(default = "yes")]
    pub discord: bool,
    /// "In <project>" and the GitHub button on the Discord card. Off: "In a project", no button.
    /// Saved as `discord_project`: older files hold a `discord_show_project` that was on by default,
    /// from when it meant only the button, so it does not say that the user wants names shown.
    #[serde(default, rename = "discord_project")]
    pub discord_show_project: bool,
    /// The thread's title after the project on the Discord card.
    #[serde(default)]
    pub discord_show_names: bool,
    /// Color theme id ("polaris" or one of the built-ins).
    #[serde(default = "polaris_theme")]
    pub theme: String,
    /// Follow the desktop's light or dark scheme instead of `dark`.
    #[serde(default)]
    pub follow_system: bool,
    /// Quiet days after which a thread settles by itself; 0 never.
    #[serde(default = "three")]
    pub auto_settle_days: u32,
    /// The blueprint artwork at the top of the sidebar.
    #[serde(default = "yes")]
    pub sidebar_artwork: bool,
    #[serde(default)]
    pub snapshots: bool,
    #[serde(default = "yes")]
    pub snapshot_sound: bool,
    /// Your own picture behind the window.
    #[serde(default)]
    pub background: Option<String>,
    #[serde(default)]
    pub background_enabled: bool,
    /// How strongly the page color covers the picture, percent.
    #[serde(default = "sixty")]
    pub background_dim: u32,
    #[serde(default)]
    pub background_blur: u32,
    /// Transparent mode: the desktop and other windows show through this one.
    #[serde(default)]
    pub transparent: bool,
    /// How solid the window is in transparent mode, percent.
    #[serde(default = "sixty")]
    pub transparent_opacity: u32,
    /// Ask the desktop to blur what shows through (read when the window opens).
    #[serde(default = "yes")]
    pub transparent_blur: bool,
    /// The command palette has been opened once (a "First steps" item).
    #[serde(default)]
    pub palette_opened: bool,
    #[serde(default)]
    pub first_steps_hidden: bool,
    /// Discord application id for the card; empty uses the built-in one.
    #[serde(default)]
    pub discord_client_id: String,
    /// Tell each agent which other agents work in the same project (`team.rs`).
    #[serde(default = "yes")]
    pub team_briefing: bool,
    /// The activity orb's look per state, as (state, variant); a state not listed uses its default.
    #[serde(default)]
    pub orb_looks: Vec<(String, String)>,
    /// Which mascot keeps you company: the pet on the composer, the avatars and the new-thread hero.
    #[serde(default)]
    pub mascot: Mascot,
    /// Your own picture at the top of the sidebar (a file in the data folder), instead of the artwork.
    #[serde(default)]
    pub banner: Option<String>,
}

/// What one turn cost, per model (Claude reports this; Codex records zero).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub at: u64,
    pub project_id: String,
    pub provider: ProviderKind,
    pub model: String,
    #[serde(default)]
    pub cost_usd: f64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

/// An agent run over ACP: the program, its arguments and the variables it needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AcpAgent {
    /// Lower-case letters, digits, `.`, `_`, `-`: it names the model id `acp:<id>`.
    pub id: String,
    pub name: String,
    /// A program name (found on `PATH`) or an absolute path. Never a shell line.
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub version: String,
    /// "registry" or "custom".
    #[serde(default)]
    pub source: String,
}

impl AcpAgent {
    /// The model id a thread uses to pick this agent.
    pub fn model_id(&self) -> String {
        format!("acp:{}", self.id)
    }
}

/// An uploaded font, copied into `<home>/fonts/`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomFont {
    /// File name inside the fonts folder.
    pub file: String,
    /// Family name read from the font itself.
    pub family: String,
}

fn polaris_theme() -> String {
    "polaris".into()
}
fn sixty() -> u32 {
    60
}
fn three() -> u32 {
    3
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
    #[serde(default)]
    pub usage_log: Vec<UsageRecord>,
    #[serde(default)]
    pub tasks: Vec<crate::schedule::Task>,
    #[serde(default)]
    pub themes: Vec<crate::themes::CustomTheme>,
    #[serde(default)]
    pub hosts: Vec<SshHost>,
    /// Agents that speak ACP, from the registry or added by hand (Settings → ACP Agents).
    #[serde(default)]
    pub acp_agents: Vec<AcpAgent>,
    #[serde(default)]
    pub layout: Layout,
    /// Clone URLs used last, newest first, offered again in Add project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_clones: Vec<String>,
}

/// How many clone URLs `recent_clones` keeps.
pub const RECENT_CLONES: usize = 8;

impl State {
    /// Puts a clone URL first in `recent_clones`, once, keeping at most `RECENT_CLONES`.
    pub fn note_clone(&mut self, url: &str) {
        let url = url.trim().trim_end_matches('/');
        if url.is_empty() {
            return;
        }
        self.recent_clones.retain(|u| u != url);
        self.recent_clones.insert(0, url.to_owned());
        self.recent_clones.truncate(RECENT_CLONES);
    }

    /// The thread an agent belongs to: its lead's id, or its own when it leads.
    pub fn lead_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.threads.iter().find(|t| t.id == id).and_then(|t| t.lead.as_deref()).unwrap_or(id)
    }

    /// A checkout or another agent binds the draft to its original project.
    pub fn movable_draft(&self, id: &str) -> bool {
        let crew = self.crew(id);
        matches!(crew.as_slice(), [t] if t.id == id && t.lead.is_none() && t.messages.is_empty()
            && t.session_id.is_none() && t.worktree.is_none() && t.seed.is_none())
    }

    /// Every agent of a thread, the lead first, then the others in the order they joined.
    pub fn crew(&self, id: &str) -> Vec<&Thread> {
        let lead = self.lead_of(id);
        let first = self.threads.iter().filter(|t| t.id == lead);
        first.chain(self.threads.iter().filter(|t| t.lead.as_deref() == Some(lead))).collect()
    }
}

/// How the window was arranged when Polaris was last used, restored at the next start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// Window size in logical pixels.
    #[serde(default)]
    pub window: Option<(f32, f32)>,
    /// Project panel sections that are folded ("agents", "files", ...).
    #[serde(default)]
    pub panel_closed: Vec<String>,
    /// Folders open in the panel's file tree.
    #[serde(default)]
    pub open_dirs: Vec<PathBuf>,
    #[serde(default)]
    pub show_settled: bool,
    #[serde(default)]
    pub show_snoozed: bool,
    /// Tools → Usage: the tab ("cost", "tokens", "limits") and the range in days.
    #[serde(default)]
    pub usage_tab: String,
    #[serde(default)]
    pub usage_days: u32,
    /// Tools → Import: "sessions" or "apps".
    #[serde(default)]
    pub import_tab: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SshHost {
    pub id: String,
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub port: Option<u16>,
}

impl SshHost {
    pub fn remote(&self) -> crate::remote::Remote {
        crate::remote::Remote { target: self.target.clone(), port: self.port }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemoteDir {
    pub host_id: String,
    pub dir: String,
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

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn project_picker_only_moves_independent_drafts() {
        let mut state: State = serde_json::from_str("{}").unwrap();
        let mut th = Thread::new("t".into(), "p".into(), ProviderKind::Claude, "draft".into(), 0);
        th.draft = "unsent".into();
        state.threads.push(th.clone());
        assert!(state.movable_draft("t"));
        state.threads[0].session_id = Some("session".into());
        assert!(!state.movable_draft("t"));
        state.threads[0].session_id = None;
        state.threads[0].worktree = Some(WorktreeRef { path: "checkout".into(), branch: "test".into(), base: None });
        assert!(!state.movable_draft("t"));
        state.threads[0].worktree = None;
        th.id = "agent".into();
        th.lead = Some("t".into());
        state.threads.push(th);
        assert!(!state.movable_draft("t") && !state.movable_draft("agent"));
    }

    #[test]
    fn recent_clones_dedupe_cap_and_round_trip() {
        let mut state: State = serde_json::from_str("{}").unwrap();
        assert!(state.recent_clones.is_empty(), "old state files load");
        for i in 0..10 {
            state.note_clone(&format!("https://github.com/o/r{i}.git"));
        }
        state.note_clone("https://github.com/o/r5.git/");
        assert_eq!(state.recent_clones.len(), RECENT_CLONES);
        assert_eq!(state.recent_clones[0], "https://github.com/o/r5.git");
        assert_eq!(state.recent_clones.iter().filter(|u| u.ends_with("r5.git")).count(), 1);
        let back: State = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(back.recent_clones, state.recent_clones);
    }

    #[test]
    fn layout_and_drafts_round_trip() {
        let l = Layout { panel_closed: vec!["files".into()], show_settled: true, usage_tab: "limits".into(), usage_days: 7, import_tab: "apps".into(), window: Some((900.0, 700.0)), ..Default::default() };
        let back: Layout = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
        let old: State = serde_json::from_str("{}").unwrap();
        assert_eq!(old.layout, Layout::default(), "state files from before keep working");
        let mut th = Thread::new("t".into(), "p".into(), ProviderKind::Claude, "x".into(), 0);
        assert!(!serde_json::to_string(&th).unwrap().contains("draft"), "no draft, no field");
        th.draft = "half a thought".into();
        let back: Thread = serde_json::from_str(&serde_json::to_string(&th).unwrap()).unwrap();
        assert_eq!(back.draft, "half a thought");
    }
}
