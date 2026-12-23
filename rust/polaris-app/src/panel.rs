//! The project panel on the right of a chat. On top, the project at a glance: where it is,
//! its branch and state, quick actions and three tiles (agents, changes, context). Below,
//! folding sections: the agents (of this thread and of the project), the files (a tree and
//! a search), git (switch branch, each uncommitted file, recent commits), the thread's
//! context and, live, every command the agent runs.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space};
use iced::{Alignment, Background, Border, Color, Length, Padding, Task};
use polaris_core::files::Entry;
use polaris_core::git::Commit;
use polaris_core::model::{FileChange, Message, Project, Thread};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The panel's width.
pub const WIDTH: f32 = 300.0;
/// Commits read under the branch, and shown before "Show all".
const COMMITS: usize = 25;
const COMMITS_SHOWN: usize = 8;
/// Changed files listed under Git.
const CHANGED_SHOWN: usize = 40;
/// Entries shown per folder, and rows in the whole tree.
const PER_DIR: usize = 300;
const TREE_ROWS: usize = 800;
/// File search: results kept, and entries walked at most.
const FOUND: usize = 200;
const SEARCH_BUDGET: usize = 60_000;
/// Steps listed under Activity, newest first.
const STEPS: usize = 60;
/// Keeps Activity's "show output" toggles apart from other keys in `App::expanded`.
pub const STEP_KEY: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Agents,
    Files,
    Git,
    Context,
    Activity,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::Agents, Section::Files, Section::Git, Section::Context, Section::Activity];

    /// The name kept in the saved layout.
    pub fn key(self) -> &'static str {
        match self {
            Section::Agents => "agents",
            Section::Files => "files",
            Section::Git => "git",
            Section::Context => "context",
            Section::Activity => "activity",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Section::Agents => "Agents",
            Section::Files => "Files",
            Section::Git => "Git",
            Section::Context => "Context",
            Section::Activity => "Activity",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Section::Agents => "bot",
            Section::Files => "folder",
            Section::Git => "git-branch",
            Section::Context => "gauge",
            Section::Activity => "activity",
        }
    }
}

/// What git says about a project, read in the background.
#[derive(Debug, Clone, Default)]
pub struct GitFacts {
    pub branches: Vec<String>,
    pub commits: Vec<Commit>,
    /// Each uncommitted file.
    pub changes: Vec<FileChange>,
    /// Commits ahead of and behind the upstream, from the last fetch.
    pub ahead_behind: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub enum PanelMsg {
    Toggle(Section),
    /// Open a section (an overview tile was clicked).
    Show(Section),
    /// Fold every section, or open them all when all are folded.
    FoldAll,
    /// Open or close a folder in the tree.
    Dir(PathBuf),
    /// Close every open folder of the tree.
    CollapseDirs,
    Listed(PathBuf, Vec<Entry>),
    OpenFile(PathBuf),
    Opened(Result<(), String>),
    /// File search: (project id, text).
    Filter(String, String),
    /// Search results for this text.
    Found(String, Vec<String>),
    /// Open the tree down to this folder and leave the search.
    Reveal(PathBuf),
    /// Branches, commits and changes of a project.
    Loaded(String, GitFacts),
    PickBranch,
    Switch(String, String),
    Switched(String, Result<(), String>),
    ShowCommit(String, String),
    ShowChanges(String),
    /// The diff of one changed file: (project id, path).
    ShowFile(String, String),
    MoreCommits,
    /// Activity lists only failed steps.
    FailedOnly,
    Refresh(String),
    /// Another agent in this thread (a tab beside the others): (thread id, agent).
    AddAgent(String, polaris_core::model::ProviderKind),
    /// Add a configured ACP agent as a tab in this thread.
    AddAcpAgent(String, String),
}

#[derive(Default)]
pub struct Panel {
    pub closed: HashSet<Section>,
    pub open_dirs: HashSet<PathBuf>,
    pub listings: HashMap<PathBuf, Vec<Entry>>,
    pub git: HashMap<String, GitFacts>,
    /// The branch list is open.
    pub picking: bool,
    pub switching: bool,
    /// A short result line (text, is an error).
    pub note: Option<(String, bool)>,
    /// Per thread: tokens in the context now, and the window's size.
    pub context: HashMap<String, (Option<u64>, Option<u64>)>,
    pub cache_hit: HashMap<String, Option<f64>>,
    /// The file search's text, and what it found (`None` while searching).
    pub filter: String,
    pub found: Option<Vec<String>>,
    pub all_commits: bool,
    pub failed_only: bool,
}

fn list_task(dir: PathBuf) -> Task<Msg> {
    let d = dir.clone();
    Task::perform(
        async move { tokio::task::spawn_blocking(move || polaris_core::files::list_dir(&d)).await.unwrap_or_default() },
        move |entries| Msg::Panel(PanelMsg::Listed(dir.clone(), entries)),
    )
}

/// "41.2k" for token counts.
pub fn tokens_short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1_000.0).replace(".0k", "k"),
        _ => format!("{:.2}M", n as f64 / 1_000_000.0).replace(".00M", "M"),
    }
}

/// A path with the home folder written as `~`.
fn tilde(path: &str) -> String {
    let home = polaris_core::platform::home().to_string_lossy().into_owned();
    match path.strip_prefix(&home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with(std::path::MAIN_SEPARATOR)) => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// A file's name and the folder it is in, for two-tone rows.
fn split_path(p: &str) -> (&str, &str) {
    match p.rfind(['/', '\\']) {
        Some(i) => (&p[i + 1..], &p[..i]),
        None => (p, ""),
    }
}

/// Every folder from `root` down to `dir` (both included), for opening the tree to it.
fn chain(root: &std::path::Path, dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = dir.ancestors().take_while(|a| a.starts_with(root) && *a != root).map(|a| a.to_path_buf()).collect();
    out.reverse();
    out
}

impl App {
    /// Branches, commits, changes and the top folder of a project, read in the background.
    pub fn panel_load(&self, p: &Project) -> Task<Msg> {
        if p.remote.is_some() {
            return Task::none();
        }
        let (id, dir) = (p.id.clone(), self.checkout_path(p).clone());
        let d = dir.clone();
        let git = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || GitFacts {
                    branches: polaris_core::git::branches(&d),
                    commits: polaris_core::git::commits(&d, COMMITS),
                    changes: polaris_core::git::changes(&d),
                    ahead_behind: polaris_core::git::ahead_behind(&d),
                })
                .await
                .unwrap_or_default()
            },
            move |facts| Msg::Panel(PanelMsg::Loaded(id.clone(), facts)),
        );
        // Open folders are read again too, so the tree follows the agent's edits.
        let mut tasks = vec![git, list_task(dir.clone())];
        tasks.extend(self.panel.open_dirs.iter().filter(|d| d.starts_with(&dir)).cloned().map(list_task));
        Task::batch(tasks)
    }

    /// Opens a folder or file with the system's default program, and says so when that fails.
    pub fn open_in_system(&self, path: PathBuf) -> Task<Msg> {
        Task::perform(polaris_core::platform::open_path_checked(path), |r| Msg::Panel(PanelMsg::Opened(r)))
    }

    fn project_busy(&self, project_id: &str) -> bool {
        self.running.keys().any(|tid| self.thread(tid).is_some_and(|t| t.project_id == project_id))
    }

    fn diff_task(&self, id: &str, files: Option<Vec<FileChange>>) -> Task<Msg> {
        let Some(dir) = self.project(id).map(|p| self.checkout_path(p).clone()) else { return Task::none() };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let files = files.unwrap_or_else(|| polaris_core::git::changes(&dir));
                    polaris_core::git::diff_text(&dir, &files)
                })
                .await
                .unwrap_or_default()
            },
            Msg::DiffLoaded,
        )
    }

    pub fn panel_update(&mut self, msg: PanelMsg) -> Task<Msg> {
        match msg {
            PanelMsg::Toggle(s) => {
                if !self.panel.closed.remove(&s) {
                    self.panel.closed.insert(s);
                }
            }
            PanelMsg::Show(s) => {
                self.panel.closed.remove(&s);
            }
            PanelMsg::FoldAll => {
                if self.panel.closed.len() == Section::ALL.len() {
                    self.panel.closed.clear();
                } else {
                    self.panel.closed = Section::ALL.into_iter().collect();
                }
            }
            PanelMsg::Dir(dir) => {
                if !self.panel.open_dirs.remove(&dir) {
                    self.panel.open_dirs.insert(dir.clone());
                    return list_task(dir);
                }
            }
            PanelMsg::CollapseDirs => self.panel.open_dirs.clear(),
            PanelMsg::Listed(dir, entries) => {
                self.panel.listings.insert(dir, entries);
            }
            PanelMsg::OpenFile(path) => {
                // A launcher or program would run, not open: show it in its folder instead.
                let target = if polaris_core::files::launches_something(&path) { path.parent().map(|p| p.to_path_buf()).unwrap_or(path) } else { path };
                return self.open_in_system(target);
            }
            PanelMsg::Opened(r) => self.panel.note = r.err().map(|e| (format!("Could not open it: {e}"), true)),
            PanelMsg::Filter(id, q) => {
                self.panel.filter = q.clone();
                if q.trim().is_empty() {
                    self.panel.found = Some(vec![]);
                    return Task::none();
                }
                let Some(dir) = self.project(&id).filter(|p| p.remote.is_none()).map(|p| self.checkout_path(p).clone()) else { return Task::none() };
                self.panel.found = None;
                let query = q.clone();
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || polaris_core::files::search(&dir, &query, FOUND, SEARCH_BUDGET)).await.unwrap_or_default() },
                    move |found| Msg::Panel(PanelMsg::Found(q.clone(), found)),
                );
            }
            // A search typed past keeps only the newest answer.
            PanelMsg::Found(q, found) => {
                if q == self.panel.filter {
                    self.panel.found = Some(found);
                }
            }
            PanelMsg::Reveal(dir) => {
                let Some(root) = self.active_thread.as_deref().and_then(|id| self.thread(id)).and_then(|t| self.project(&t.project_id)).map(|p| self.checkout_path(p).clone()) else {
                    return Task::none();
                };
                self.panel.filter.clear();
                self.panel.found = Some(vec![]);
                let dirs = chain(&root, &dir);
                self.panel.open_dirs.extend(dirs.iter().cloned());
                return Task::batch(dirs.into_iter().map(list_task));
            }
            PanelMsg::Loaded(id, facts) => {
                self.panel.git.insert(id, facts);
            }
            PanelMsg::PickBranch => self.panel.picking = !self.panel.picking,
            PanelMsg::Switch(id, branch) => {
                self.panel.picking = false;
                if self.project_busy(&id) {
                    self.panel.note = Some(("Wait for the agent to finish before switching branches.".into(), true));
                    return Task::none();
                }
                let Some(dir) = self.project(&id).map(|p| self.checkout_path(p).clone()) else { return Task::none() };
                self.panel.switching = true;
                return Task::perform(
                    async move { tokio::task::spawn_blocking(move || polaris_core::git::switch(&dir, &branch).map(|()| branch)).await.unwrap_or_else(|e| Err(e.to_string())) },
                    move |r| Msg::Panel(PanelMsg::Switched(id.clone(), r.map(|_| ()))),
                );
            }
            PanelMsg::Switched(id, r) => {
                self.panel.switching = false;
                self.panel.note = match &r {
                    Ok(()) => None,
                    Err(e) => Some((if e.is_empty() { "Git could not switch branches.".into() } else { e.clone() }, true)),
                };
                return self.panel_refresh(&id);
            }
            PanelMsg::ShowCommit(id, hash) => {
                let Some(dir) = self.project(&id).map(|p| self.checkout_path(p).clone()) else { return Task::none() };
                return Task::perform(async move { tokio::task::spawn_blocking(move || polaris_core::git::show(&dir, &hash)).await.unwrap_or_default() }, Msg::DiffLoaded);
            }
            PanelMsg::ShowChanges(id) => return self.diff_task(&id, None),
            PanelMsg::ShowFile(id, path) => return self.diff_task(&id, Some(vec![FileChange { path, added: 0, removed: 0 }])),
            PanelMsg::MoreCommits => self.panel.all_commits = !self.panel.all_commits,
            PanelMsg::FailedOnly => self.panel.failed_only = !self.panel.failed_only,
            PanelMsg::AddAgent(thread_id, provider) => match self.store.add_agent(&thread_id, provider) {
                Ok(tid) => {
                    self.adding_agent = false;
                    self.crew_tab.insert(self.store.state.lead_of(&tid).to_owned(), tid.clone());
                    self.markdown_for(&tid);
                    self.active_thread = Some(tid);
                    self.page = Page::Chat;
                }
                Err(e) => self.panel.note = Some((format!("{e:#}"), true)),
            },
            PanelMsg::AddAcpAgent(id, agent) => match self.store.add_agent(&id, polaris_core::model::ProviderKind::Acp) {
                Ok(tid) => {
                    if let Some(t) = self.store.thread_mut(&tid) {
                        t.model = Some(format!("acp:{agent}"));
                    }
                    self.adding_agent = false;
                    self.crew_tab.insert(self.store.state.lead_of(&tid).to_owned(), tid.clone());
                    self.persist();
                    self.markdown_for(&tid);
                    self.active_thread = Some(tid);
                    self.page = Page::Chat;
                }
                Err(e) => self.panel.note = Some((format!("{e:#}"), true)),
            },
            PanelMsg::Refresh(id) => {
                self.panel.note = None;
                return self.panel_refresh(&id);
            }
        }
        Task::none()
    }

    fn panel_refresh(&self, id: &str) -> Task<Msg> {
        let Some(p) = self.project(id) else { return Task::none() };
        let (pid, dir) = (p.id.clone(), self.checkout_path(p).clone());
        Task::batch([
            self.panel_load(p),
            Task::perform(async move { tokio::task::spawn_blocking(move || polaris_core::git::info(&dir)).await.ok().flatten() }, move |g| Msg::GitLoaded(pid.clone(), g)),
        ])
    }

    /// Agents working in a project now (any thread).
    fn working_in(&self, project_id: &str) -> usize {
        self.running.keys().filter(|id| self.thread(id).is_some_and(|t| t.project_id == project_id)).count()
    }

    /// The panel itself: a tall card beside the chat.
    pub fn project_panel<'a>(&'a self, t: Tokens, p: &'a Project, thread: &'a Thread) -> El<'a> {
        let quiet = |ic: &'static str, msg: Msg| -> El<'a> { button(icon(ic, t.s(14.0), t.muted_foreground)).on_press(msg).padding(6).flat(None, t.accent, t.muted_foreground, 8.0) };
        let copied = self.panel.note.as_ref().is_some_and(|(n, err)| !err && n.starts_with("Copied"));
        let busy = self.working_in(&p.id) > 0;
        let all_folded = self.panel.closed.len() == Section::ALL.len();
        let head = row![
            project_bot(t, &p.name, t.s(30.0), mood_for(busy, thread.updated_at), false),
            column![
                text(p.name.as_str()).size(t.s(15.0)).wrapping(Wrapping::WordOrGlyph),
                text(if p.remote.is_some() { self.location(p) } else { tilde(&self.checkout_path(p).to_string_lossy()) })
                    .size(t.s(11.0))
                    .font(crate::uifont::code_font())
                    .color(t.muted_foreground)
                    .wrapping(Wrapping::WordOrGlyph),
            ]
            .spacing(2)
            .width(Length::Fill),
            quiet(if all_folded { "chevrons-up-down" } else { "minus" }, Msg::Panel(PanelMsg::FoldAll)),
            quiet("refresh-cw", Msg::Panel(PanelMsg::Refresh(p.id.clone()))),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        // What kind of project this is, in small chips.
        let chip = |ic: &'static str, label: String, ink: Color| -> El<'a> {
            container(row![icon(ic, t.s(11.0), ink), text(label).size(t.s(11.0)).color(ink).wrapping(Wrapping::None)].spacing(4).align_y(Alignment::Center))
                .padding([2, 7])
                .style(move |_| surface(t.muted, t.border, 99.0))
                .into()
        };
        let mut chips: Vec<El<'a>> = vec![];
        if let Some(g) = self.git.get(&p.id) {
            let mut b = g.branch.clone().unwrap_or_else(|| "detached".into());
            if let Some((ahead, behind)) = self.panel.git.get(&p.id).and_then(|f| f.ahead_behind) {
                if ahead > 0 {
                    b.push_str(&format!(" ↑{ahead}"));
                }
                if behind > 0 {
                    b.push_str(&format!(" ↓{behind}"));
                }
            }
            chips.push(chip("git-branch", ellipsize(&b, 26), t.foreground));
        }
        if p.computer {
            chips.push(chip("monitor", "Computer".into(), t.muted_foreground));
        }
        if p.remote.is_some() {
            chips.push(chip("server", "Remote".into(), t.muted_foreground));
        }
        if p.isolated {
            chips.push(chip("shield", "Isolated".into(), t.success));
        }
        if p.hidden {
            chips.push(chip("eye-off", "Hidden".into(), t.muted_foreground));
        }

        let action = |ic: &'static str, label: &'static str, msg: Msg| -> El<'a> {
            button(row![icon(ic, t.s(13.0), t.muted_foreground), text(label).size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press(msg)
                .padding([5, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let mut actions = row![
            action("folder-open", "Open folder", Msg::OpenFolder(p.id.clone())),
            action("terminal", "Terminal", Msg::OpenTerminal(p.id.clone())),
            action(if copied { "check" } else { "copy" }, if copied { "Copied" } else { "Copy path" }, Msg::CopyPath(p.id.clone())),
        ]
        .spacing(6);
        // Pull requests come from a folder on this computer.
        if p.remote.is_none() && !p.computer {
            actions = actions.push(action("git-pull-request", "Pull request", Msg::NewPull(crate::new_pull::NewPullMsg::Open(Some(p.id.clone())))));
        }
        let actions = actions.wrap().vertical_spacing(6);

        let mut top = column![head].spacing(10);
        if !chips.is_empty() {
            top = top.push(iced::widget::Row::with_children(chips).spacing(5).wrap());
        }
        top = top.push(actions).push(self.overview(t, p, thread));
        if let Some((note, true)) = &self.panel.note {
            top = top.push(
                container(row![icon("info", t.s(12.0), t.error), text(note.as_str()).size(t.s(11.0)).color(t.error).wrapping(Wrapping::WordOrGlyph).width(Length::Fill)].spacing(6))
                    .padding([6, 8])
                    .width(Length::Fill)
                    .style(move |_| surface(t.error_surface, Color::TRANSPARENT, 8.0)),
            );
        }

        let mut sections = Column::new().spacing(4);
        let live = self.working_in(&p.id);
        let badge = if live > 0 { Some((format!("{live} working"), true)) } else { None };
        sections = sections.push(self.section(t, Section::Agents, badge, || self.agents_view(t, thread)));
        sections = sections.push(self.section(t, Section::Files, None, || self.files_view(t, p)));
        let changed = self.panel.git.get(&p.id).map_or(0, |f| f.changes.len());
        sections = sections.push(self.section(t, Section::Git, (changed > 0).then(|| (changed.to_string(), false)), || self.git_view(t, p)));
        sections = sections.push(self.section(t, Section::Context, self.context_badge(thread).map(|b| (b, false)), || self.context_view(t, thread)));
        let running = self.running.contains_key(&thread.id);
        let steps = thread.messages.iter().filter(|m| matches!(m, Message::Tool { .. })).count();
        let badge = if running { Some(("live".to_owned(), true)) } else if steps > 0 { Some((steps.to_string(), false)) } else { None };
        sections = sections.push(self.section(t, Section::Activity, badge, || self.activity_view(t, thread)));

        let body = column![
            container(top).padding(Padding { top: 6.0, right: 6.0, bottom: 12.0, left: 6.0 }),
            hairline(t),
            container(smooth(t, container(sections).padding(Padding { top: 6.0, right: 10.0, bottom: 6.0, left: 0.0 }), key_of(&("panel", &p.id)), false)).height(Length::Fill),
        ];
        container(body)
            .width(WIDTH)
            .height(Length::Fill)
            .padding(8)
            .style(move |_| iced::widget::container::Style {
                background: Some(iced::Background::Color(t.card)),
                border: iced::Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 16.0.into() },
                shadow: iced::Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.28), offset: iced::Vector::new(0.0, 8.0), blur_radius: 24.0 },
                ..Default::default()
            })
            .into()
    }

    /// Three tiles under the project's name: agents, uncommitted changes and context. Each
    /// opens its section.
    fn overview<'a>(&'a self, t: Tokens, p: &'a Project, thread: &'a Thread) -> El<'a> {
        let tile = |label: &'static str, value: String, sub: El<'a>, s: Section| -> El<'a> {
            let body = column![
                text(label).size(t.s(10.0)).color(t.muted_foreground).wrapping(Wrapping::None),
                text(value).size(t.s(15.0)).wrapping(Wrapping::None),
                sub,
            ]
            .spacing(2);
            button(body)
                .on_press(Msg::Panel(PanelMsg::Show(s)))
                .padding([7, 9])
                .width(Length::FillPortion(1))
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(if matches!(status, button::Status::Hovered | button::Status::Pressed) { t.accent } else { t.muted })),
                    text_color: t.foreground,
                    border: Border { color: crate::theme::edge(t.muted, t.border), width: 1.0, radius: 10.0.into() },
                    ..button::Style::default()
                })
                .into()
        };
        let small = |s: String, ink: Color| -> El<'a> { text(s).size(t.s(10.0)).color(ink).wrapping(Wrapping::None).into() };

        let crew = self.store.state.crew(&thread.id).len();
        let working = self.working_in(&p.id);
        let agents = tile(
            "Agents",
            if crew > 1 { format!("{crew} here") } else { format!("{}", 1 + self.teammates(thread).len()) },
            if working > 0 { small(format!("{working} working"), t.success) } else { small("idle".into(), t.muted_foreground) },
            Section::Agents,
        );
        let changes = match (p.remote.is_some(), self.git.get(&p.id)) {
            (true, _) => tile("Changes", "—".into(), small("remote".into(), t.muted_foreground), Section::Git),
            (false, None) => tile("Changes", "—".into(), small("no git".into(), t.muted_foreground), Section::Git),
            (false, Some(g)) => tile(
                "Changes",
                format!("{} file{}", g.files, if g.files == 1 { "" } else { "s" }),
                row![small(format!("+{}", g.added), t.success), small(format!("−{}", g.removed), t.error)].spacing(4).into(),
                Section::Git,
            ),
        };
        let (used, window) = self.panel.context.get(&thread.id).copied().unwrap_or_default();
        let context = match (used, window) {
            (Some(u), Some(w)) if w > 0 => {
                let pct = (100.0 * u as f64 / w as f64).min(100.0);
                let ink = if pct > 85.0 { t.error } else if pct > 60.0 { t.warning } else { t.muted_foreground };
                tile("Context", format!("{pct:.1}%"), small(format!("{} tokens", tokens_short(u)), ink), Section::Context)
            }
            (Some(u), _) => tile("Context", tokens_short(u), small("tokens".into(), t.muted_foreground), Section::Context),
            _ => tile("Context", "—".into(), small(if thread.session_id.is_some() { "continues".into() } else { "new".into() }, t.muted_foreground), Section::Context),
        };
        row![agents, changes, context].spacing(6).into()
    }

    /// A folding section: an icon, the title and a badge, and, when open, its body.
    fn section<'a>(&'a self, t: Tokens, s: Section, badge: Option<(String, bool)>, body: impl FnOnce() -> El<'a>) -> El<'a> {
        let open = !self.panel.closed.contains(&s);
        let mut head = row![
            icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground),
            icon(s.icon(), t.s(13.0), if open { t.foreground } else { t.muted_foreground }),
            text(s.title()).size(t.s(12.0)).color(if open { t.foreground } else { t.muted_foreground }).width(Length::Fill),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        if let Some((b, hot)) = badge {
            // A lively badge (working, live) takes the primary colour.
            let (bg, ink) = if hot { (t.primary_subtle, t.primary_text) } else { (t.muted, t.muted_foreground) };
            head = head.push(container(text(b).size(t.s(10.0)).color(ink).wrapping(Wrapping::None)).padding([1, 7]).style(move |_| surface(bg, Color::TRANSPARENT, 99.0)));
        }
        let head = button(head).on_press(Msg::Panel(PanelMsg::Toggle(s))).padding([6, 8]).width(Length::Fill).flat(None, t.accent, t.muted_foreground, 8.0);
        let mut col = column![head].spacing(2);
        if open {
            col = col.push(container(body()).padding(Padding { top: 0.0, right: 0.0, bottom: 8.0, left: 4.0 }));
        }
        col.into()
    }

    /// The agents of this thread (each in its tab colour), the others in the project
    /// (working or recently active), adding one, and the briefing switch.
    fn agents_view<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let mut col = Column::new().spacing(2);
        let line = |th: &'a Thread, title: String, dot: Color, running: bool, doing: Option<String>, me: bool, msg: Msg| -> El<'a> {
            let state = match (running, doing) {
                (true, Some(d)) => format!("working · {d}"),
                (true, None) => "working".to_owned(),
                (false, _) if me => "shown now".to_owned(),
                (false, _) => format!("idle · {}", ago(th.updated_at)),
            };
            let mark: El<'a> = if running {
                icon("loader-circle", t.s(10.0), dot).into()
            } else {
                container(space().width(7).height(7)).style(move |_| surface(dot, Color::TRANSPARENT, 99.0)).into()
            };
            let item = row![
                container(mark).width(t.s(10.0)).center_x(t.s(10.0)),
                crate::popups::model_mark(t, th.provider, th.model.as_deref()),
                column![
                    text(title).size(t.s(12.0)).color(if me { t.foreground } else { t.muted_foreground }).wrapping(Wrapping::WordOrGlyph),
                    text(state).size(t.s(11.0)).color(if running { t.primary_text } else { t.muted_foreground }).wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(7)
            .align_y(Alignment::Center);
            button(item).on_press_maybe((!me).then_some(msg)).padding([5, 8]).width(Length::Fill).flat(me.then_some(t.accent), t.accent, t.foreground, 8.0)
        };
        let doing = |id: &str| self.live.get(id).map(|l| if l.thinking { "thinking".to_owned() } else { l.tool.clone().unwrap_or_else(|| "working".into()) });

        // This thread's agents.
        let crew = self.store.state.crew(&thread.id);
        col = col.push(sub(t, if crew.len() > 1 { "In this thread" } else { "This thread" }));
        for (i, a) in crew.iter().enumerate() {
            let running = self.running.contains_key(&a.id);
            let title = if crew.len() > 1 { crate::crew::agent_label(&crew, i) } else { a.provider.label().to_owned() };
            col = col.push(line(a, title, crate::theme::lane(t, i), running, doing(&a.id).filter(|_| running), a.id == thread.id, Msg::PickAgent(a.id.clone())));
        }
        col = col.push(container(column![text("Add to this thread").size(t.s(11.0)).color(t.muted_foreground), self.add_agent_row(t, thread)].spacing(5)).padding(Padding { top: 6.0, right: 8.0, bottom: 4.0, left: 8.0 }));

        // Other threads in the project.
        let others: Vec<_> = self.teammates(thread).into_iter().filter(|m| !crew.iter().any(|a| a.id == m.thread.id)).collect();
        if !others.is_empty() {
            col = col.push(sub(t, "Elsewhere in this project"));
            for m in others {
                // An added agent opens its own tab in its thread.
                let title = self.thread(self.store.state.lead_of(&m.thread.id)).map_or(m.thread.title.as_str(), |l| l.title.as_str());
                let title = if title.is_empty() { "New thread".to_owned() } else { title.to_owned() };
                let dot = if m.running { t.success } else { Color { a: 0.4, ..t.muted_foreground } };
                let msg = if m.thread.lead.is_some() { Msg::PickAgent(m.thread.id.clone()) } else { Msg::SelectThread(m.thread.id.clone()) };
                col = col.push(line(m.thread, title, dot, m.running, m.doing.clone(), false, msg));
            }
        }

        let st = self.settings();
        col = col.push(
            button(
                row![
                    icon(if st.team_briefing { "square-check" } else { "square" }, t.s(13.0), if st.team_briefing { t.primary_text } else { t.muted_foreground }),
                    text("Tell each agent what the others are doing").size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .on_press(Msg::Toggle(Flag::TeamBriefing))
            .padding([5, 8])
            .width(Length::Fill)
            .flat(None, t.accent, t.foreground, 8.0),
        );
        col.into()
    }

    fn files_view<'a>(&'a self, t: Tokens, p: &'a Project) -> El<'a> {
        if p.remote.is_some() {
            return note(t, "The folder is on another machine.");
        }
        let id = p.id.clone();
        let search = row![
            icon("search", t.s(13.0), t.muted_foreground),
            crate::fields::input("Find a file…", &self.panel.filter, move |q| Msg::Panel(PanelMsg::Filter(id.clone(), q)), |i| i
                .font(crate::uifont::current())
                .size(t.s(12.0))
                .padding(0)
                .style(move |_, _| iced::widget::text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: t.muted_foreground,
                    placeholder: t.muted_foreground,
                    value: t.foreground,
                    selection: t.primary_subtle,
                })),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let mut tools = row![container(search).padding([5, 8]).width(Length::Fill).style(move |_| surface(t.muted, t.border, 8.0))].spacing(4).align_y(Alignment::Center);
        if !self.panel.open_dirs.is_empty() && self.panel.filter.is_empty() {
            tools = tools.push(button(icon("chevrons-up-down", t.s(13.0), t.muted_foreground)).on_press(Msg::Panel(PanelMsg::CollapseDirs)).padding(6).flat(None, t.accent, t.muted_foreground, 8.0));
        }
        let col = Column::new().spacing(4).push(container(tools).padding(Padding { top: 0.0, right: 0.0, bottom: 4.0, left: 4.0 }));

        if !self.panel.filter.trim().is_empty() {
            return col.push(self.found_view(t, p)).into();
        }
        let Some(_) = self.panel.listings.get(self.checkout_path(p)) else { return col.push(note(t, "Reading the folder…")).into() };
        let mut rows: Vec<El<'a>> = vec![];
        self.tree_rows(t, self.checkout_path(p), 0, &mut rows);
        if rows.is_empty() {
            return col.push(note(t, "The folder is empty.")).into();
        }
        col.push(Column::with_children(rows)).into()
    }

    /// Search results: name, then the folder it is in. A file opens; a folder opens in the tree.
    fn found_view<'a>(&'a self, t: Tokens, p: &'a Project) -> El<'a> {
        let Some(found) = &self.panel.found else { return note(t, "Searching…") };
        if found.is_empty() {
            return note(t, "No file or folder by that name.");
        }
        let mut col = Column::new().spacing(0);
        for rel in found {
            let path = self.checkout_path(p).join(rel);
            let is_dir = path.is_dir();
            let (name, dir) = split_path(rel);
            let msg = if is_dir { PanelMsg::Reveal(path.clone()) } else { PanelMsg::OpenFile(path.clone()) };
            let item = row![
                icon(if is_dir { "folder" } else { "file" }, t.s(13.0), t.muted_foreground),
                column![
                    text(name.to_owned()).size(t.s(12.0)).wrapping(Wrapping::WordOrGlyph),
                    text(if dir.is_empty() { "top folder".to_owned() } else { dir.to_owned() }).size(t.s(10.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(7)
            .align_y(Alignment::Center);
            col = col.push(button(item).on_press(Msg::Panel(msg)).padding([4, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 6.0));
        }
        if found.len() >= FOUND {
            col = col.push(note(t, "More match; type more to narrow it down."));
        }
        col.into()
    }

    fn tree_rows<'a>(&'a self, t: Tokens, dir: &PathBuf, depth: usize, col: &mut Vec<El<'a>>) {
        let Some(entries) = self.panel.listings.get(dir) else { return };
        for e in entries.iter().take(PER_DIR) {
            if col.len() >= TREE_ROWS {
                return;
            }
            let open = e.is_dir && self.panel.open_dirs.contains(&e.path);
            let (ic, msg) = if e.is_dir {
                (if open { "folder-open" } else { "folder" }, PanelMsg::Dir(e.path.clone()))
            } else {
                ("file", PanelMsg::OpenFile(e.path.clone()))
            };
            // Guides down the left show how deep a row is.
            let mut indent = row![].spacing(0);
            for _ in 0..depth {
                indent = indent.push(container(container(space().width(1).height(t.s(18.0))).style(move |_| surface(Color { a: 0.5, ..t.border }, Color::TRANSPARENT, 0.0))).padding(Padding { left: 5.0, right: 6.0, ..Padding::ZERO }));
            }
            let line = row![
                indent,
                icon(if !e.is_dir { "chevron-right" } else if open { "chevron-down" } else { "chevron-right" }, t.s(10.0), if e.is_dir { t.muted_foreground } else { Color::TRANSPARENT }),
                icon(ic, t.s(13.0), if e.is_dir { t.primary_text } else { t.muted_foreground }),
                text(e.name.as_str()).size(t.s(12.0)).color(if e.is_dir { t.foreground } else { t.muted_foreground }).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            col.push(button(line).on_press(Msg::Panel(msg)).padding([2, 6]).width(Length::Fill).flat(None, t.accent, t.foreground, 6.0));
            if open {
                if self.panel.listings.contains_key(&e.path) {
                    self.tree_rows(t, &e.path, depth + 1, col);
                } else {
                    col.push(container(text("…").size(t.s(11.0)).color(t.muted_foreground)).padding(Padding { left: 30.0 + depth as f32 * 12.0, ..Padding::ZERO }).into());
                }
            }
        }
        if entries.len() > PER_DIR {
            col.push(container(text(format!("{} more not shown", entries.len() - PER_DIR)).size(t.s(11.0)).color(t.muted_foreground)).padding(Padding { left: 30.0 + depth as f32 * 12.0, ..Padding::ZERO }).into());
        }
    }

    fn git_view<'a>(&'a self, t: Tokens, p: &'a Project) -> El<'a> {
        if p.remote.is_some() {
            return note(t, "Git is not read on other machines.");
        }
        let Some(g) = self.git.get(&p.id) else { return note(t, "Not a git repository.") };
        let facts = self.panel.git.get(&p.id);
        let branch = g.branch.clone().unwrap_or_else(|| "detached".into());
        let mut col = Column::new().spacing(2);
        let label = if self.panel.switching { "Switching…".to_owned() } else { branch.clone() };
        let mut branch_row = row![icon("git-branch", t.s(14.0), t.muted_foreground), text(label).size(t.s(13.0)).width(Length::Fill).wrapping(Wrapping::WordOrGlyph)].spacing(8).align_y(Alignment::Center);
        if let Some((ahead, behind)) = facts.and_then(|f| f.ahead_behind) {
            let sync = match (ahead, behind) {
                (0, 0) => "in sync".to_owned(),
                (a, 0) => format!("↑{a}"),
                (0, b) => format!("↓{b}"),
                (a, b) => format!("↑{a} ↓{b}"),
            };
            branch_row = branch_row.push(text(sync).size(t.s(11.0)).color(t.muted_foreground));
        }
        branch_row = branch_row.push(icon(if self.panel.picking { "chevron-up" } else { "chevron-down" }, t.s(12.0), t.muted_foreground));
        col = col.push(
            button(branch_row)
                .on_press_maybe((!self.panel.switching).then_some(Msg::Panel(PanelMsg::PickBranch)))
                .padding([6, 8])
                .width(Length::Fill)
                .flat(Some(t.muted), t.accent, t.foreground, 8.0),
        );
        if self.panel.picking {
            let mut list = Column::new().spacing(0);
            let branches = facts.map(|f| f.branches.as_slice()).unwrap_or_default();
            if branches.is_empty() {
                list = list.push(note(t, "No local branches."));
            }
            for b in branches {
                let current = *b == branch;
                list = list.push(
                    button(
                        row![
                            icon("check", t.s(12.0), if current { t.primary_text } else { Color::TRANSPARENT }),
                            text(b.as_str()).size(t.s(12.0)).font(crate::uifont::code_font()).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .on_press_maybe((!current).then(|| Msg::Panel(PanelMsg::Switch(p.id.clone(), b.clone()))))
                    .padding([4, 8])
                    .width(Length::Fill)
                    .flat(None, t.accent, t.foreground, 6.0),
                );
            }
            col = col.push(container(list).padding(4).style(move |_| surface(t.muted, t.border, 10.0)));
        }

        // Uncommitted changes: the total (a click shows the whole diff), then each file.
        let changes = row![
            icon("file-plus-minus", t.s(14.0), t.muted_foreground),
            text(if g.files == 0 { "No uncommitted changes".to_owned() } else { format!("{} changed file{}", g.files, if g.files == 1 { "" } else { "s" }) })
                .size(t.s(12.0))
                .color(t.muted_foreground)
                .width(Length::Fill),
            text(format!("+{}", g.added)).size(t.s(11.0)).font(crate::uifont::code_font()).color(t.success),
            text(format!("-{}", g.removed)).size(t.s(11.0)).font(crate::uifont::code_font()).color(t.error),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        col = col.push(button(changes).on_press_maybe((g.files > 0).then(|| Msg::Panel(PanelMsg::ShowChanges(p.id.clone())))).padding([6, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        let files = facts.map(|f| f.changes.as_slice()).unwrap_or_default();
        for f in files.iter().take(CHANGED_SHOWN) {
            let (name, dir) = split_path(&f.path);
            let mut names = column![text(name.to_owned()).size(t.s(12.0)).wrapping(Wrapping::WordOrGlyph)].width(Length::Fill);
            if !dir.is_empty() {
                names = names.push(text(dir.to_owned()).size(t.s(10.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph));
            }
            let item = row![
                space().width(14),
                names,
                text(format!("+{}", f.added)).size(t.s(10.0)).font(crate::uifont::code_font()).color(t.success),
                text(format!("-{}", f.removed)).size(t.s(10.0)).font(crate::uifont::code_font()).color(t.error),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            col = col.push(button(item).on_press(Msg::Panel(PanelMsg::ShowFile(p.id.clone(), f.path.clone()))).padding([3, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 6.0));
        }
        if files.len() > CHANGED_SHOWN {
            col = col.push(note(t, &format!("{} more in the full diff.", files.len() - CHANGED_SHOWN)));
        }

        col = col.push(sub(t, "Recent commits"));
        let commits = facts.map(|f| f.commits.as_slice()).unwrap_or_default();
        if commits.is_empty() {
            col = col.push(note(t, "No commits yet."));
        }
        let shown = if self.panel.all_commits { commits.len() } else { COMMITS_SHOWN };
        for c in commits.iter().take(shown) {
            let item = row![
                // A dot per commit, as in a history graph.
                container(container(space().width(7).height(7)).style(move |_| surface(Color::TRANSPARENT, t.primary_text, 99.0))).padding(Padding { top: 5.0, ..Padding::ZERO }),
                column![
                    text(c.subject.as_str()).size(t.s(12.0)).wrapping(Wrapping::WordOrGlyph),
                    row![
                        text(c.hash.as_str()).size(t.s(11.0)).font(crate::uifont::code_font()).color(t.primary_text),
                        text(format!("{} · {}", c.author, c.when)).size(t.s(11.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
                    ]
                    .spacing(6),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .spacing(8);
            col = col.push(button(item).on_press(Msg::Panel(PanelMsg::ShowCommit(p.id.clone(), c.hash.clone()))).padding([5, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        }
        if commits.len() > COMMITS_SHOWN {
            let label = if self.panel.all_commits { "Show fewer".to_owned() } else { format!("Show all {}", commits.len()) };
            col = col.push(button(text(label).size(t.s(11.0)).color(t.primary_text)).on_press(Msg::Panel(PanelMsg::MoreCommits)).padding([4, 8]).flat(None, t.accent, t.primary_text, 6.0));
        }
        col.into()
    }

    fn context_badge(&self, thread: &Thread) -> Option<String> {
        let (used, window) = self.panel.context.get(&thread.id).copied().unwrap_or_default();
        match (used, window) {
            (Some(u), Some(w)) if w > 0 => Some(format!("{:.1}%", (100.0 * u as f64 / w as f64).min(100.0))),
            (Some(u), None) => Some(tokens_short(u)),
            _ => None,
        }
    }

    fn context_view<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let mut col = Column::new().spacing(8).padding([2, 8]);
        let (used, window) = self.panel.context.get(&thread.id).copied().unwrap_or_default();
        match used {
            Some(u) => {
                let (big, line) = match window {
                    Some(w) if w > 0 => (format!("{:.1}%", (100.0 * u as f64 / w as f64).min(100.0)), format!("{u} / {w} tokens")),
                    _ => (tokens_short(u), "tokens in context".to_owned()),
                };
                col = col.push(row![text(big).size(t.s(20.0)), text(line).size(t.s(11.0)).color(t.muted_foreground)].spacing(8).align_y(Alignment::Center));
                if let Some(w) = window.filter(|w| *w > 0) {
                    let share = (u as f64 / w as f64).clamp(0.0, 1.0);
                    let ink = if share > 0.85 { t.error } else if share > 0.6 { t.warning } else { t.primary };
                    let filled = ((share * 1000.0) as u16).max(1);
                    let bar = row![
                        container(space().height(6)).width(Length::FillPortion(filled)).style(move |_| surface(ink, Color::TRANSPARENT, 3.0)),
                        container(space().height(6)).width(Length::FillPortion((1000 - filled).max(1))).style(move |_| surface(t.muted, Color::TRANSPARENT, 3.0)),
                    ]
                    .spacing(2);
                    col = col.push(bar);
                }
            }
            None => {
                let why = if matches!(thread.provider, polaris_core::model::ProviderKind::Claude | polaris_core::model::ProviderKind::OpenCode | polaris_core::model::ProviderKind::Pi) {
                    "Shown after the agent's next reply in this session."
                } else {
                    "This agent does not report how full its context is."
                };
                col = col.push(text(why).size(t.s(11.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph));
            }
        }
        if let Some(Some(rate)) = self.panel.cache_hit.get(&thread.id) {
            col = col.push(row![
                text("Prompt cache hit rate").size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill),
                text(format!("{rate:.1}%")).size(t.s(12.0)),
            ].align_y(Alignment::Center));
        }
        let users = thread.messages.iter().filter(|m| matches!(m, Message::User { .. })).count();
        let tools = thread.messages.iter().filter(|m| matches!(m, Message::Tool { .. })).count();
        let attachments: usize = thread.messages.iter().map(|m| if let Message::User { attachments, .. } = m { attachments.len() } else { 0 }).sum();
        let mut changed: Vec<&str> = thread.messages.iter().flat_map(|m| if let Message::Changes { files } = m { files.iter().map(|f| f.path.as_str()).collect() } else { vec![] }).collect();
        changed.sort_unstable();
        changed.dedup();
        let fact = |k: &'static str, v: String| -> El<'a> {
            row![text(k).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill), text(v).size(t.s(12.0)).wrapping(Wrapping::WordOrGlyph)].spacing(8).into()
        };
        // Counts as small tiles, two per row.
        let tile = |k: &'static str, v: String| -> El<'a> {
            container(column![text(v).size(t.s(14.0)), text(k).size(t.s(10.0)).color(t.muted_foreground).wrapping(Wrapping::None)].spacing(1))
                .padding([5, 8])
                .width(Length::FillPortion(1))
                .style(move |_| surface(t.muted, t.border, 8.0))
                .into()
        };
        col = col.push(fact("Model", polaris_core::catalog::model_name(thread.provider, thread.model.as_deref())));
        col = col.push(fact("Reasoning", thread.reasoning_label()));
        col = col.push(fact("Session", if thread.session_id.is_some() { "continues".into() } else { "new".into() }));
        if thread.seed.is_some() {
            col = col.push(fact("Summary carried", "yes".into()));
        }
        col = col.push(row![tile("Your messages", users.to_string()), tile("Tool calls", tools.to_string())].spacing(6));
        let mut last = row![tile("Files changed", changed.len().to_string())].spacing(6);
        last = last.push(if attachments > 0 { tile("Attachments", attachments.to_string()) } else { space().width(Length::FillPortion(1)).into() });
        col = col.push(last);
        let running = self.running.contains_key(&thread.id);
        col = col.push(
            button(row![icon("refresh-cw", t.s(12.0), t.muted_foreground), text("New chat with fresh context").size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press_maybe((!running).then_some(Msg::FreshOpen))
                .padding([5, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0),
        );
        col.into()
    }

    /// Every command and tool call of the thread, newest first, updating as the agent works.
    fn activity_view<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let steps: Vec<(usize, &Message)> = thread.messages.iter().enumerate().filter(|(_, m)| matches!(m, Message::Tool { .. })).collect();
        if steps.is_empty() {
            return note(t, "Commands the agent runs show up here as they happen.");
        }
        let running = self.running.contains_key(&thread.id);
        let is_failed = |m: &Message| matches!(m, Message::Tool { is_error: true, output: Some(_), .. });
        let failed = steps.iter().filter(|(_, m)| is_failed(m)).count();
        let done = steps.iter().filter(|(_, m)| matches!(m, Message::Tool { is_error: false, output: Some(_), .. })).count();
        let mut col = Column::new().spacing(2);
        // A summary line, with a switch to only the failures when there are any.
        let mut summary = row![text(format!("{done} done")).size(t.s(11.0)).color(t.muted_foreground)].spacing(8).align_y(Alignment::Center);
        if failed > 0 {
            summary = summary.push(text(format!("{failed} failed")).size(t.s(11.0)).color(t.error));
        }
        let pending = steps.len() - done - failed;
        if pending > 0 && running {
            summary = summary.push(text(format!("{pending} running")).size(t.s(11.0)).color(t.primary_text));
        }
        summary = summary.push(space::horizontal());
        if failed > 0 {
            let on = self.panel.failed_only;
            summary = summary.push(
                button(row![icon("filter", t.s(11.0), if on { t.error } else { t.muted_foreground }), text("Failed only").size(t.s(11.0))].spacing(4).align_y(Alignment::Center))
                    .on_press(Msg::Panel(PanelMsg::FailedOnly))
                    .padding([2, 7])
                    .flat(on.then_some(t.error_surface), t.accent, t.foreground, 6.0),
            );
        }
        col = col.push(container(summary).padding([2, 8]));
        let failed_only = self.panel.failed_only && failed > 0;
        for (i, m) in steps.iter().rev().filter(|(_, m)| !failed_only || is_failed(m)).take(STEPS) {
            let Message::Tool { name, summary, output, is_error, .. } = m else { continue };
            let (ic, ink) = match (output, is_error) {
                (None, _) if running => ("loader-circle", t.primary_text),
                (None, _) => ("circle-dashed", t.muted_foreground),
                (Some(_), true) => ("circle-x", t.error),
                (Some(_), false) => ("circle-check", t.success),
            };
            let key = (thread.id.clone(), STEP_KEY + i);
            let open = self.expanded.contains(&key);
            let mut item = column![
                row![icon(crate::view::tool_icon(name), t.s(12.0), t.muted_foreground), text(name.as_str()).size(t.s(12.0)).width(Length::Fill), icon(ic, t.s(12.0), ink)].spacing(6).align_y(Alignment::Center),
                text(summary.as_str()).size(t.s(11.0)).font(crate::uifont::code_font()).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
            ]
            .spacing(3);
            if open {
                let out = output.as_deref().unwrap_or("Still running.");
                let shown: String = out.chars().take(1500).collect();
                let more = if out.chars().count() > 1500 { "\n…" } else { "" };
                item = item.push(
                    container(text(format!("{}{more}", shown.trim_end())).size(t.s(11.0)).font(crate::uifont::code_font()).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph))
                        .padding(6)
                        .width(Length::Fill)
                        .style(move |_| surface(t.muted, t.border, 6.0)),
                );
            }
            col = col.push(button(item).on_press(Msg::ToggleWork(thread.id.clone(), STEP_KEY + i)).padding([5, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        }
        if steps.len() > STEPS && !failed_only {
            col = col.push(note(t, &format!("{} earlier steps are in the chat.", steps.len() - STEPS)));
        }
        col.into()
    }
}

fn note<'a>(t: Tokens, s: &str) -> El<'a> {
    container(text(s.to_owned()).size(t.s(11.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph)).padding([4, 8]).into()
}

/// A small heading inside a section.
fn sub<'a>(t: Tokens, s: &'static str) -> El<'a> {
    container(text(s).size(t.s(10.0)).color(t.muted_foreground)).padding(Padding { top: 8.0, right: 8.0, bottom: 3.0, left: 8.0 }).into()
}

fn hairline<'a>(t: Tokens) -> El<'a> {
    container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_counts_read_short() {
        assert_eq!(tokens_short(950), "950");
        assert_eq!(tokens_short(41_234), "41.2k");
        assert_eq!(tokens_short(200_000), "200k");
        assert_eq!(tokens_short(1_000_000), "1M");
    }

    #[test]
    fn paths_split_and_chain() {
        assert_eq!(split_path("src/app/main.rs"), ("main.rs", "src/app"));
        assert_eq!(split_path("README.md"), ("README.md", ""));
        let root = std::path::Path::new("/p");
        assert_eq!(chain(root, std::path::Path::new("/p/a/b")), [PathBuf::from("/p/a"), PathBuf::from("/p/a/b")]);
        assert!(chain(root, root).is_empty());
    }

    #[test]
    fn home_reads_as_tilde() {
        let home = polaris_core::platform::home();
        assert_eq!(tilde(&home.join("code").to_string_lossy()), format!("~{}code", std::path::MAIN_SEPARATOR));
        assert_eq!(tilde("/elsewhere"), "/elsewhere");
    }
}
