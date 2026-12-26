//! Application state and update logic. Drawing lives in `view.rs`.

use crate::theme::Tokens;
use iced::futures::{SinkExt, future};
use iced::widget::{markdown, text_editor};
use iced::{Color, Point, Subscription, Task, event, mouse};
use crate::add_project::{AddProject, AddSource};
use polaris_core::platform::Pick;
use polaris_core::catalog::{self, Access};
use polaris_core::model::*;
use polaris_core::provider::{self, AgentEvent, TurnRequest};
use polaris_core::store::Store;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use polaris_core::git::GitInfo;

/// The backdrop of an open dialog.
#[derive(Default)]
pub enum Frost {
    #[default]
    None,
    /// The window is being captured; the dialog waits one frame so it is not in the picture.
    Capturing,
    Open { since: Instant, picture: Option<(iced::widget::image::Handle, Instant)> },
}

/// A quarter-size, blurred copy of the window for behind a dialog.
pub fn frost_picture(w: u32, h: u32, rgba: Vec<u8>) -> Option<iced::widget::image::Handle> {
    let full = ::image::RgbaImage::from_raw(w, h, rgba)?;
    let (sw, sh) = ((w / 4).max(1), (h / 4).max(1));
    let small = ::image::imageops::resize(&full, sw, sh, ::image::imageops::FilterType::Triangle);
    let blurred = ::image::imageops::fast_blur(&small, 6.0);
    Some(iced::widget::image::Handle::from_rgba(sw, sh, blurred.into_raw()))
}

/// Widget id of the composer's editor (typing anywhere in a chat lands there).
pub const COMPOSER_ID: &str = "composer";

/// The family the interface wears: an uploaded font, else a picked system family.
pub fn ui_family(st: &Settings) -> Option<String> {
    st.custom_font.as_ref().map(|f| f.family.clone()).or_else(|| st.font_family.clone())
}

/// How the agent is busy right now, for the Discord card and the composer glow.
#[derive(Clone, Debug)]
pub struct Live {
    pub thinking: bool,
    pub tool: Option<String>,
    /// When the current tool (or thought) began, unix seconds.
    pub since: u64,
    pub model: Option<String>,
}

/// The picker's entry for "no custom font".
pub const DEFAULT_FONT_LABEL: &str = "System default";

pub fn run() -> iced::Result {
    // The window opens at the size it had last time (screenshots keep the fixed size).
    let state = Store::open_default().ok().map(|s| s.state);
    let saved = if std::env::var_os("POLARIS_SHOT").is_some() { None } else { state.as_ref().and_then(|s| s.layout.window) };
    // iced sets blur only when it makes the window, so a change needs a restart.
    let blur = state.is_some_and(|s| s.settings.transparent && s.settings.transparent_blur);
    // `POLARIS_SHOT_SIZE=1453x795` sets the window size for a screenshot.
    let forced = std::env::var("POLARIS_SHOT_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
    });
    let (w, h) = forced.or(saved.filter(|(w, h)| *w >= 480.0 && *h >= 360.0)).unwrap_or((1280.0, 820.0));
    iced::application(App::new, App::update, App::window_view)
        .title("Polaris Rust")
        .theme(|app: &App| app.tokens().iced_theme())
        .subscription(App::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(w, h),
            decorations: false,
            transparent: true,
            blur,
            icon: crate::desktop_entry::window_icon(),
            platform_specific: platform_window(),
            ..Default::default()
        })
        .style(|_, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::WHITE })
        .antialiasing(true)
        .run()
}

/// The id Linux desktops use to pair the window with its menu entry.
#[cfg(target_os = "linux")]
fn platform_window() -> iced::window::settings::PlatformSpecific {
    iced::window::settings::PlatformSpecific { application_id: crate::desktop_entry::APP_ID.to_string(), ..Default::default() }
}

#[cfg(not(target_os = "linux"))]
fn platform_window() -> iced::window::settings::PlatformSpecific {
    Default::default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Project,
    General,
    Appearance,
    Keybindings,
    SnapShots,
    Providers,
    AcpAgents,
    Integrations,
    ScheduledTasks,
    SourceControl,
    Storage,
    Connections,
    Archive,
    Updates,
}

impl Section {
    /// Same order and labels as the web app's settings sidebar.
    pub const ALL: [Section; 14] = [
        Section::Project,
        Section::General,
        Section::Appearance,
        Section::Keybindings,
        Section::SnapShots,
        Section::Providers,
        Section::AcpAgents,
        Section::Integrations,
        Section::ScheduledTasks,
        Section::SourceControl,
        Section::Storage,
        Section::Connections,
        Section::Archive,
        Section::Updates,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::Project => "Project",
            Section::General => "General",
            Section::Appearance => "Appearance",
            Section::Keybindings => "Keybindings",
            Section::SnapShots => "SnapShots",
            Section::Providers => "Providers",
            Section::AcpAgents => "ACP Agents",
            Section::Integrations => "Integrations",
            Section::ScheduledTasks => "Scheduled Tasks",
            Section::SourceControl => "Source Control",
            Section::Storage => "Storage",
            Section::Connections => "Connections",
            Section::Archive => "Archive",
            Section::Updates => "Updates",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Workspace,
    Tools,
    Skills,
    Usage,
    Import,
    PullRequests,
    Chat,
    Settings(Section),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug)]
pub struct ThreadMenu {
    pub thread_id: String,
    pub at: Point,
    /// The snooze choices are open.
    pub snoozing: bool,
    pub restoring: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Flag {
    IsolateNew,
    SidebarArtwork,
    ConfirmDelete,
    OpenLastThread,
    RightPanel,
    Calm,
    FontSmoothing,
    ComposerBeam,
    IdleBeam,
    UsageAlways,
    Discord,
    DiscordProject,
    DiscordNames,
    TeamBriefing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PopupKind {
    DraftProject,
    Access,
    Usage,
    Tune,
}

#[derive(Clone, Debug)]
pub struct Popup {
    pub kind: PopupKind,
}

/// The model picker's left rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rail {
    Starred,
    /// One agent's models.
    Of(ProviderKind),
}

pub type ProviderInfo = Vec<(ProviderKind, Option<(PathBuf, String)>)>;

#[derive(Clone, Debug)]
pub enum Menu {
    Main,
    ConfirmDelete,
    Rename(String),
}

#[derive(Clone, Debug)]
pub struct ProjectMenu {
    pub project_id: String,
    pub at: Point,
    pub mode: Menu,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Star(crate::companion::Control),
    SelectThread(String),
    NewThread(String),
    /// A new thread in the "Computer" project (your home folder).
    NewComputerThread,
    /// Moves the open, still empty thread to the Computer (`true`) or back to its project.
    ComputerThread(bool),
    DraftProject(String),
    PathInput(String),
    AddProject,
    ToggleHiddenSection,
    Editor(text_editor::Action),
    Send,
    Stop,
    Agent(String, AgentEvent),
    CursorMoved(Point),
    OpenMenu(String),
    CloseMenu,
    MenuMode(Menu),
    RenameInput(String),
    RenameSubmit,
    SetHidden(String, bool),
    DeleteProject(String),
    CopyPath(String),
    /// The window captured for a dialog's blurred backdrop, and the blurred result.
    FrostShot(iced::window::Screenshot),
    Frosted(Option<iced::widget::image::Handle>),
    /// Hides the toast with this number.
    ToastDone(u64),
    /// Copy a reply or a code block to the clipboard.
    CopyText(String),
    OpenFolder(String),
    /// A terminal in a project's folder.
    OpenTerminal(String),
    LinkClicked(markdown::Uri),
    DeleteThread(String),
    Hover(String),
    Unhover(String),
    OpenThreadMenu(String),
    Terminal(String),
    CreateWorktree(String),
    SaveCheckpoint(String),
    ConfirmRestore,
    RestoreCheckpoint(String),
    ThreadSnoozeList,
    CloseThreadMenu,
    Settle(String, bool),
    Snooze(String, u64),
    Wake(String),
    ProjectMenuFromThread(String),
    ToggleSettled,
    ToggleSnoozed,
    SetTheme(String),
    SetScheme(Scheme),
    SystemTheme(iced::theme::Mode),
    SetAutoSettle(u32),
    UsageTab(crate::pages::UsageTab),
    UsageDays(u32),
    ImportTab(crate::pages::ImportTab),
    SessionsScanned(Vec<polaris_core::import::Folder>),
    Task(crate::tasks::TaskMsg),
    Pr(crate::pulls_view::PrMsg),
    Look(crate::looks::LookMsg),
    Setup(crate::providers_view::SetupMsg),
    Update(crate::update_view::UpdMsg),
    Conn(crate::connections::ConnMsg),
    Acp(crate::acp_view::AcpMsg),
    /// The model picker: Advanced view on or off; a stop chosen; a key step; Home or End.
    SetOrb(String, String),
    FrogPreview(polaris_frog::State),
    SetMascot(polaris_core::model::Mascot),
    FrogProbe,
    ToggleFast,
    TuneTier(usize),
    TuneStep(i32),
    TuneEnd(bool),
    Snap(crate::snapshots::SnapMsg),
    /// The project panel on the right (files, git, context, activity).
    Panel(crate::panel::PanelMsg),
    GoPulls,
    Palette(crate::palette::PaletteMsg),
    /// Swallows clicks on a card so they do not close its backdrop.
    Nothing,
    HideFirstSteps,
    HistoryLoaded(polaris_core::history::History),
    PickFolder(PathBuf),
    PickAll(bool),
    ImportFolders,
    SkillOpen(polaris_core::skills::Skill),
    SkillFilter(String),
    SkillSource(bool),
    OpenPopup(PopupKind),
    ClosePopup,
    ModelQuery(String),
    SetRail(Rail),
    PickModel(String),
    PickAccess(Access),
    ToggleFavorite(String),
    QuickModel(usize),
    /// A key nobody else took while a chat is open: focus the composer and type it there.
    TypeAhead(String),
    OpenSettings,
    CloseSettings,
    GoSection(Section),
    Scale(f32),
    Toggle(Flag),
    GitLoaded(String, Option<GitInfo>),
    ProvidersLoaded(ProviderInfo),
    WindowResized(iced::Size),
    Search(String),
    OpenAdd,
    CloseAdd,
    NewPull(crate::new_pull::NewPullMsg),
    AddPick(Option<AddSource>),
    AddInput(String),
    AddDest(String),
    AddBrowse,
    AddBrowsed(Option<PathBuf>),
    AddSubmit,
    AddFinished(Result<PathBuf, String>),
    ToggleWork(String, usize),
    ShowEarlier(String),
    ShowDiff(String, Vec<FileChange>),
    DiffLoaded(String),
    CloseDiff,
    TurnChanges(String, Vec<FileChange>),
    DragWindow,
    Minimize,
    ToggleMaximize,
    CloseWindow,
    ResizeEdge(iced::window::Direction),
    GoWorkspace,
    GoTools,
    GoSkills,
    NewDoc,
    OpenDoc(String),
    DocEditor(text_editor::Action),
    DocTitle(String),
    DeleteDoc(String),
    GoHome,
    GoImport,
    GoUsage,
    Import(Vec<polaris_core::import::Source>),
    ImportPick,
    ImportPicked(Option<PathBuf>),
    AntigravityLoaded(Result<Vec<polaris_core::usage::Window>, String>),
    OpenCodeLoaded(Result<polaris_core::quota::OpenCode, String>),
    CodexLimitsLoaded(Result<Vec<polaris_core::usage::Window>, String>),
    /// The usage limit cut a turn short: ask the agent to go on.
    ContinueAfterLimit,
    Imported(Result<polaris_core::import::Found, String>),
    /// Polaris was started again: come to the front, with this folder open.
    Asked(Option<PathBuf>),
    SetDefaultProvider(ProviderKind),
    TogglePathInput,
    OpenPath(PathBuf),
    /// Turns the bubblewrap sandbox on or off for a project.
    Isolate(String, bool),
    RefreshGit,
    PillAt(PopupKind, iced::Rectangle),
    RefreshUsage,
    UsageLoaded(Result<polaris_core::usage::Usage, String>),
    Shot(iced::window::Screenshot),
    FreshOpen,
    /// Show this agent of a thread (its tab).
    PickAgent(String),
    ToggleAddAgent,
    FreshClose,
    FreshStart(Fresh),
    PickFont,
    FontPicked(Option<PathBuf>),
    PickAttachments,
    /// Files chosen or dropped; they are copied into the attachment store.
    AttachPaths(Vec<PathBuf>),
    Attached(Vec<Result<polaris_core::attachment::Attachment, String>>),
    RemoveAttachment(usize),
    /// A file is being dragged over the window.
    DropHover(bool),
    /// Ctrl+V in the composer: files or an image on the clipboard attach, text pastes.
    Paste,
    /// Shift+Enter in the composer: a new line that keeps a "- " list going.
    NewLine,
    Pasted(Result<polaris_core::attachment::Pasted, String>),
    PasteText(Option<String>),
    ResetFont,
    SetFont(String),
    SetCodeFont(String),
    FontLoaded(Result<(), String>),
    FamiliesLoaded(Vec<String>),
    Tick,
}

/// How a new chat in the same project begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    /// Nothing carried over.
    Blank,
    /// The agent studies the project and writes it down (like `/init`).
    Init,
    /// A compressed summary of the current chat goes along with the first prompt.
    Summary,
}

fn local_hour() -> u32 {
    ((now_secs() as i64 + polaris_core::platform::local_offset()).rem_euclid(86_400) / 3600) as u32
}

impl App {
    /// False only when we know the provider's CLI is not on this machine (a model list still loading is not locked).
    pub fn provider_available(&self, p: ProviderKind) -> bool {
        if p == ProviderKind::Acp {
            return !self.store.state.acp_agents.is_empty();
        }
        self.providers.is_empty() || self.providers.iter().any(|(k, f)| *k == p && f.is_some())
    }
}

pub fn load_providers() -> Task<Msg> {
    Task::perform(
        async {
            let mut out: ProviderInfo = vec![];
            for p in ProviderKind::ALL {
                let found = match provider::locate(p) {
                    Some(path) => {
                        let v = polaris_core::platform::acmd(&path).arg("--version").output().await;
                        let v = v.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
                        Some((path, v))
                    }
                    None => None,
                };
                if let (ProviderKind::Antigravity, Some((path, _))) = (p, &found)
                    && !catalog::antigravity_models_known()
                {
                    // Which models the signed-in account offers (the only call that asks Google).
                    if let Ok(o) = polaris_core::platform::acmd(path).arg("models").stdin(std::process::Stdio::null()).output().await {
                        catalog::set_antigravity_models(&String::from_utf8_lossy(&o.stdout));
                    }
                }
                if let (ProviderKind::Claude, Some(_)) = (p, &found) {
                    // The catalog Claude Code last fetched, read from its cache on disk.
                    catalog::load_claude_models();
                }
                if let (ProviderKind::OpenCode, Some((path, version))) = (p, &found) {
                    // OpenCode knows which models this machine can use.
                    if let Ok(o) = polaris_core::platform::acmd(path).arg("models").stdin(std::process::Stdio::null()).output().await {
                        catalog::set_opencode_models(&String::from_utf8_lossy(&o.stdout));
                    }
                    provider::opencode::refresh_variants(path, version).await;
                }
                if let (ProviderKind::Codex, Some((path, _))) = (p, &found)
                    && !catalog::codex_models_known()
                {
                    // The signed-in account's own list, from its app-server.
                    if let Ok(Ok((list, default, efforts))) = tokio::time::timeout(std::time::Duration::from_secs(20), provider::codex::fetch_models(path)).await {
                        catalog::set_codex_models(&list, default.as_deref(), efforts);
                    }
                }
                if let Some((path, _)) = &found
                    && !catalog::listed_known(p)
                {
                    let asked = async {
                        match p {
                            ProviderKind::Cursor => provider::cursor::fetch_models(path).await,
                            ProviderKind::Grok => provider::grok::fetch_models(path).await,
                            ProviderKind::Pi => provider::pi::fetch_models(path).await,
                            _ => Ok(vec![]),
                        }
                    };
                    if let Ok(Ok(list)) = tokio::time::timeout(std::time::Duration::from_secs(20), asked).await {
                        catalog::set_listed(p, &list);
                    }
                }
                out.push((p, found));
            }
            out
        },
        Msg::ProvidersLoaded,
    )
}

/// Native file dialog for a font, through whatever the desktop provides.
async fn pick_font() -> Option<PathBuf> {
    polaris_core::platform::pick(Pick::File, "Choose a font", &["ttf", "otf"]).await.into_iter().next()
}

/// Native multi-file dialog.
async fn pick_files() -> Vec<PathBuf> {
    polaris_core::platform::pick(Pick::Files, "Attach files", &[]).await
}

/// Native folder dialog.
async fn pick_folder() -> Option<PathBuf> {
    polaris_core::platform::pick(Pick::Folder, "Choose a folder", &[]).await.into_iter().next()
}

pub struct App {
    pub companion: crate::companion::Companion,
    pub store: Store,
    pub dark: bool,
    pub active_thread: Option<String>,
    pub provider: ProviderKind,
    pub path_input: String,
    pub show_hidden: bool,
    pub editor: text_editor::Content,
    /// Files waiting to go with the next prompt.
    pub attachments: Vec<polaris_core::attachment::Attachment>,
    /// Attachments picked in other threads and not sent yet (kept until the app closes).
    attachments_of: HashMap<String, Vec<polaris_core::attachment::Attachment>>,
    /// A draft or the layout changed since the state was last saved (saved on the next tick).
    save_soon: bool,
    /// Empty threads turned into computer threads, and the project each came from.
    pub computer_from: HashMap<String, String>,
    pub drop_hover: bool,
    pub menu: Option<ProjectMenu>,
    pub thread_menu: Option<ThreadMenu>,
    /// The sidebar row under the pointer (it grows a Settle button).
    pub hover_thread: Option<String>,
    pub show_settled: bool,
    pub show_snoozed: bool,
    /// Whether the desktop is in dark mode, for "follow the system".
    pub system_dark: bool,
    /// Local time minus UTC, seconds (snooze times).
    pub utc_offset: i64,
    pub cursor: Point,
    pub window: iced::Size,
    pub page: Page,
    pub add: Option<AddProject>,
    pub new_pull: Option<crate::new_pull::NewPull>,
    pub popup: Option<Popup>,
    pub model_query: String,
    pub rail: Rail,
    pub expanded: HashSet<(String, usize)>,
    pub panel: crate::panel::Panel,
    last_save: Instant,
    pub limits: HashMap<String, usize>,
    pub diff: Option<String>,
    snapshots: HashMap<String, HashMap<String, (usize, usize)>>,
    pub active_doc: Option<String>,
    pub doc_editor: text_editor::Content,
    pub skills: Vec<polaris_core::skills::Skill>,
    pub hour: u32,
    pub search: String,
    pub path_open: bool,
    pub git: HashMap<String, GitInfo>,
    pub providers: ProviderInfo,
    /// The text last copied with a Copy button (that button shows "Copied").
    pub copied: Option<String>,
    /// A short message at the bottom of the window, and its number (so an older timer does not hide a newer one).
    pub toast: Option<(String, u64)>,
    /// The blurred window behind an open dialog.
    pub frost: Frost,
    pub bwrap: bool,
    started: HashMap<String, Instant>,
    pub notice: Option<String>,
    /// Running turns, so they can be stopped.
    pub running: HashMap<String, iced::task::Handle>,
    /// Markdown cache for assistant messages, parallel to each thread's messages.
    pub md: HashMap<String, Vec<Option<markdown::Content>>>,
    /// The composer card's bounds, for placing its pickers.
    pub pill_at: HashMap<PopupKind, iced::Rectangle>,
    /// Claude subscription usage (the composer's usage button).
    pub usage: Option<polaris_core::usage::Usage>,
    pub usage_error: Option<String>,
    pub usage_loading: bool,
    /// Antigravity's limits and OpenCode's statistics (`quota.rs`).
    pub antigravity: Option<Result<Vec<polaris_core::usage::Window>, String>>,
    pub opencode: Option<Result<polaris_core::quota::OpenCode, String>>,
    /// Codex's limits from `codex app-server` (`quota::codex`).
    pub codex_limits: Option<Result<Vec<polaris_core::usage::Window>, String>>,
    pub quota_pending: u8,
    quota_at: u64,
    /// What the agent CLIs recorded on this computer (`None` until first read).
    /// The scheduled task being edited.
    pub draft: Option<crate::tasks::Draft>,
    pub prs: crate::pulls_view::Pulls,
    pub looks: crate::looks::Looks,
    pub setup: crate::providers_view::Setup,
    pub updater: crate::update_view::Updater,
    pub conn: crate::connections::Connections,
    pub acp: crate::acp_view::AcpUi,
    /// The state Settings shows Frogurt in.
    pub frog_preview: polaris_frog::State,
    /// Whether the app has checked that the GPU frog draws (after it had a moment to).
    pub frog_probed: bool,
    pub palette: Option<crate::palette::Palette>,
    pub history: Option<polaris_core::history::History>,
    history_loading: bool,
    pub usage_tab: crate::pages::UsageTab,
    pub usage_days: u32,
    pub import_tab: crate::pages::ImportTab,
    /// Folders with CLI sessions (`None` while scanning), and the ticked ones.
    pub folders: Option<Vec<polaris_core::import::Folder>>,
    pub picked: HashSet<PathBuf>,
    pub reading: Option<crate::skills_view::Reading>,
    pub skill_filter: String,
    pub skill_source: bool,
    /// What the Import page found on this machine.
    pub sources: Vec<polaris_core::import::Source>,
    pub importing: bool,
    /// The "new chat" dialog is open.
    pub fresh_open: bool,
    /// Per thread with several agents: the agent tab seen last, opened again from the sidebar.
    pub crew_tab: HashMap<String, String>,
    /// The chat's "Add agent" choices are showing.
    pub adding_agent: bool,
    /// Installed font families for the picker, read when Appearance opens.
    pub font_families: Vec<String>,
    /// Threads with a turn in flight, and what each is doing.
    pub live: HashMap<String, Live>,
    /// The model each thread's agent last said it runs (for the Discord card between turns).
    pub reported_model: HashMap<String, String>,
    /// Tool calls so far in each running turn (a long, busy turn glows gold).
    pub tool_calls: HashMap<String, usize>,
    /// Running turns that shared their project folder with another running agent.
    pub shared_turns: HashSet<String>,
    pub presence: polaris_core::discord::Presence,
    pub started_at: u64,
    ticks: u64,
}

impl App {
    fn new() -> (Self, Task<Msg>) {
        let (store, notice) = match Store::open_default() {
            Ok(s) => (s, None),
            Err(e) => (
                Store::open(std::env::temp_dir().join("polaris-rust-state.json")).expect("temp state"),
                Some(format!("Could not read saved state ({e:#}). Starting empty.")),
            ),
        };
        // A run that was cut off by quitting did not finish.
        let mut store = store;
        for task in store.state.tasks.iter_mut().filter(|t| t.last_status == polaris_core::schedule::RunStatus::Running) {
            task.last_status = polaris_core::schedule::RunStatus::Failed;
            task.last_error = Some("Polaris closed during the run.".into());
        }
        let dark = match std::env::var("POLARIS_THEME").ok().as_deref() {
            Some("light") => false,
            Some("dark") => true,
            _ => store.state.settings.dark,
        };
        let default_provider = store.state.settings.default_provider;
        let client_id = if store.state.settings.discord_client_id.trim().is_empty() {
            polaris_core::discord::DEFAULT_CLIENT_ID.to_owned()
        } else {
            store.state.settings.discord_client_id.trim().to_owned()
        };
        let mut app = Self {
            companion: Default::default(),
            store,
            dark,
            active_thread: None,
            provider: default_provider,
            path_input: String::new(),
            show_hidden: false,
            editor: text_editor::Content::new(),
            attachments: vec![],
            attachments_of: HashMap::new(),
            save_soon: false,
            computer_from: HashMap::new(),
            drop_hover: false,
            menu: None,
            thread_menu: None,
            draft: None,
            prs: Default::default(),
            panel: Default::default(),
            updater: Default::default(),
            looks: Default::default(),
            setup: Default::default(),
            conn: Default::default(),
            acp: Default::default(),
            frog_preview: polaris_frog::State::Idle,
            frog_probed: false,
            palette: None,
            history: None,
            history_loading: false,
            usage_tab: crate::pages::UsageTab::Limits,
            usage_days: 30,
            import_tab: crate::pages::ImportTab::Sessions,
            folders: None,
            picked: HashSet::new(),
            reading: None,
            skill_filter: String::new(),
            skill_source: false,
            hover_thread: None,
            show_settled: false,
            show_snoozed: false,
            system_dark: true,
            utc_offset: polaris_core::settle::local_offset(),
            cursor: Point::ORIGIN,
            window: iced::Size::new(1280.0, 820.0),
            page: Page::Dashboard,
            add: None,
            new_pull: None,
            popup: None,
            model_query: String::new(),
            rail: Rail::Of(ProviderKind::Claude),
            copied: None,
            toast: None,
            frost: Frost::None,
            expanded: HashSet::new(),
            last_save: Instant::now(),
            limits: HashMap::new(),
            diff: None,
            snapshots: HashMap::new(),
            active_doc: None,
            doc_editor: text_editor::Content::new(),
            skills: vec![],
            hour: local_hour(),
            search: String::new(),
            path_open: false,
            git: HashMap::new(),
            providers: vec![],
            bwrap: polaris_core::sandbox::bwrap_available(),
            started: HashMap::new(),
            notice,
            running: HashMap::new(),
            md: HashMap::new(),
            pill_at: HashMap::new(),
            usage: None,
            usage_error: None,
            usage_loading: false,
            antigravity: None,
            opencode: None,
            codex_limits: None,
            quota_pending: 0,
            quota_at: 0,
            sources: vec![],
            importing: false,
            fresh_open: false,
            crew_tab: HashMap::new(),
            adding_agent: false,
            font_families: vec![],
            live: HashMap::new(),
            reported_model: HashMap::new(),
            tool_calls: HashMap::new(),
            shared_turns: HashSet::new(),
            presence: polaris_core::discord::Presence::start(&client_id),
            started_at: now_secs(),
            ticks: 0,
        };
        app.refresh_matugen();
        crate::uifont::set(ui_family(app.settings()).as_deref());
        crate::uifont::set_code(app.settings().code_font_family.as_deref());
        // Before the first glyph is drawn: the glyph cache keeps whatever it rasterized first.
        cosmic_text::set_smoothing(app.settings().font_smoothing);
        let layout = app.store.state.layout.clone();
        app.restore_layout(&layout);
        app.sync_acp_models();
        // `polaris /path/to/repo` opens that folder as a project.
        if let Some(id) = std::env::args().nth(1).and_then(|arg| app.thread_in(&PathBuf::from(arg))) {
            app.page = Page::Chat;
            app.active_thread = Some(id);
        }
        match std::env::var("POLARIS_SHOT_PAGE").as_deref() {
            Ok("chat") => app.page = Page::Chat,
            Ok("usage") => app.page = Page::Usage,
            Ok("appearance") => app.page = Page::Settings(Section::Appearance),
            Ok("general") => app.page = Page::Settings(Section::General),
            Ok("tools") => app.page = Page::Tools,
            Ok("menu") => {
                // The oldest thread settled, the newest with its snooze menu open.
                if let Some(old) = app.store.state.threads.iter_mut().min_by_key(|t| t.updated_at) {
                    old.settled = Some(true);
                }
                app.show_settled = true;
                app.thread_menu = app.store.state.threads.iter().max_by_key(|t| t.updated_at).map(|t| ThreadMenu { thread_id: t.id.clone(), at: Point::new(140.0, 120.0), restoring: false, snoozing: true });
                app.page = Page::Chat;
            }
            Ok(page @ ("cost" | "tokens")) => {
                app.page = Page::Usage;
                app.usage_tab = if page == "cost" { crate::pages::UsageTab::Cost } else { crate::pages::UsageTab::Tokens };
            }
            Ok("tasks") => {
                if let Some(p) = app.store.state.projects.first() {
                    let task = |title: &str, schedule| polaris_core::schedule::Task {
                        id: new_id("task"), title: title.into(), prompt: "Summarize what changed.".into(), enabled: true, schedule,
                        project_id: p.id.clone(), provider: ProviderKind::Claude, model: None, access: Access::Auto, same_thread: false,
                        thread_id: None, next_run_at: Some(now_secs() + 5000), last_run_at: None, last_status: Default::default(), last_error: None, run_count: 0,
                    };
                    app.store.state.tasks = vec![
                        task("Morning summary", polaris_core::schedule::Schedule::FixedTime { minutes: 540, weekdays: vec![1, 2, 3, 4, 5] }),
                        task("Check the build", polaris_core::schedule::Schedule::Interval { every_secs: 7200 }),
                    ];
                }
                app.page = Page::Settings(Section::ScheduledTasks);
            }
            Ok("taskform") => {
                app.page = Page::Settings(Section::ScheduledTasks);
                let _ = app.task_update(crate::tasks::TaskMsg::New);
            }
            Ok("pulls" | "prdiff") => {
                app.page = Page::PullRequests;
            }
            Ok("palette") => {
                app.palette = Some(Default::default());
            }
            Ok("custom") => {
                app.page = Page::Settings(Section::Appearance);
                let _ = app.look_update(crate::looks::LookMsg::Customize);
            }
            Ok("snapshots") => {
                app.store.state.settings.snapshots = true;
                app.page = Page::Settings(Section::SnapShots);
            }
            Ok("connections") => app.page = Page::Settings(Section::Connections),
            Ok("providers") => app.page = Page::Settings(Section::Providers),
            Ok("providersask") => {
                app.page = Page::Settings(Section::Providers);
                let ask = crate::providers_view::SetupMsg::Ask(polaris_core::model::ProviderKind::Claude, polaris_core::setup::Action::Install);
                let _ = app.setup_update(ask);
            }
            Ok("skills") => {
                app.page = Page::Skills;
                app.load_skills();
            }
            Ok("import") => {
                app.page = Page::Import;
                app.sources = polaris_core::import::discover();
                app.folders = Some(polaris_core::import::scan_sessions());
            }
            _ => {}
        }
        if app.active_thread.is_none() && app.store.state.settings.open_last_thread {
            app.active_thread = app
                .store
                .state
                .threads
                .iter()
                .filter(|t| app.project(&t.project_id).is_some_and(|p| !p.hidden))
                .max_by_key(|t| t.updated_at)
                .map(|t| t.id.clone());
        }
        let all_git = Task::batch([app.git_all(), app.refresh_git()]);
        let first_run = app.store.state.projects.is_empty() && polaris_core::import::default_db().exists();
        let import = if first_run {
            let found = polaris_core::import::discover().into_iter().filter(|s| s.path == polaris_core::import::default_db()).collect();
            vec![app.import_task(found)]
        } else {
            vec![]
        };
        if let Some(id) = app.active_thread.clone() {
            app.markdown_for(&id);
        }
        let custom = app.settings().custom_font.as_ref().and_then(polaris_core::font::load).map(|b| iced::font::load(b).map(|r| Msg::FontLoaded(r.map_err(|e| format!("{e:?}")))));
        let open = app.load_pulls(Default::default(), Default::default());
        let signed = if app.page == Page::Settings(Section::Providers) { app.setup_update(crate::providers_view::SetupMsg::Check) } else { Task::none() };
        let usage = Task::batch([app.fetch_usage(), app.fetch_quota(false), app.load_history(), open, signed, app.load_backdrop()]);
        if let Some(t) = app.active_thread.as_deref().and_then(|id| app.thread(id)) {
            app.editor = text_editor::Content::with_text(&t.draft);
        }
        app.sync_presence();
        let probe = Task::perform(async { tokio::time::sleep(std::time::Duration::from_millis(2500)).await }, |_| Msg::FrogProbe);
        let scale = iced::window::latest().and_then(iced::window::scale_factor).map(|s| { crate::bot::set_scale(s); Msg::Nothing });
        let boot = Task::batch([all_git, scale, probe, load_providers(), usage, iced::system::theme().map(Msg::SystemTheme), started_again()].into_iter().chain(custom).chain(import).chain(crate::shot::boot()));
        (app, boot)
    }

    /// The smallest percent left for the open thread's model (`None` while unknown or without limits).
    pub fn usage_left(&self) -> Option<f32> {
        let t = self.thread(self.active_thread.as_deref()?)?;
        self.usage_left_for(t.provider, t.model.as_deref())
    }

    pub fn usage_left_for(&self, p: ProviderKind, model: Option<&str>) -> Option<f32> {
        self.limits_for(p, model).iter().map(|w| 100.0 - w.used).reduce(f32::min)
    }

    /// The limits a model runs into: Claude's session and weekly (and the Opus or Sonnet weekly only
    /// for that model), Codex's, and OpenCode Go's for Go models. OpenCode's free models have none.
    pub fn limits_for(&self, p: ProviderKind, model: Option<&str>) -> Vec<&polaris_core::usage::Window> {
        let model = model.unwrap_or(catalog::default_model(p).id).to_ascii_lowercase();
        match p {
            ProviderKind::Claude => self.usage.iter().flat_map(|u| &u.windows).filter(|w| limit_applies(&w.label, &model)).collect(),
            ProviderKind::Codex => self.codex_limits.iter().flatten().flatten().collect(),
            ProviderKind::OpenCode if model.starts_with("opencode-go/") => self.opencode.iter().flatten().flat_map(|o| &o.go).collect(),
            ProviderKind::OpenCode => vec![],
            ProviderKind::Antigravity => self.antigravity.iter().flatten().flatten().collect(),
            // These CLIs do not report their limits.
            ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi | ProviderKind::Acp => vec![],
        }
    }

    /// The open thread ran out of usage: its limit is at 0 %, or its last turn ended on a limit error.
    pub fn out_of_usage(&self) -> bool {
        let Some(t) = self.active_thread.as_deref().and_then(|id| self.thread(id)) else { return false };
        let hit = matches!(t.messages.last(), Some(Message::Error { text }) if is_limit_error(text));
        hit || self.usage_left_for(t.provider, t.model.as_deref()).is_some_and(|l| l <= 0.0)
    }

    pub fn fetch_usage(&mut self) -> Task<Msg> {
        if self.usage_loading {
            return Task::none();
        }
        self.usage_loading = true;
        Task::perform(async { polaris_core::usage::fetch().await.map_err(|e| format!("{e:#}")) }, Msg::UsageLoaded)
    }

    /// Antigravity and OpenCode, unless read within the last minute (or `force`).
    pub fn fetch_quota(&mut self, force: bool) -> Task<Msg> {
        if self.quota_pending > 0 || (!force && now_secs().saturating_sub(self.quota_at) < 60) {
            return Task::none();
        }
        self.quota_pending = 3;
        self.quota_at = now_secs();
        Task::batch([
            Task::perform(async { polaris_core::quota::antigravity().await.map_err(|e| format!("{e:#}")) }, Msg::AntigravityLoaded),
            Task::perform(async { polaris_core::quota::opencode().await.map_err(|e| format!("{e:#}")) }, Msg::OpenCodeLoaded),
            Task::perform(async { polaris_core::quota::codex().await.map_err(|e| format!("{e:#}")) }, Msg::CodexLimitsLoaded),
        ])
    }

    /// Reads every project's branch and changes again.
    pub fn git_all(&self) -> Task<Msg> {
        Task::batch(self.store.state.projects.iter().map(|p| {
            let (id, dir) = (p.id.clone(), self.checkout_path(p).clone());
            Task::perform(
                async move { tokio::task::spawn_blocking(move || polaris_core::git::info(&dir)).await.ok().flatten() },
                move |g| Msg::GitLoaded(id.clone(), g),
            )
        }))
    }

    /// Shows a short message at the bottom of the window for a moment.
    pub fn show_toast(&mut self, text: String) -> Task<Msg> {
        let n = self.toast.as_ref().map_or(1, |(_, id)| id + 1);
        self.toast = Some((text, n));
        Task::perform(tokio::time::sleep(std::time::Duration::from_millis(1800)), move |_| Msg::ToastDone(n))
    }

    pub fn settings(&self) -> &Settings {
        &self.store.state.settings
    }

    fn import_task(&mut self, sources: Vec<polaris_core::import::Source>) -> Task<Msg> {
        self.importing = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || polaris_core::import::gather(&sources).map_err(|e| format!("{e:#}")))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            Msg::Imported,
        )
    }

    fn refresh_git(&self) -> Task<Msg> {
        let Some(t) = self.active_thread.as_deref().and_then(|id| self.thread(id)) else { return Task::none() };
        let Some(p) = self.project(&t.project_id) else { return Task::none() };
        let (id, dir) = (p.id.clone(), self.checkout_path(p).clone());
        Task::batch([
            Task::perform(
                async move { tokio::task::spawn_blocking(move || polaris_core::git::info(&dir)).await.ok().flatten() },
                move |g| Msg::GitLoaded(id.clone(), g),
            ),
            self.panel_load(p),
        ])
    }

    pub fn tokens(&self) -> Tokens {
        let settings = &self.store.state.settings;
        let dark = if settings.follow_system { self.system_dark } else { self.dark };
        let mut t = self.theme_tokens(&settings.theme, dark);
        t.scale = self.store.state.settings.text_scale;
        t
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.store.state.projects.iter().find(|p| p.id == id)
    }

    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.store.state.threads.iter().find(|t| t.id == id)
    }

    /// The latest thread of the project in a folder. Both are made when they are not there yet.
    fn thread_in(&mut self, dir: &Path) -> Option<String> {
        let id = self.store.add_project(dir).ok()?;
        self.latest_thread_of(&id).or_else(|| self.store.add_thread(&id, ProviderKind::Claude).ok())
    }

    fn latest_thread_of(&self, project_id: &str) -> Option<String> {
        self.store
            .state
            .threads
            .iter()
            .filter(|t| t.project_id == project_id)
            .max_by_key(|t| t.updated_at)
            .map(|t| t.id.clone())
    }

    fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            // The palette's keys work wherever focus is.
            event::listen_with(|ev, _, _| match ev {
                event::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => match key.as_ref() {
                    iced::keyboard::Key::Character("k") if modifiers.control() => Some(Msg::Palette(crate::palette::PaletteMsg::Toggle)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => Some(Msg::Palette(crate::palette::PaletteMsg::Close)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown) => Some(Msg::Palette(crate::palette::PaletteMsg::Move(1))),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowRight) => Some(Msg::TuneStep(1)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowLeft) => Some(Msg::TuneStep(-1)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Home) => Some(Msg::TuneEnd(false)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::End) => Some(Msg::TuneEnd(true)),
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp) => Some(Msg::Palette(crate::palette::PaletteMsg::Move(-1))),
                    _ => None,
                },
                _ => None,
            }),
            event::listen_with(|ev, status, _window| match ev {
                event::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Msg::CursorMoved(position)),
                // Printable keys no focused widget used: they belong in the composer.
                event::Event::Keyboard(iced::keyboard::Event::KeyPressed { text: Some(txt), modifiers, .. })
                    if status == event::Status::Ignored
                        && !modifiers.control()
                        && !modifiers.alt()
                        && !modifiers.logo()
                        && txt.chars().all(|c| !c.is_control()) =>
                {
                    Some(Msg::TypeAhead(txt.to_string()))
                }
                event::Event::Keyboard(iced::keyboard::Event::KeyPressed { key: iced::keyboard::Key::Character(c), modifiers, .. })
                    if modifiers.control() =>
                {
                    c.as_str().parse::<usize>().ok().filter(|n| (1..=9).contains(n)).map(|n| Msg::QuickModel(n - 1))
                }
                event::Event::Window(iced::window::Event::FileDropped(path)) => Some(Msg::AttachPaths(vec![path])),
                event::Event::Window(iced::window::Event::FileHovered(_)) => Some(Msg::DropHover(true)),
                event::Event::Window(iced::window::Event::FilesHoveredLeft) => Some(Msg::DropHover(false)),
                _ => None,
            }),
            iced::time::every(std::time::Duration::from_secs(5)).map(|_| Msg::Tick),
            if self.settings().snapshots {
                iced::time::every(std::time::Duration::from_secs(1)).map(|_| Msg::Snap(crate::snapshots::SnapMsg::Poll))
            } else {
                Subscription::none()
            },
            iced::window::resize_events().map(|(_, size)| Msg::WindowResized(size)),
            iced::system::theme_changes().map(Msg::SystemTheme),
        ])
    }

    /// Markdown cache for a thread, built on first use.
    pub fn markdown_for(&mut self, thread_id: &str) {
        if self.md.contains_key(thread_id) {
            return;
        }
        let cache = self
            .thread(thread_id)
            .map(|t| {
                t.messages
                    .iter()
                    .map(|m| match m {
                        Message::Assistant { text } => Some(markdown::Content::parse(text)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.md.insert(thread_id.to_owned(), cache);
    }

    /// A dialog (new chat, add project, new pull request, diff, palette) is open.
    pub fn modal_open(&self) -> bool {
        self.fresh_open || self.add.is_some() || self.new_pull.is_some() || self.diff.is_some() || self.palette.is_some()
    }

    /// Every message goes through here: when a dialog opens, the window is
    /// captured first (the dialog hidden for that frame) and blurred behind it.
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        if matches!(msg, Msg::CursorMoved(_) | Msg::Editor(_) | Msg::DocEditor(_) | Msg::Send) { self.companion.control(crate::companion::Control::Activity); }
        let was = self.modal_open();
        let (thread_before, text_before) = (self.active_thread.clone(), self.editor.text());
        let task = self.update_inner(msg);
        self.swap_draft(thread_before, text_before);
        self.keep_layout();
        match (was, self.modal_open()) {
            (false, true) => {
                self.frost = Frost::Capturing;
                let shot = iced::window::latest().and_then(iced::window::screenshot).map(Msg::FrostShot);
                // A window that cannot be captured (minimised, say) still opens the dialog.
                let fallback = Task::perform(tokio::time::sleep(std::time::Duration::from_millis(250)), |_| Msg::Frosted(None));
                Task::batch([task, shot, fallback])
            }
            (true, false) => {
                self.frost = Frost::None;
                task
            }
            _ => task,
        }
    }

    /// The arrangement as it is now, in the form the state file keeps.
    fn layout(&self) -> Layout {
        use crate::pages::{ImportTab, UsageTab};
        let mut panel_closed: Vec<String> = crate::panel::Section::ALL.iter().filter(|s| self.panel.closed.contains(s)).map(|s| s.key().to_owned()).collect();
        panel_closed.sort();
        let mut open_dirs: Vec<PathBuf> = self.panel.open_dirs.iter().cloned().collect();
        open_dirs.sort();
        Layout {
            window: (self.window.width > 0.0 && self.window.height > 0.0).then_some((self.window.width, self.window.height)),
            panel_closed,
            open_dirs,
            show_settled: self.show_settled,
            show_snoozed: self.show_snoozed,
            usage_tab: match self.usage_tab {
                UsageTab::Cost => "cost",
                UsageTab::Tokens => "tokens",
                UsageTab::Limits => "limits",
            }
            .into(),
            usage_days: self.usage_days,
            import_tab: match self.import_tab {
                ImportTab::Sessions => "sessions",
                ImportTab::Apps => "apps",
            }
            .into(),
        }
    }

    /// Puts a saved arrangement back (at startup).
    fn restore_layout(&mut self, l: &Layout) {
        use crate::pages::{ImportTab, UsageTab};
        self.panel.closed = crate::panel::Section::ALL.into_iter().filter(|s| l.panel_closed.iter().any(|k| k == s.key())).collect();
        self.panel.open_dirs = l.open_dirs.iter().filter(|d| d.is_dir()).cloned().collect();
        self.show_settled |= l.show_settled;
        self.show_snoozed |= l.show_snoozed;
        match l.usage_tab.as_str() {
            "cost" => self.usage_tab = UsageTab::Cost,
            "tokens" => self.usage_tab = UsageTab::Tokens,
            "limits" => self.usage_tab = UsageTab::Limits,
            _ => {}
        }
        if l.usage_days > 0 {
            self.usage_days = l.usage_days;
        }
        match l.import_tab.as_str() {
            "sessions" => self.import_tab = ImportTab::Sessions,
            "apps" => self.import_tab = ImportTab::Apps,
            _ => {}
        }
        if let Some((w, h)) = l.window {
            self.window = iced::Size::new(w, h);
        }
    }

    /// Notes a changed arrangement; it is written with the next save.
    fn keep_layout(&mut self) {
        let now = self.layout();
        if now != self.store.state.layout {
            self.store.state.layout = now;
            self.save_soon = true;
        }
    }

    /// Each thread keeps its own unsent text and attachments: leaving a thread stores them with it,
    /// opening one brings its own back. A message that both switched threads and filled the
    /// composer (a pull request review, a fresh chat) keeps what it filled in.
    fn swap_draft(&mut self, before: Option<String>, text_before: String) {
        let text_now = self.editor.text();
        if self.active_thread == before {
            if text_now != text_before
                && let Some(t) = before.as_deref().and_then(|id| self.store.thread_mut(id))
            {
                t.draft = draft_of(&text_now);
                self.save_soon = true;
            }
            return;
        }
        let filled = text_now != text_before;
        if let Some(old) = before {
            if let Some(t) = self.store.thread_mut(&old) {
                t.draft = draft_of(&text_before);
            }
            let held = std::mem::take(&mut self.attachments);
            if !held.is_empty() {
                self.attachments_of.insert(old, held);
            }
        }
        if let Some(new) = self.active_thread.clone() {
            self.attachments = self.attachments_of.remove(&new).unwrap_or_default();
            if !filled {
                let draft = self.thread(&new).map(|t| t.draft.clone()).unwrap_or_default();
                self.editor = text_editor::Content::with_text(&draft);
            } else if let Some(t) = self.store.thread_mut(&new) {
                t.draft = draft_of(&text_now);
            }
        }
        self.save_soon = true;
    }

    fn update_inner(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Star(c) => self.companion.control(c),
            Msg::FrostShot(shot) => {
                if matches!(self.frost, Frost::Capturing) {
                    self.frost = Frost::Open { since: Instant::now(), picture: None };
                    let (w, h, rgba) = (shot.size.width, shot.size.height, shot.rgba.to_vec());
                    return Task::perform(async move { tokio::task::spawn_blocking(move || frost_picture(w, h, rgba)).await.ok().flatten() }, Msg::Frosted);
                }
            }
            Msg::Frosted(picture) => match &mut self.frost {
                Frost::Capturing => self.frost = Frost::Open { since: Instant::now(), picture: None },
                Frost::Open { picture: slot @ None, .. } => *slot = picture.map(|p| (p, Instant::now())),
                _ => {}
            },
            Msg::SelectThread(id) => {
                (self.panel.note, self.panel.picking) = (None, false);
                self.adding_agent = false;
                // A thread with several agents opens on the tab seen last.
                let id = match self.crew_tab.get(&id) {
                    Some(tab) if self.thread(tab).is_some_and(|t| t.lead.as_deref() == Some(id.as_str())) => tab.clone(),
                    _ => id,
                };
                self.markdown_for(&id);
                self.active_thread = Some(id);
                self.menu = None;
                self.page = Page::Chat;
                return self.refresh_git();
            }
            Msg::GoImport => {
                self.page = Page::Import;
                self.notice = None;
                self.sources = polaris_core::import::discover();
                return scan_sessions();
            }
            Msg::Import(sources) => {
                if !self.importing {
                    self.notice = Some("Importing…".into());
                    return self.import_task(sources);
                }
            }
            Msg::ImportPick => return Task::perform(pick_folder(), Msg::ImportPicked),
            Msg::ImportPicked(dir) => {
                let Some(dir) = dir else { return Task::none() };
                let found = polaris_core::import::in_folder(&dir);
                if found.is_empty() {
                    self.notice = Some(format!("Nothing to import in {}", dir.display()));
                } else {
                    for s in found {
                        if !self.sources.iter().any(|x| x.path == s.path) {
                            self.sources.insert(0, s);
                        }
                    }
                    self.notice = None;
                }
            }
            Msg::GoUsage => {
                self.page = Page::Usage;
                return Task::batch([self.fetch_usage(), self.fetch_quota(false), self.load_history()]);
            }
            Msg::AntigravityLoaded(r) => {
                self.quota_pending = self.quota_pending.saturating_sub(1);
                self.antigravity = Some(r);
            }
            Msg::OpenCodeLoaded(r) => {
                self.quota_pending = self.quota_pending.saturating_sub(1);
                self.opencode = Some(r);
            }
            Msg::CodexLimitsLoaded(r) => {
                self.quota_pending = self.quota_pending.saturating_sub(1);
                self.codex_limits = Some(r);
            }
            Msg::ContinueAfterLimit => {
                let Some(id) = self.active_thread.clone() else { return Task::none() };
                return self.start_turn(id, CONTINUE_PROMPT.to_owned(), vec![]);
            }
            Msg::Imported(r) => {
                self.importing = false;
                match r.and_then(|found| polaris_core::import::add(&mut self.store, found).map_err(|e| format!("{e:#}"))) {
                    Ok(n) => {
                        self.notice = Some(n.to_string());
                        if self.active_thread.is_none() {
                            self.active_thread = self.store.state.threads.iter().max_by_key(|t| t.updated_at).map(|t| t.id.clone());
                        }
                        if let Some(id) = self.active_thread.clone() {
                            self.markdown_for(&id);
                        }
                        return self.refresh_git();
                    }
                    Err(e) => self.notice = Some(format!("Import failed: {e}")),
                }
            }
            Msg::Asked(folder) => {
                let front = iced::window::latest().and_then(|id| Task::batch([iced::window::minimize(id, false), iced::window::gain_focus(id)]));
                let open = folder.and_then(|dir| self.thread_in(&dir)).map_or(Task::none(), |id| Task::done(Msg::SelectThread(id)));
                return Task::batch([front, open]);
            }
            Msg::GoHome => {
                self.page = Page::Dashboard;
                self.hour = local_hour();
                return Task::batch([self.fetch_quota(false), self.load_history(), self.load_pulls(Default::default(), Default::default())]);
            }
            Msg::GoWorkspace => self.page = Page::Workspace,
            Msg::GoTools => self.page = Page::Tools,
            Msg::GoSkills => {
                self.load_skills();
                self.page = Page::Skills;
            }
            Msg::NewDoc => match self.store.add_doc() {
                Ok(id) => {
                    self.doc_editor = text_editor::Content::new();
                    self.active_doc = Some(id);
                }
                Err(e) => self.notice = Some(format!("{e:#}")),
            },
            Msg::OpenDoc(id) => {
                let text = self.store.state.docs.iter().find(|d| d.id == id).map(|d| d.text.clone()).unwrap_or_default();
                self.doc_editor = text_editor::Content::with_text(&text);
                self.active_doc = Some(id);
            }
            Msg::DocEditor(action) => {
                let edit = action.is_edit();
                self.doc_editor.perform(action);
                if edit {
                    if let Some(id) = self.active_doc.clone() {
                        let text = self.doc_editor.text();
                        if let Some(d) = self.store.doc_mut(&id) {
                            d.text = text;
                            d.updated_at = now_secs();
                        }
                        self.persist();
                    }
                }
            }
            Msg::DocTitle(title) => {
                if let Some(id) = self.active_doc.clone() {
                    if let Some(d) = self.store.doc_mut(&id) {
                        d.title = title;
                    }
                    self.persist();
                }
            }
            Msg::DeleteDoc(id) => {
                self.active_doc = None;
                let r = self.store.delete_doc(&id);
                self.report(r);
            }
            Msg::DragWindow => return iced::window::latest().and_then(iced::window::drag),
            Msg::Minimize => return iced::window::latest().and_then(|id| iced::window::minimize(id, true)),
            Msg::ToggleMaximize => return iced::window::latest().and_then(iced::window::toggle_maximize),
            Msg::CloseWindow => {
                // The draft typed last is saved on the way out.
                if let Some(t) = self.active_thread.clone().and_then(|id| self.store.thread_mut(&id)) {
                    t.draft = draft_of(&self.editor.text());
                }
                self.persist();
                // The process may take a moment longer than the window.
                polaris_core::instance::release();
                return iced::window::latest().and_then(iced::window::close);
            }
            Msg::ResizeEdge(dir) => return iced::window::latest().and_then(move |id| iced::window::drag_resize(id, dir)),
            Msg::ToggleWork(id, idx) => {
                let key = (id, idx);
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
            }
            Msg::ShowEarlier(id) => *self.limits.entry(id).or_insert(60) += 60,
            Msg::CloseDiff => self.diff = None,
            Msg::DiffLoaded(text) => self.diff = Some(text),
            Msg::ShowDiff(thread_id, files) => {
                let Some(dir) = self.thread_dir(&thread_id) else {
                    return Task::none();
                };
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || polaris_core::git::diff_text(&dir, &files)).await.unwrap_or_default() },
                    Msg::DiffLoaded,
                );
            }
            Msg::TurnChanges(id, files) => {
                // With other agents in the folder at the same time, keep the files this turn's own tool calls touched.
                let shared = self.shared_turns.remove(&id);
                let files = match self.thread(&id) {
                    Some(t) => {
                        let turn = t.messages.iter().rposition(|m| matches!(m, Message::User { .. })).map_or(&t.messages[..], |i| &t.messages[i..]);
                        let summaries: Vec<&str> = turn.iter().filter_map(|m| if let Message::Tool { summary, .. } = m { Some(summary.as_str()) } else { None }).collect();
                        polaris_core::team::own_changes(files, &summaries, shared)
                    }
                    None => files,
                };
                if !files.is_empty() {
                    if let Some(t) = self.store.thread_mut(&id) {
                        t.messages.push(Message::Changes { files });
                        self.md.entry(id.clone()).or_default().push(None);
                    }
                    self.persist();
                }
            }
            Msg::OpenPopup(kind) => {
                self.popup = Some(Popup { kind });
                if kind == PopupKind::Usage {
                    let stale = self.usage.as_ref().is_none_or(|u| now_secs().saturating_sub(u.fetched_at) > 60);
                    let claude = if stale { self.fetch_usage() } else { Task::none() };
                    return Task::batch([claude, self.fetch_quota(false)]);
                }
                self.model_query.clear();
                if kind == PopupKind::Tune {
                    if let Some(t) = self.active_thread.as_deref().and_then(|id| self.thread(id)) {
                        self.rail = Rail::Of(t.provider);
                    }
                    // Ask OpenCode again which models this PC has, so a new login or install shows up.
                    return load_providers();
                }
            }
            Msg::ClosePopup => self.popup = None,
            Msg::ModelQuery(q) => self.model_query = q,
            Msg::SetRail(r) => self.rail = r,
            Msg::PickModel(id) => {
                // In the composer's picker the reasoning bar sits under the list:
                // stay open so it can be set for the new model too.
                if !self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune) {
                    self.popup = None;
                }
                if let (Some(tid), Some(m)) = (self.active_thread.clone(), catalog::find_model(&id)) {
                    if !self.provider_available(m.provider) {
                        return Task::none();
                    }
                    if let Some(t) = self.store.thread_mut(&tid) {
                        if t.provider != m.provider {
                            t.provider = m.provider;
                            t.session_id = None; // another provider cannot resume this session
                            t.fast = false;
                        }
                        t.model = Some(m.id.to_owned());
                        // A level the new model lacks becomes the closest one it has.
                        if t.effort.is_some() {
                            t.effort = Some(t.level().to_owned());
                        }
                    }
                    self.persist();
                }
            }
            Msg::TypeAhead(txt) => {
                let open = self.page == Page::Chat
                    && self.active_thread.is_some()
                    && self.popup.is_none()
                    && self.add.is_none()
                    && self.new_pull.is_none()
                    && self.menu.is_none()
;
                if open {
                    use text_editor::{Action, Edit, Motion};
                    // Keep the draft and add to its end, as if the caret had been there.
                    self.editor.perform(Action::Move(Motion::DocumentEnd));
                    for c in txt.chars() {
                        self.editor.perform(Action::Edit(Edit::Insert(c)));
                    }
                    return iced::widget::operation::focus(COMPOSER_ID);
                }
            }
            Msg::QuickModel(n) => {
                if self.page == Page::Chat {
                    if let Some(m) = catalog::models().get(n).filter(|m| self.provider_available(m.provider)) {
                        return self.update(Msg::PickModel(m.id.to_owned()));
                    }
                }
            }
            Msg::PickAccess(a) => {
                self.popup = None;
                if let Some(tid) = self.active_thread.clone() {
                    if let Some(t) = self.store.thread_mut(&tid) {
                        t.access = a;
                    }
                    self.persist();
                }
            }
            Msg::ToggleFavorite(id) => {
                let f = &mut self.store.state.settings.favorites;
                match f.iter().position(|x| *x == id) {
                    Some(i) => {
                        f.remove(i);
                    }
                    None => f.push(id),
                }
                self.persist();
            }
            Msg::OpenAdd => {
                self.menu = None;
                self.popup = None;
                self.add = Some(AddProject::new());
            }
            Msg::CloseAdd => self.add = None,
            Msg::NewPull(m) => return self.new_pull_update(m),
            Msg::AddPick(src) => {
                if let Some(a) = &mut self.add {
                    a.source = src;
                    a.input.clear();
                    a.error = None;
                }
            }
            Msg::AddInput(s) => {
                if let Some(a) = &mut self.add {
                    a.input = s;
                    a.error = None;
                }
            }
            Msg::AddDest(s) => {
                if let Some(a) = &mut self.add {
                    a.dest = s;
                }
            }
            Msg::AddBrowse => return Task::perform(pick_folder(), Msg::AddBrowsed),
            Msg::AddBrowsed(Some(p)) => {
                if let Some(a) = &mut self.add {
                    if a.source == Some(AddSource::Folder) {
                        a.input = p.to_string_lossy().into_owned();
                    } else {
                        a.dest = p.to_string_lossy().into_owned();
                    }
                }
            }
            Msg::AddBrowsed(None) => {}
            Msg::AddSubmit => {
                let Some(a) = &mut self.add else { return Task::none() };
                let Some(src) = a.source else { return Task::none() };
                if a.busy {
                    return Task::none();
                }
                let input = a.input.clone();
                let parent = polaris_core::clone::expand_home(&a.dest);
                a.error = None;
                match src {
                    AddSource::Folder => {
                        let p = polaris_core::clone::expand_home(&input);
                        if !p.is_dir() {
                            a.error = Some("That folder does not exist".into());
                            return Task::none();
                        }
                        return Task::done(Msg::AddFinished(Ok(p)));
                    }
                    AddSource::New => {
                        return Task::done(Msg::AddFinished(polaris_core::clone::create_folder(&parent, &input, true).map_err(|e| format!("{e:#}"))));
                    }
                    AddSource::Clone(host) => {
                        a.busy = true;
                        return Task::perform(
                            async move { polaris_core::clone::clone_repo(host, &input, &parent).await.map_err(|e| format!("{e:#}")) },
                            Msg::AddFinished,
                        );
                    }
                }
            }
            Msg::AddFinished(Err(e)) => {
                if let Some(a) = &mut self.add {
                    a.busy = false;
                    a.error = Some(e);
                }
            }
            Msg::AddFinished(Ok(path)) => {
                // A clone that worked is offered again next time.
                if let Some(AddProject { source: Some(AddSource::Clone(host)), input, .. }) = self.add.take()
                    && let Ok(url) = polaris_core::clone::clone_url(host, &input)
                {
                    self.store.state.note_clone(&url);
                }
                match self.store.add_project(&path) {
                    Ok(id) => {
                        self.page = Page::Chat;
                        self.active_thread = self.latest_thread_of(&id).or_else(|| self.store.add_thread(&id, self.provider).ok());
                        self.notice = None;
                        return self.refresh_git();
                    }
                    Err(e) => self.notice = Some(format!("Could not add project: {e:#}")),
                }
            }
            Msg::Search(q) => self.search = q,
            Msg::SetDefaultProvider(p) => {
                self.store.state.settings.default_provider = p;
                self.provider = p;
                self.persist();
            }
            Msg::TogglePathInput => {
                self.popup = None;
                self.path_open = !self.path_open;
            }
            Msg::OpenPath(p) => {
                // A path starting with "-" must not be read as an option.
                let p = if p.to_string_lossy().starts_with('-') { PathBuf::from(".").join(p) } else { p };
                polaris_core::platform::open_path(&p);
            }
            Msg::OpenSettings => {
                self.page = Page::Settings(Section::General);
                self.menu = None;
            }
            Msg::CloseSettings => self.page = Page::Dashboard,
            Msg::GoSection(s) => {
                self.popup = None;
                self.page = Page::Settings(s);
                self.draft = None;
                if s == Section::Providers {
                    return Task::batch([load_providers(), self.setup_update(crate::providers_view::SetupMsg::Check)]);
                }
                if s == Section::Appearance && self.font_families.is_empty() {
                    return Task::perform(async { tokio::task::spawn_blocking(polaris_core::font::system_families).await.unwrap_or_default() }, Msg::FamiliesLoaded);
                }
            }
            Msg::Scale(delta) => {
                let s = &mut self.store.state.settings;
                s.text_scale = ((s.text_scale + delta) * 100.0).round().clamp(80.0, 140.0) / 100.0;
                self.persist();
            }
            Msg::Toggle(flag) => {
                let s = &mut self.store.state.settings;
                match flag {
                    Flag::ConfirmDelete => s.confirm_delete = !s.confirm_delete,
                    Flag::OpenLastThread => s.open_last_thread = !s.open_last_thread,
                    Flag::RightPanel => s.show_right_panel = !s.show_right_panel,
                    Flag::Calm => s.calm = !s.calm,
                    Flag::FontSmoothing => s.font_smoothing = !s.font_smoothing,
                    Flag::ComposerBeam => s.composer_beam = !s.composer_beam,
                    Flag::IdleBeam => s.idle_beam = !s.idle_beam,
                    Flag::UsageAlways => s.usage_always_show = !s.usage_always_show,
                    Flag::IsolateNew => s.isolate_new_projects = !s.isolate_new_projects,
                    Flag::SidebarArtwork => s.sidebar_artwork = !s.sidebar_artwork,
                    Flag::Discord => s.discord = !s.discord,
                    Flag::TeamBriefing => s.team_briefing = !s.team_briefing,
                    Flag::DiscordProject => s.discord_show_project = !s.discord_show_project,
                    Flag::DiscordNames => s.discord_show_names = !s.discord_show_names,
                }
                self.persist();
                self.sync_presence();
            }
            Msg::GitLoaded(id, g) => {
                match g {
                    Some(g) => self.git.insert(id, g),
                    None => self.git.remove(&id),
                };
            }
            Msg::ProvidersLoaded(p) => self.providers = p,
            Msg::NewThread(project_id) => {
                self.menu = None;
                self.page = Page::Chat;
                match self.store.add_thread(&project_id, self.provider) {
                    Ok(id) => self.active_thread = Some(id),
                    Err(e) => self.notice = Some(format!("{e:#}")),
                }
            }
            Msg::NewComputerThread => {
                self.menu = None;
                self.page = Page::Chat;
                match self.store.computer_project().and_then(|p| self.store.add_thread(&p, self.provider)) {
                    Ok(id) => self.active_thread = Some(id),
                    Err(e) => self.notice = Some(format!("{e:#}")),
                }
            }
            Msg::DraftProject(target) => {
                self.popup = None;
                let Some(id) = self.active_thread.clone() else { return Task::none() };
                if self.store.state.movable_draft(&id) && !self.running.contains_key(&id)
                    && self.project(&target).is_some_and(|p| !p.hidden && !p.computer) {
                    self.store.thread_mut(&id).unwrap().project_id = target;
                    self.computer_from.remove(&id);
                    self.persist();
                    return self.refresh_git();
                }
            }
            Msg::ComputerThread(on) => {
                self.popup = None;
                let Some(id) = self.active_thread.clone() else { return Task::none() };
                if !self.store.state.movable_draft(&id) || self.running.contains_key(&id) {
                    return Task::none();
                }
                let target = if on {
                    match self.store.computer_project() {
                        Ok(p) => Some(p),
                        Err(e) => {
                            self.notice = Some(format!("{e:#}"));
                            None
                        }
                    }
                } else {
                    self.computer_from.remove(&id)
                };
                if let Some(target) = target {
                    let from = self.store.thread_mut(&id).map(|t| std::mem::replace(&mut t.project_id, target));
                    if let (true, Some(from)) = (on, from) {
                        self.computer_from.insert(id, from);
                    }
                    self.persist();
                    return self.refresh_git();
                }
            }
            Msg::PathInput(s) => self.path_input = s,
            Msg::AddProject => {
                let raw = self.path_input.trim().to_owned();
                let path = match raw.strip_prefix("~/") {
                    Some(rest) => polaris_core::platform::home().join(rest),
                    None => PathBuf::from(&raw),
                };
                match self.store.add_project(&path) {
                    Ok(id) => {
                        self.path_input.clear();
                        self.notice = None;
                        match self.store.add_thread(&id, self.provider) {
                            Ok(t) => self.active_thread = Some(t),
                            Err(e) => self.notice = Some(format!("{e:#}")),
                        }
                    }
                    Err(e) => self.notice = Some(format!("Could not add project: {e:#}")),
                }
            }
            Msg::ToggleHiddenSection => self.show_hidden = !self.show_hidden,
            Msg::Editor(action) => self.editor.perform(action),
            Msg::CursorMoved(p) => self.cursor = p,
            Msg::OpenMenu(project_id) => {
                self.menu = Some(ProjectMenu { project_id, at: self.cursor, mode: Menu::Main });
            }
            Msg::CloseMenu => self.menu = None,
            Msg::MenuMode(mode) => {
                if let Some(m) = &mut self.menu {
                    m.mode = mode;
                }
            }
            Msg::RenameInput(s) => {
                if let Some(ProjectMenu { mode: Menu::Rename(v), .. }) = &mut self.menu {
                    *v = s;
                }
            }
            Msg::RenameSubmit => {
                if let Some(ProjectMenu { project_id, mode: Menu::Rename(name), .. }) = self.menu.take() {
                    if !name.trim().is_empty() {
                        let r = self.store.rename_project(&project_id, name.trim().to_owned()); self.report(r);
                    }
                }
            }
            Msg::SetHidden(id, hidden) => {
                self.menu = None;
                let r = self.store.set_hidden(&id, hidden); self.report(r);
                if hidden {
                    if let Some(t) = self.active_thread.clone() {
                        if self.thread(&t).is_some_and(|t| t.project_id == id) {
                            self.active_thread = None;
                        }
                    }
                }
            }
            Msg::DeleteProject(id) => {
                self.menu = None;
                let doomed: Vec<String> = self
                    .store
                    .state
                    .threads
                    .iter()
                    .filter(|t| t.project_id == id)
                    .map(|t| t.id.clone())
                    .collect();
                for t in &doomed {
                    if let Some(h) = self.running.remove(t) {
                        h.abort();
                    }
                    self.md.remove(t);
                }
                if self.active_thread.as_ref().is_some_and(|a| doomed.contains(a)) {
                    self.active_thread = None;
                }
                let r = self.store.delete_project(&id); self.report(r);
            }
            Msg::CopyText(s) => {
                self.copied = Some(s.clone());
                let shown = crate::view::clip_chars(s.lines().next().unwrap_or(""), 48);
                return Task::batch([iced::clipboard::write(s), self.show_toast(format!("Copied {shown}"))]);
            }
            Msg::ToastDone(n) => {
                if self.toast.as_ref().is_some_and(|(_, id)| *id == n) {
                    self.toast = None;
                }
            }
            Msg::CopyPath(id) => {
                self.menu = None;
                if let Some(p) = self.project(&id) {
                    let path = if p.remote.is_some() { self.location(p) } else { self.checkout_path(p).display().to_string() };
                    self.panel.note = Some((format!("Copied {path}"), false));
                    return iced::clipboard::write(path);
                }
            }
            Msg::OpenFolder(id) => {
                self.menu = None;
                match self.project(&id) {
                    Some(p) if p.remote.is_some() => self.notice = Some(format!("This folder is on another machine: {}", self.location(p))),
                    Some(p) => return self.open_in_system(self.checkout_path(p).clone()),
                    None => {}
                }
            }
            Msg::OpenTerminal(id) => {
                self.menu = None;
                match self.project(&id) {
                    Some(p) if p.remote.is_some() => self.notice = Some(format!("This folder is on another machine: {}", self.location(p))),
                    Some(p) => {
                        if let Err(e) = polaris_core::platform::open_terminal(self.checkout_path(p)) {
                            self.notice = Some(format!("Could not open a terminal: {e}"));
                        }
                    }
                    None => {}
                }
            }
            Msg::LinkClicked(uri) => {
                // Links come from model output: open web and mail links only, never
                // file:// or app-specific schemes that could launch other programs.
                let u = uri.as_str();
                let lower = u.to_ascii_lowercase();
                if ["https://", "http://", "mailto:"].iter().any(|s| lower.starts_with(s)) {
                    polaris_core::platform::open_url(u);
                } else {
                    self.notice = Some("Polaris only opens http, https and mailto links.".into());
                }
            }
            Msg::WindowResized(size) => self.window = size,
            Msg::Hover(id) => self.hover_thread = Some(id),
            Msg::Unhover(id) => {
                if self.hover_thread.as_deref() == Some(id.as_str()) {
                    self.hover_thread = None;
                }
            }
            Msg::OpenThreadMenu(thread_id) => {
                self.menu = None;
                self.utc_offset = polaris_core::settle::local_offset();
                self.thread_menu = Some(ThreadMenu { thread_id, at: self.cursor, restoring: false, snoozing: false });
            }
            Msg::ThreadSnoozeList => {
                if let Some(m) = &mut self.thread_menu {
                    m.snoozing = !m.snoozing;
                }
            }
            Msg::ConfirmRestore => {
                if let Some(menu) = &mut self.thread_menu { menu.restoring = true; }
            }
            Msg::Terminal(id) => {
                self.thread_menu = None;
                if let Some(dir) = self.thread_dir(&id) {
                    if let Err(e) = polaris_core::platform::open_terminal(&dir) {
                        self.notice = Some(e.to_string());
                    }
                }
            }
            Msg::CreateWorktree(id) => {
                self.thread_menu = None;
                let Some(th) = self.thread(&id) else { return Task::none() };
                if !self.store.state.movable_draft(&id) || self.running.contains_key(&id) { return Task::none() }
                let Some(p) = self.project(&th.project_id).filter(|p| p.remote.is_none()) else { return Task::none() };
                let base = polaris_core::worktree::current_branch(&p.path);
                let root = polaris_core::store::home_dir().join("worktrees");
                match polaris_core::worktree::create(&p.path, &root, &th.title, None) {
                    Ok(w) => {
                        self.notice = Some(format!("Working on {} in {}", w.branch, w.path.display()));
                        self.store.thread_mut(&id).unwrap().worktree = Some(polaris_core::model::WorktreeRef { path: w.path, branch: w.branch, base });
                        self.persist();
                        return self.refresh_git();
                    }
                    Err(e) => self.notice = Some(e.to_string()),
                }
            }
            Msg::SaveCheckpoint(ref id) | Msg::RestoreCheckpoint(ref id) => {
                use polaris_core::checkpoint as cp;
                let restore = matches!(msg, Msg::RestoreCheckpoint(_));
                let menu = self.thread_menu.take();
                if restore && !menu.is_some_and(|m| m.restoring && m.thread_id == *id) { return Task::none() }
                let Some(dir) = self.thread_dir(id) else { return Task::none() };
                if self.running.keys().any(|k| self.thread_dir(k).as_ref() == Some(&dir)) {
                    self.notice = Some("Wait for agents in this checkout to finish.".into());
                    return Task::none();
                }
                let target = cp::ref_for(id, "manual");
                self.notice = Some(if !restore {
                    cp::capture(&dir, &target).map(|_| "Checkpoint saved.".to_string())
                } else if !cp::exists(&dir, &target) {
                    Ok("Save a checkpoint first.".into())
                } else {
                    let backup = cp::ref_for(id, "safety");
                    cp::restore(&dir, &target, &backup)
                        .map(|ok| if ok { format!("Restored. Previous files saved at {backup}") } else { "Checkpoint unavailable.".into() })
                }.unwrap_or_else(|e| format!("{e:#}")));
                return self.refresh_git();
            }
            Msg::CloseThreadMenu => self.thread_menu = None,
            Msg::Settle(id, settled) => self.file_thread(&id, |t| {
                t.revive();
                t.settled = Some(settled);
            }),
            Msg::Snooze(id, until) => self.file_thread(&id, |t| {
                t.revive();
                (t.snoozed_at, t.snoozed_until) = (Some(now_secs().max(t.updated_at)), Some(until));
            }),
            Msg::Wake(id) => self.file_thread(&id, |t| (t.snoozed_at, t.snoozed_until) = (None, None)),
            Msg::ProjectMenuFromThread(project_id) => {
                let at = self.thread_menu.take().map(|m| m.at).unwrap_or(self.cursor);
                self.menu = Some(ProjectMenu { project_id, at, mode: Menu::Main });
            }
            Msg::ToggleSettled => self.show_settled = !self.show_settled,
            Msg::ToggleSnoozed => self.show_snoozed = !self.show_snoozed,
            Msg::SetTheme(id) => {
                self.store.state.settings.theme = id;
                let r = self.store.save();
                self.report(r);
            }
            Msg::SetScheme(scheme) => {
                let s = &mut self.store.state.settings;
                s.follow_system = scheme == Scheme::System;
                if !s.follow_system {
                    s.dark = scheme == Scheme::Dark;
                    self.dark = s.dark;
                }
                let r = self.store.save();
                self.report(r);
                return iced::system::theme().map(Msg::SystemTheme);
            }
            Msg::SystemTheme(mode) => match mode {
                iced::theme::Mode::Light => self.system_dark = false,
                iced::theme::Mode::Dark => self.system_dark = true,
                iced::theme::Mode::None => {}
            },
            Msg::HistoryLoaded(history) => {
                self.history = Some(history);
                self.history_loading = false;
            }
            Msg::Task(msg) => return self.task_update(msg),
            Msg::Pr(msg) => return self.pr_update(msg),
            Msg::Look(msg) => return self.look_update(msg),
            Msg::Setup(msg) => return self.setup_update(msg),
            Msg::Update(msg) => return self.update_update(msg),
            Msg::Conn(msg) => return self.conn_update(msg),
            Msg::Acp(msg) => return self.acp_update(msg),
            Msg::SetOrb(state, variant) => {
                if state == "reset" {
                    self.store.state.settings.orb_looks.clear();
                    self.persist();
                } else {
                    self.set_orb(&state, &variant);
                }
            }
            Msg::FrogPreview(s) => self.frog_preview = s,
            Msg::SetMascot(m) => {
                self.store.state.settings.mascot = m;
                self.persist();
            }
            Msg::FrogProbe => self.frog_probed = true,
            m @ (Msg::ToggleFast | Msg::TuneTier(_) | Msg::TuneStep(_) | Msg::TuneEnd(_)) => {
                self.tune_update(&m);
            }
            Msg::Snap(msg) => return self.snap_update(msg),
            Msg::Panel(msg) => return self.panel_update(msg),
            Msg::GoPulls => return self.open_pulls_page(),
            Msg::Palette(msg) => return self.palette_update(msg),
            Msg::Nothing => {}
            Msg::HideFirstSteps => {
                self.store.state.settings.first_steps_hidden = true;
                self.persist();
            }
            Msg::UsageTab(tab) => self.usage_tab = tab,
            Msg::UsageDays(days) => self.usage_days = days,
            Msg::ImportTab(tab) => self.import_tab = tab,
            Msg::SessionsScanned(found) => {
                self.picked.retain(|p| found.iter().any(|f| &f.path == p));
                self.folders = Some(found);
            }
            Msg::PickFolder(path) => {
                if !self.picked.remove(&path) {
                    self.picked.insert(path);
                }
            }
            Msg::PickAll(all) => {
                self.picked = if all { self.folders.iter().flatten().map(|f| f.path.clone()).collect() } else { HashSet::new() };
            }
            Msg::ImportFolders => {
                let chosen: Vec<_> = self.folders.iter().flatten().filter(|f| self.picked.contains(&f.path)).cloned().collect();
                match polaris_core::import::import_folders(&mut self.store, chosen) {
                    Ok(report) => {
                        self.notice = Some(report.to_string());
                        self.picked.clear();
                        return self.refresh_git();
                    }
                    Err(e) => self.notice = Some(format!("Import failed: {e:#}")),
                }
            }
            Msg::SkillOpen(skill) => self.reading = Some(crate::skills_view::Reading::open(skill)),
            Msg::SkillFilter(q) => self.skill_filter = q,
            Msg::SkillSource(source) => self.skill_source = source,
            Msg::SetAutoSettle(days) => {
                self.store.state.settings.auto_settle_days = days;
                let r = self.store.save();
                self.report(r);
            }
            Msg::DeleteThread(id) => {
                self.thread_menu = None;
                // A thread goes with the agents added to it; an added agent goes alone.
                let gone: Vec<String> = if self.thread(&id).is_some_and(|t| t.lead.is_some()) {
                    vec![id.clone()]
                } else {
                    self.store.state.crew(&id).iter().map(|t| t.id.clone()).collect()
                };
                let lead = self.store.state.lead_of(&id).to_owned();
                for g in &gone {
                    if let Some(h) = self.running.remove(g) {
                        h.abort();
                    }
                    self.md.remove(g);
                    self.crew_tab.retain(|_, tab| tab != g);
                }
                if self.active_thread.as_ref().is_some_and(|a| gone.contains(a)) {
                    // Closing one agent's tab shows the thread's lead.
                    self.active_thread = (lead != id).then_some(lead);
                }
                let r = self.store.delete_thread(&id);
                self.report(r);
            }
            Msg::Stop => {
                if let Some(id) = self.active_thread.clone() {
                    if let Some(h) = self.running.remove(&id) {
                        h.abort();
                        self.companion.cancel(&id);
                        self.task_stopped(&id, "Stopped.");
                        self.finish_turn(&id);
                    }
                }
            }
            Msg::Send => return self.send(),
            Msg::Isolate(project_id, on) => {
                if on && self.project(&project_id).is_some_and(|p| p.remote.is_some()) {
                    self.menu = None;
                    self.notice = Some("Isolation only covers agents running on this computer.".into());
                    return Task::none();
                }
                if on && !self.bwrap {
                    self.notice = Some(if cfg!(target_os = "linux") { "Isolation needs bubblewrap (bwrap). Install it, then try again." } else { "Isolation is only available on Linux." }.into());
                } else {
                    let r = self.store.set_sandbox(&project_id, on);
                    self.report(r);
                    self.menu = None;
                }
            }
            Msg::FreshOpen => self.fresh_open = true,
            Msg::PickAgent(id) => {
                let lead = self.store.state.lead_of(&id).to_owned();
                self.crew_tab.insert(lead, id.clone());
                self.panel.note = None;
                self.markdown_for(&id);
                self.active_thread = Some(id);
                self.page = Page::Chat;
            }
            Msg::ToggleAddAgent => self.adding_agent = !self.adding_agent,
            Msg::FreshClose => self.fresh_open = false,
            Msg::FreshStart(mode) => return self.fresh_start(mode),
            Msg::PickAttachments => {
                if !polaris_core::platform::has_dialog() {
                    self.notice = Some("No file dialog found. Install xdg-desktop-portal, zenity or kdialog, or drop files onto the window.".into());
                    return Task::none();
                }
                return Task::perform(pick_files(), Msg::AttachPaths);
            }
            Msg::DropHover(on) => self.drop_hover = on,
            Msg::NewLine => {
                use crate::composer_lists::{NewLine, on_new_line};
                use text_editor::{Action, Edit, Motion};
                let line_no = self.editor.cursor().position.line;
                let line = self.editor.line(line_no).map(|l| l.text.into_owned()).unwrap_or_default();
                match on_new_line(&line) {
                    NewLine::Plain => self.editor.perform(Action::Edit(Edit::Enter)),
                    NewLine::Continue(prefix) => {
                        self.editor.perform(Action::Edit(Edit::Enter));
                        self.editor.perform(Action::Edit(Edit::Paste(std::sync::Arc::new(prefix))));
                    }
                    NewLine::EndList => {
                        self.editor.perform(Action::Move(Motion::End));
                        self.editor.perform(Action::Select(Motion::Home));
                        self.editor.perform(Action::Edit(Edit::Backspace));
                    }
                }
            }
            Msg::Paste => {
                return Task::perform(
                    async { polaris_core::attachment::from_clipboard().await.map_err(|e| format!("{e:#}")) },
                    Msg::Pasted,
                );
            }
            Msg::Pasted(Ok(polaris_core::attachment::Pasted::Nothing)) => return iced::clipboard::read().map(Msg::PasteText),
            Msg::Pasted(Ok(polaris_core::attachment::Pasted::Text(s))) => return self.update(Msg::PasteText(Some(s))),
            Msg::Pasted(Ok(polaris_core::attachment::Pasted::Files(found))) => self.attachments.extend(found),
            Msg::Pasted(Err(e)) => self.notice = Some(e),
            Msg::PasteText(text) => {
                if let Some(s) = text.filter(|s| !s.is_empty()) {
                    self.editor.perform(text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(s))));
                }
            }
            Msg::AttachPaths(paths) => {
                self.drop_hover = false;
                if paths.is_empty() || self.active_thread.is_none() || self.page != Page::Chat {
                    return Task::none();
                }
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            paths.iter().map(|p| polaris_core::attachment::import(p).map_err(|e| format!("{e:#}"))).collect()
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Msg::Attached,
                );
            }
            Msg::Attached(results) => {
                for r in results {
                    match r {
                        Ok(a) => self.attachments.push(a),
                        Err(e) => self.notice = Some(e),
                    }
                }
            }
            Msg::RemoveAttachment(i) => {
                if i < self.attachments.len() {
                    self.attachments.remove(i);
                }
            }
            Msg::PickFont => return Task::perform(pick_font(), Msg::FontPicked),
            Msg::FontPicked(None) => {}
            Msg::FontPicked(Some(path)) => match polaris_core::font::install(&path) {
                Ok(f) => {
                    let load = polaris_core::font::load(&f).map(|b| iced::font::load(b).map(|r| Msg::FontLoaded(r.map_err(|e| format!("{e:?}")))));
                    crate::uifont::set(Some(&f.family));
                    self.store.state.settings.custom_font = Some(f);
                    self.store.state.settings.font_family = None;
                    self.notice = None;
                    self.persist();
                    return load.unwrap_or_else(Task::none);
                }
                Err(e) => self.notice = Some(format!("{e:#}")),
            },
            Msg::SetFont(family) => {
                // A system family replaces an uploaded font.
                polaris_core::font::remove();
                let st = &mut self.store.state.settings;
                st.custom_font = None;
                st.font_family = (family != DEFAULT_FONT_LABEL).then_some(family);
                crate::uifont::set(st.font_family.as_deref());
                self.persist();
            }
            Msg::SetCodeFont(family) => {
                let st = &mut self.store.state.settings;
                st.code_font_family = (family != DEFAULT_FONT_LABEL).then_some(family);
                crate::uifont::set_code(st.code_font_family.as_deref());
                self.persist();
            }
            Msg::ResetFont => {
                polaris_core::font::remove();
                let st = &mut self.store.state.settings;
                st.custom_font = None;
                st.font_family = None;
                crate::uifont::set(None);
                self.persist();
            }
            Msg::FontLoaded(Err(e)) => self.notice = Some(format!("Could not load the font ({e}).")),
            Msg::FontLoaded(Ok(())) => {}
            Msg::FamiliesLoaded(f) => self.font_families = f,
            Msg::Tick => {
                self.ticks += 1;
                self.refresh_matugen();
                if std::mem::take(&mut self.save_soon) {
                    self.persist();
                }
                if self.ticks % 12 == 0 {
                    self.hour = local_hour();
                }
                self.sync_presence();
                let signing_in = if self.setup.tick() { self.setup_update(crate::providers_view::SetupMsg::Check) } else { Task::none() };
                // Scheduled tasks are checked every 15 s.
                let tasks = if self.ticks % 3 == 0 { self.run_due_tasks() } else { Task::none() };
                // The composer glow and usage button need fresh limits without opening the popup.
                if self.ticks % 60 == 0 {
                    return Task::batch([tasks, signing_in, self.fetch_usage(), self.fetch_quota(false), self.load_history()]);
                }
                return Task::batch([tasks, signing_in]);
            }
            Msg::RefreshGit => return self.git_all(),
            Msg::PillAt(kind, r) => {
                self.pill_at.insert(kind, r);
            }
            Msg::RefreshUsage => return Task::batch([self.fetch_usage(), self.fetch_quota(true), self.load_history()]),
            Msg::UsageLoaded(r) => {
                self.usage_loading = false;
                match r {
                    Ok(u) => {
                        self.usage = Some(u);
                        self.usage_error = None;
                    }
                    Err(e) => self.usage_error = Some(e),
                }
            }
            Msg::Shot(s) => return crate::shot::save(s),
            Msg::Agent(thread_id, ev) => {
                self.companion.event(&thread_id, &ev);
                let done = ev == AgentEvent::Done;
                self.apply_event(&thread_id, ev);
                // Save while the answer streams (at most twice a second), so a restart keeps it.
                if !done && self.last_save.elapsed().as_millis() >= 500 {
                    self.last_save = Instant::now();
                    self.persist();
                }
                if done {
                    let before = self.snapshots.remove(&thread_id);
                    let dir = self.thread_dir(&thread_id);
                    let git = self.refresh_git();
                    if let (Some(before), Some(dir)) = (before, dir) {
                        let id = thread_id.clone();
                        let changes = Task::perform(
                            async move {
                                tokio::task::spawn_blocking(move || {
                                    let after = polaris_core::git::snapshot(&dir);
                                    polaris_core::git::delta(&before, &after)
                                })
                                .await
                                .unwrap_or_default()
                            },
                            move |files| Msg::TurnChanges(id.clone(), files),
                        );
                        return Task::batch([git, changes]);
                    }
                    return git;
                }
            }
        }
        Task::none()
    }

    /// Changes where a thread sits in the sidebar, and saves.
    fn file_thread(&mut self, id: &str, change: impl FnOnce(&mut Thread)) {
        self.thread_menu = None;
        self.hover_thread = None;
        if let Some(t) = self.store.thread_mut(id) {
            change(t);
        }
        let r = self.store.save();
        self.report(r);
    }

    /// Where a thread belongs right now.
    pub fn place(&self, t: &Thread, now: u64) -> polaris_core::settle::Place {
        let running = self.store.state.crew(&t.id).iter().any(|a| self.running.contains_key(&a.id));
        polaris_core::settle::place(t, now, self.settings().auto_settle_days, running)
    }

    fn report(&mut self, r: anyhow::Result<()>) {
        if let Err(e) = r {
            self.notice = Some(format!("{e:#}"));
        }
    }

    pub fn checkout_path<'a>(&'a self, project: &'a Project) -> &'a PathBuf {
        self.active_thread.as_deref().and_then(|id| self.thread(id))
            .filter(|t| t.project_id == project.id && project.remote.is_none())
            .and_then(|t| t.worktree.as_ref()).map_or(&project.path, |w| &w.path)
    }

    fn thread_dir(&self, id: &str) -> Option<PathBuf> {
        let th = self.thread(id)?;
        let project = self.project(&th.project_id)?;
        if project.remote.is_some() { return None }
        Some(th.worktree.as_ref().map_or_else(|| project.path.clone(), |w| w.path.clone()))
    }

    fn send(&mut self) -> Task<Msg> {
        let prompt = self.editor.text().trim().to_owned();
        let Some(thread_id) = self.active_thread.clone() else { return Task::none() };
        if (prompt.is_empty() && self.attachments.is_empty()) || self.running.contains_key(&thread_id) {
            return Task::none();
        }
        let Some(project) = self.thread(&thread_id).and_then(|t| self.project(&t.project_id)) else { return Task::none() };
        if project.remote.is_some() && !self.attachments.is_empty() {
            self.notice = Some("Attachments cannot be sent to a project on another machine yet. Remove them to send.".into());
            return Task::none();
        }
        // The box clears only once the prompt is in the thread: a send that fails keeps the text.
        let before = self.thread(&thread_id).map_or(0, |t| t.messages.len());
        let task = self.start_turn(thread_id.clone(), prompt, self.attachments.clone());
        if self.thread(&thread_id).is_some_and(|t| t.messages.len() > before) {
            self.editor = text_editor::Content::new();
            self.attachments.clear();
        }
        task
    }

    /// Sends a prompt in a thread, whether or not it is the one on screen.
    pub fn start_turn(&mut self, thread_id: String, prompt: String, attachments: Vec<polaris_core::attachment::Attachment>) -> Task<Msg> {
        if self.running.contains_key(&thread_id) {
            return Task::none();
        }
        let Some(thread) = self.thread(&thread_id).cloned() else { return Task::none() };
        let Some(mut project) = self.project(&thread.project_id).cloned() else { return Task::none() };
        if let Some(w) = &thread.worktree {
            if !w.path.join(".git").is_file() || project.remote.is_some() {
                self.notice = Some("Thread worktree unavailable.".into());
                return Task::none();
            }
            project.path = w.path.clone();
        }
        let remote = match self.remote_of(&project) {
            Ok(r) => r,
            Err(e) => {
                self.notice = Some(e);
                return Task::none();
            }
        };

        self.markdown_for(&thread_id);
        // Other agents in this folder: a briefing goes ahead of the prompt so they keep out of each other's way.
        let briefing = if self.settings().team_briefing { polaris_core::team::briefing(&self.teammates(&thread)) } else { None };
        for other in self.running_in(&project.id) {
            self.shared_turns.insert(other);
            self.shared_turns.insert(thread_id.clone());
        }
        // Compressed context from the chat this one replaced goes ahead of the first prompt, once.
        let seed = self.store.thread_mut(&thread_id).and_then(|t| t.seed.take());
        let mut sent = match &seed {
            Some(s) => format!("{s}\n---\n{prompt}"),
            None => prompt.clone(),
        };
        if let Some(b) = briefing {
            sent = format!("{b}---\n{sent}");
        }
        if let Some(t) = self.store.thread_mut(&thread_id) {
            if t.messages.is_empty() {
                t.title = if prompt.is_empty() { attachments.first().map(|a| a.name.clone()).unwrap_or_default() } else { provider_title(&prompt) };
            }
            t.revive();
            t.messages.push(Message::User { text: prompt.clone(), attachments: attachments.clone() });
            t.updated_at = now_secs();
        }
        self.touch_lead(&thread_id, true);
        self.md.entry(thread_id.clone()).or_default().push(None);
        self.persist();

        let req = TurnRequest {
            provider: thread.provider,
            project_dir: remote.as_ref().map_or_else(|| project.path.clone(), |(_, dir)| dir.into()),
            prompt: sent,
            attachments,
            session_id: thread.session_id.clone(),
            model: thread.model.clone().filter(|id| thread.provider != ProviderKind::Codex || id != catalog::CODEX_FALLBACK.id),
            effort: (thread.effort.is_some() || thread.provider == ProviderKind::Codex)
                .then(|| thread.level().to_owned()),
            service_tier: (thread.provider == ProviderKind::Codex).then(|| {
                thread.fast_tier().filter(|_| thread.fast).map_or("default", |tier| tier.id).to_owned()
            }),
            access: thread.access,
            sandbox: project.isolated && remote.is_none(),
            remote: remote.map(|(r, _)| r),
            acp: thread.model.as_deref().and_then(|m| m.strip_prefix("acp:")).and_then(|id| self.store.state.acp_agents.iter().find(|a| a.id == id)).cloned(),
        };
        self.tool_calls.insert(thread_id.clone(), 0);
        self.live.insert(thread_id.clone(), Live { thinking: true, tool: None, since: now_secs(), model: thread.model.clone() });
        self.started.insert(thread_id.clone(), Instant::now());
        self.snapshots.insert(thread_id.clone(), polaris_core::git::snapshot(&project.path));
        let id = thread_id.clone();
        let stream = iced::stream::channel(64, async move |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let forward = async {
                while let Some(ev) = rx.recv().await {
                    let _ = out.send(Msg::Agent(id.clone(), ev)).await;
                }
            };
            future::join(provider::run_turn(req, tx), forward).await;
        });
        let (task, handle) = Task::run(stream, |m| m).abortable();
        self.companion.start(&thread_id);
        self.running.insert(thread_id, handle);
        task
    }

    /// Keeps a thread with several agents in step with them: an agent's activity moves the
    /// thread up the sidebar, and a prompt to any of them brings it back to the inbox.
    pub fn touch_lead(&mut self, agent_id: &str, revive: bool) {
        let lead = self.store.state.lead_of(agent_id).to_owned();
        if lead == agent_id {
            return;
        }
        if let Some(t) = self.store.thread_mut(&lead) {
            t.updated_at = now_secs();
            if revive {
                t.revive();
            }
        }
    }

    /// Running threads in a project.
    pub fn running_in(&self, project_id: &str) -> Vec<String> {
        self.running.keys().filter(|id| self.thread(id).is_some_and(|t| t.project_id == project_id)).cloned().collect()
    }

    /// The other agents in a thread's project: running now, or active in the last two hours.
    pub fn teammates<'a>(&'a self, me: &Thread) -> Vec<polaris_core::team::Mate<'a>> {
        let now = now_secs();
        let mut mates: Vec<polaris_core::team::Mate<'a>> = self
            .store
            .state
            .threads
            .iter()
            .filter(|t| t.project_id == me.project_id && t.id != me.id && !t.messages.is_empty())
            .filter_map(|t| {
                let running = self.running.contains_key(&t.id);
                let crew = self.store.state.lead_of(&t.id) == self.store.state.lead_of(&me.id);
                let recent = crew || now.saturating_sub(t.updated_at) <= polaris_core::team::RECENT_SECS;
                (running || recent).then(|| {
                    let doing = self.live.get(&t.id).map(|l| if l.thinking { "thinking".to_owned() } else { l.tool.clone().unwrap_or_else(|| "working".into()) });
                    polaris_core::team::Mate { thread: t, running, doing: if running { doing } else { None } }
                })
            })
            .collect();
        mates.sort_by_key(|m| (!m.running, std::cmp::Reverse(m.thread.updated_at)));
        mates
    }

    /// Opens a new chat in the same project with the old context dropped.
    fn fresh_start(&mut self, mode: Fresh) -> Task<Msg> {
        self.fresh_open = false;
        let Some(old) = self.active_thread.as_deref().and_then(|id| self.thread(id)).cloned() else { return Task::none() };
        let id = match self.store.add_thread(&old.project_id, old.provider) {
            Ok(id) => id,
            Err(e) => {
                self.notice = Some(format!("{e:#}"));
                return Task::none();
            }
        };
        if let Some(t) = self.store.thread_mut(&id) {
            t.model = old.model.clone();
            t.effort = old.effort.clone();
            t.fast = old.fast;
            t.access = old.access;
            if mode == Fresh::Summary {
                t.seed = Some(polaris_core::context::compact(&old));
            }
        }
        self.persist();
        self.page = Page::Chat;
        self.active_thread = Some(id);
        self.editor = text_editor::Content::new();
        if mode == Fresh::Init {
            self.editor = text_editor::Content::with_text(polaris_core::context::INIT_PROMPT);
            return self.send();
        }
        Task::none()
    }

    /// Re-reads the CLI transcripts and prices them.
    pub fn load_history(&mut self) -> Task<Msg> {
        if std::mem::replace(&mut self.history_loading, true) {
            return Task::none();
        }
        let projects = self.store.state.projects.iter().map(|p| (p.id.clone(), self.checkout_path(p).clone())).collect();
        Task::perform(polaris_core::history::load(projects), Msg::HistoryLoaded)
    }

    /// What charts and totals count: the CLIs' history, or this app's own log
    /// while that is still being read (or is empty).
    pub fn records(&self) -> &[UsageRecord] {
        match &self.history {
            Some(h) if !h.records.is_empty() => &h.records,
            _ => &self.store.state.usage_log,
        }
    }

    /// Whether the look was ever changed (a "First steps" item).
    pub fn look_changed(&self) -> bool {
        self.settings().theme != "polaris" || self.settings().background.is_some()
    }

    pub fn persist(&mut self) {
        let r = self.store.save();
        self.report(r);
    }

    fn finish_turn(&mut self, thread_id: &str) {
        self.task_turn_ended(thread_id);
        self.running.remove(thread_id);
        self.live.remove(thread_id);
        self.tool_calls.remove(thread_id);
        if let Some(start) = self.started.remove(thread_id) {
            let secs = start.elapsed().as_secs();
            if secs >= 1 {
                if let Some(t) = self.store.thread_mut(thread_id) {
                    t.messages.push(Message::Worked { secs });
                    self.md.entry(thread_id.to_owned()).or_default().push(None);
                }
            }
        }
        self.persist();
    }

    /// Folds one agent event into the thread's messages and markdown cache.
    fn apply_event(&mut self, thread_id: &str, ev: AgentEvent) {
        match &ev {
            AgentEvent::Model(m) => {
                if let Some(l) = self.live.get_mut(thread_id) {
                    l.model = Some(m.clone());
                }
                self.reported_model.insert(thread_id.to_owned(), m.clone());
                return;
            }
            AgentEvent::OpenCodeContext { used, window, cache_hit } => {
                self.panel.context.insert(thread_id.to_owned(), (Some(*used), *window));
                self.panel.cache_hit.insert(thread_id.to_owned(), *cache_hit);
                return;
            }
            AgentEvent::Context { used, window } => {
                let c = self.panel.context.entry(thread_id.to_owned()).or_default();
                c.0 = used.or(c.0);
                c.1 = window.or(c.1);
                return;
            }
            AgentEvent::Cost { model, cost_usd, input_tokens, output_tokens } => {
                if let Some((project_id, provider)) = self.thread(thread_id).map(|t| (t.project_id.clone(), t.provider)) {
                    self.store.state.usage_log.push(UsageRecord {
                        at: now_secs(),
                        project_id,
                        provider,
                        model: model.clone(),
                        cost_usd: *cost_usd,
                        input_tokens: *input_tokens,
                        output_tokens: *output_tokens,
                    });
                    self.persist();
                }
                return;
            }
            _ => {}
        }
        self.touch_lead(thread_id, false);
        self.track_live(thread_id, &ev);
        self.markdown_for(thread_id);
        let Some(t) = self.store.state.threads.iter_mut().find(|t| t.id == thread_id) else { return };
        let cache = self.md.entry(thread_id.to_owned()).or_default();
        while cache.len() < t.messages.len() {
            cache.push(None);
        }
        t.updated_at = now_secs();
        match ev {
            AgentEvent::Session(id) => t.session_id = Some(id),
            AgentEvent::Text(s) => match t.messages.last_mut() {
                Some(Message::Assistant { text }) => {
                    text.push_str(&s);
                    if let Some(Some(c)) = cache.last_mut() {
                        c.push_str(&s);
                    }
                }
                _ => {
                    t.messages.push(Message::Assistant { text: s.clone() });
                    cache.push(Some(markdown::Content::parse(&s)));
                }
            },
            AgentEvent::Thinking(s) => match t.messages.last_mut() {
                Some(Message::Thinking { text }) => text.push_str(&s),
                _ => {
                    t.messages.push(Message::Thinking { text: s });
                    cache.push(None);
                }
            },
            AgentEvent::ToolUse { id, name, summary } => {
                t.messages.push(Message::Tool { id, name, summary, output: None, is_error: false });
                cache.push(None);
            }
            AgentEvent::ToolResult { id, output, is_error } => {
                for m in t.messages.iter_mut().rev() {
                    if let Message::Tool { id: tid, output: o, is_error: e, .. } = m {
                        if *tid == id {
                            *o = Some(output);
                            *e = is_error;
                            break;
                        }
                    }
                }
            }
            AgentEvent::Error(text) => {
                t.messages.push(Message::Error { text });
                cache.push(None);
            }
            AgentEvent::Done => self.finish_turn(thread_id),
            AgentEvent::Model(_) | AgentEvent::Cost { .. } | AgentEvent::Context { .. } | AgentEvent::OpenCodeContext { .. } => {}
        }
    }

    /// Notes what a running turn is doing now (read by the Discord card).
    fn track_live(&mut self, thread_id: &str, ev: &AgentEvent) {
        let Some(l) = self.live.get_mut(thread_id) else { return };
        match ev {
            AgentEvent::ToolUse { name, .. } => {
                *self.tool_calls.entry(thread_id.to_owned()).or_default() += 1;
                *l = Live { thinking: false, tool: Some(name.clone()), since: now_secs(), model: l.model.clone() };
            }
            AgentEvent::Text(_) if l.tool.as_deref() != Some("Writing") => {
                *l = Live { thinking: false, tool: Some("Writing".into()), since: now_secs(), model: l.model.clone() };
            }
            AgentEvent::Thinking(_) | AgentEvent::ToolResult { .. } if !l.thinking => {
                *l = Live { thinking: true, tool: None, since: now_secs(), model: l.model.clone() };
            }
            _ => {}
        }
    }

    /// The card Discord shows for the current state; sent on every tick (it dedups).
    pub fn sync_presence(&self) {
        use polaris_core::discord::{Snapshot, Status};
        let st = self.settings();
        if !st.discord {
            self.presence.set(None);
            return;
        }
        self.presence.set_client_id(&st.discord_client_id);
        let live = self.live.iter().max_by_key(|(_, l)| l.since);
        let focus = live.map(|(id, _)| id.clone()).or_else(|| (self.page == Page::Chat).then(|| self.active_thread.clone()).flatten());
        let thread = focus.as_deref().and_then(|id| self.thread(id));
        let project = thread.and_then(|t| self.project(&t.project_id));
        // The model follows the open thread even when the card may not name it (another page).
        let model_thread = thread.or_else(|| self.active_thread.as_deref().and_then(|id| self.thread(id)));
        let model = card_model(
            model_thread.map(|t| t.provider).unwrap_or(self.provider),
            live.and_then(|(_, l)| l.model.as_deref()),
            model_thread.and_then(|t| t.model.as_deref()),
            model_thread.and_then(|t| self.reported_model.get(&t.id)).map(String::as_str),
        );
        let snap = Snapshot {
            status: Some(match live {
                Some((_, l)) if l.thinking => Status::Thinking,
                Some(_) => Status::Working,
                None => Status::Idle,
            }),
            model,
            started: self.started_at,
            github: if st.discord_show_project { project.and_then(|p| polaris_core::discord::github_url(&p.path)) } else { None },
            show_project: st.discord_show_project,
            place: polaris_core::discord::place(st.discord_show_project, st.discord_show_names, project.map(|p| p.name.as_str()), thread.map(|t| t.title.as_str())),
        };
        self.presence.set(Some(polaris_core::discord::render(&snap)));
    }
}

/// The model the Discord card names: what the running turn's agent reported, else the
/// thread's pick, else what its agent last reported, else the provider's default. Never the
/// usage log: a Claude turn logs its side models (Haiku) too, so its newest entry is often not
/// the model in use.
fn card_model(provider: ProviderKind, live: Option<&str>, picked: Option<&str>, reported: Option<&str>) -> String {
    catalog::model_name(provider, live.or(picked).or(reported))
}

/// Reads the agent CLIs' transcripts off the UI thread.
fn scan_sessions() -> Task<Msg> {
    Task::perform(async { tokio::task::spawn_blocking(polaris_core::import::scan_sessions).await.unwrap_or_default() }, Msg::SessionsScanned)
}

/// Listens for Polaris being started again while this window is open.
fn started_again() -> Task<Msg> {
    let stream = iced::stream::channel(1, async |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if let Some(folder) = polaris_core::instance::asked() {
                let _ = out.send(Msg::Asked(folder)).await;
            }
        }
    });
    Task::run(stream, |m| m)
}

/// A composer's text as a stored draft: nothing when it is only blank lines.
/// (`text_editor` always ends its text with a line break.)
fn draft_of(text: &str) -> String {
    if text.trim().is_empty() { String::new() } else { text.strip_suffix('\n').unwrap_or(text).to_owned() }
}

/// What "Continue" sends after a usage limit cut a turn short.
pub const CONTINUE_PROMPT: &str = "Continue where you left off.";

/// Whether a Claude limit window counts for `model`: the Opus and Sonnet weeklies only for their own models.
fn limit_applies(label: &str, model: &str) -> bool {
    let label = label.to_ascii_lowercase();
    ["opus", "sonnet"].iter().all(|family| !label.contains(family) || model.contains(family))
}

/// An agent's error that means the plan's usage ran out (Claude, Codex and OpenCode word it differently).
pub fn is_limit_error(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    ["usage limit", "rate limit", "limit reached", "hit your limit", "out of usage", "quota", "limit will reset"].iter().any(|k| t.contains(k))
}

/// First line of the prompt, shortened, as the thread title.
fn provider_title(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or("New thread");
    let mut s: String = line.chars().take(48).collect();
    if line.chars().count() > 48 {
        s.push('…');
    }
    s
}


#[cfg(test)]
mod frost_tests {
    use super::*;

    #[test]
    fn the_card_names_the_model_in_use() {
        let c = ProviderKind::Claude;
        // A running turn: what the agent reported beats the pick.
        assert_eq!(card_model(c, Some("claude-opus-5-5"), Some("claude-sonnet-5-5"), None), "Claude Opus 5.5");
        // Between turns: the pick, else what the agent last reported, else the default.
        assert_eq!(card_model(c, None, Some("claude-fable-5-2"), Some("claude-opus-5-5")), "Claude Fable 5.2");
        assert_eq!(card_model(c, None, None, Some("claude-opus-5-5")), "Claude Opus 5.5");
        assert_eq!(card_model(c, None, None, None), catalog::model_name(c, None));
    }

    #[test]
    fn drafts_drop_blank_text() {
        assert_eq!(draft_of("  \n\n"), "");
        assert_eq!(draft_of("hello\nworld\n"), "hello\nworld");
    }

    #[test]
    fn limits_follow_the_model() {
        assert!(limit_applies("Weekly", "claude-sonnet-5-5"));
        assert!(limit_applies("Weekly · Sonnet", "claude-sonnet-5-5"));
        assert!(!limit_applies("Weekly · Opus", "claude-sonnet-5-5"));
        assert!(limit_applies("Weekly · Opus", "claude-opus-5-5"));
        assert!(is_limit_error("Claude AI usage limit reached|1765000000"));
        assert!(is_limit_error("You've hit your usage limit. Try again later."));
        assert!(!is_limit_error("command not found"));
    }

    #[test]
    fn frost_is_a_quarter_size() {
        assert!(frost_picture(8, 8, vec![0; 8 * 8 * 4]).is_some());
        assert!(frost_picture(8, 8, vec![0; 3]).is_none());
    }
}
