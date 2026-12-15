//! The project panel on the right of a chat: the folder (a file tree, open it,
//! copy its path), git (switch branch, recent commits, uncommitted changes),
//! the thread's context and, live, every command the agent runs.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space};
use iced::{Alignment, Color, Font, Length, Padding, Task};
use polaris_core::files::Entry;
use polaris_core::git::Commit;
use polaris_core::model::{Message, Project, Thread};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The panel's width.
pub const WIDTH: f32 = 300.0;
/// Commits listed under the branch.
const COMMITS: usize = 25;
/// Entries shown per folder, and rows in the whole tree.
const PER_DIR: usize = 300;
const TREE_ROWS: usize = 800;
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
}

#[derive(Debug, Clone)]
pub enum PanelMsg {
    Toggle(Section),
    /// Open or close a folder in the tree.
    Dir(PathBuf),
    Listed(PathBuf, Vec<Entry>),
    OpenFile(PathBuf),
    Opened(Result<(), String>),
    /// Branches and commits of a project.
    Loaded(String, Vec<String>, Vec<Commit>),
    PickBranch,
    Switch(String, String),
    Switched(String, Result<(), String>),
    ShowCommit(String, String),
    ShowChanges(String),
    Refresh(String),
    /// A new thread in the project with this agent, beside the others.
    AddAgent(String, polaris_core::model::ProviderKind),
}

#[derive(Default)]
pub struct Panel {
    pub closed: HashSet<Section>,
    pub open_dirs: HashSet<PathBuf>,
    pub listings: HashMap<PathBuf, Vec<Entry>>,
    pub branches: HashMap<String, Vec<String>>,
    pub commits: HashMap<String, Vec<Commit>>,
    /// The branch list is open.
    pub picking: bool,
    pub switching: bool,
    /// A short result line (text, is an error).
    pub note: Option<(String, bool)>,
    /// Per thread: tokens in the context now, and the window's size.
    pub context: HashMap<String, (Option<u64>, Option<u64>)>,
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

impl App {
    /// Branches, commits and the top folder of a project, read in the background.
    pub fn panel_load(&self, p: &Project) -> Task<Msg> {
        if p.remote.is_some() {
            return Task::none();
        }
        let (id, dir) = (p.id.clone(), p.path.clone());
        let d = dir.clone();
        let git = Task::perform(
            async move { tokio::task::spawn_blocking(move || (polaris_core::git::branches(&d), polaris_core::git::commits(&d, COMMITS))).await.unwrap_or_default() },
            move |(b, c)| Msg::Panel(PanelMsg::Loaded(id.clone(), b, c)),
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

    pub fn panel_update(&mut self, msg: PanelMsg) -> Task<Msg> {
        match msg {
            PanelMsg::Toggle(s) => {
                if !self.panel.closed.remove(&s) {
                    self.panel.closed.insert(s);
                }
            }
            PanelMsg::Dir(dir) => {
                if !self.panel.open_dirs.remove(&dir) {
                    self.panel.open_dirs.insert(dir.clone());
                    return list_task(dir);
                }
            }
            PanelMsg::Listed(dir, entries) => {
                self.panel.listings.insert(dir, entries);
            }
            PanelMsg::OpenFile(path) => {
                // A launcher or program would run, not open: show it in its folder instead.
                let target = if polaris_core::files::launches_something(&path) { path.parent().map(|p| p.to_path_buf()).unwrap_or(path) } else { path };
                return self.open_in_system(target);
            }
            PanelMsg::Opened(r) => self.panel.note = r.err().map(|e| (format!("Could not open it: {e}"), true)),
            PanelMsg::Loaded(id, branches, commits) => {
                self.panel.branches.insert(id.clone(), branches);
                self.panel.commits.insert(id, commits);
            }
            PanelMsg::PickBranch => self.panel.picking = !self.panel.picking,
            PanelMsg::Switch(id, branch) => {
                self.panel.picking = false;
                if self.project_busy(&id) {
                    self.panel.note = Some(("Wait for the agent to finish before switching branches.".into(), true));
                    return Task::none();
                }
                let Some(dir) = self.project(&id).map(|p| p.path.clone()) else { return Task::none() };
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
                let Some(dir) = self.project(&id).map(|p| p.path.clone()) else { return Task::none() };
                return Task::perform(async move { tokio::task::spawn_blocking(move || polaris_core::git::show(&dir, &hash)).await.unwrap_or_default() }, Msg::DiffLoaded);
            }
            PanelMsg::ShowChanges(id) => {
                let Some(dir) = self.project(&id).map(|p| p.path.clone()) else { return Task::none() };
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let empty = std::collections::HashMap::new();
                            let files = polaris_core::git::delta(&empty, &polaris_core::git::snapshot(&dir));
                            polaris_core::git::diff_text(&dir, &files)
                        })
                        .await
                        .unwrap_or_default()
                    },
                    Msg::DiffLoaded,
                );
            }
            PanelMsg::AddAgent(id, provider) => match self.store.add_thread(&id, provider) {
                Ok(tid) => {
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
        let (pid, dir) = (p.id.clone(), p.path.clone());
        Task::batch([
            self.panel_load(p),
            Task::perform(async move { tokio::task::spawn_blocking(move || polaris_core::git::info(&dir)).await.ok().flatten() }, move |g| Msg::GitLoaded(pid.clone(), g)),
        ])
    }

    /// The panel itself: a tall card beside the chat.
    pub fn project_panel<'a>(&'a self, t: Tokens, p: &'a Project, thread: &'a Thread) -> El<'a> {
        let quiet = |ic: &'static str, msg: Msg| -> El<'a> { button(icon(ic, t.s(14.0), t.muted_foreground)).on_press(msg).padding(6).flat(None, t.accent, t.muted_foreground, 8.0) };
        let copied = self.panel.note.as_ref().is_some_and(|(n, err)| !err && n.starts_with("Copied"));
        let head = row![
            icon("folder", t.s(15.0), t.muted_foreground),
            text(p.name.as_str()).size(t.s(14.0)).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
            quiet("refresh-cw", Msg::Panel(PanelMsg::Refresh(p.id.clone()))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let action = |ic: &'static str, label: &'static str, msg: Msg| -> El<'a> {
            button(row![icon(ic, t.s(13.0), t.muted_foreground), text(label).size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press(msg)
                .padding([5, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let actions = row![
            action("folder-open", "Open folder", Msg::OpenFolder(p.id.clone())),
            action(if copied { "check" } else { "copy" }, if copied { "Copied" } else { "Copy path" }, Msg::CopyPath(p.id.clone())),
        ]
        .spacing(6);
        let mut top = column![
            head,
            text(self.location(p)).size(t.s(11.0)).font(Font::MONOSPACE).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
            actions
        ]
        .spacing(8);
        if let Some((note, true)) = &self.panel.note {
            top = top.push(text(note.as_str()).size(t.s(11.0)).color(t.error).wrapping(Wrapping::WordOrGlyph));
        }

        let mut sections = Column::new().spacing(4);
        let mates = self.teammates(thread);
        let live = mates.iter().filter(|m| m.running).count() + usize::from(self.running.contains_key(&thread.id));
        let badge = if live > 0 { Some(format!("{live} working")) } else { None };
        sections = sections.push(self.section(t, Section::Agents, "Agents", badge, || self.agents_view(t, p, thread)));
        sections = sections.push(self.section(t, Section::Files, "Files", None, || self.files_view(t, p)));
        sections = sections.push(self.section(t, Section::Git, "Git", None, || self.git_view(t, p)));
        sections = sections.push(self.section(t, Section::Context, "Context", self.context_badge(thread), || self.context_view(t, thread)));
        let running = self.running.contains_key(&thread.id);
        let steps = thread.messages.iter().filter(|m| matches!(m, Message::Tool { .. })).count();
        let badge = if running { Some("live".to_owned()) } else if steps > 0 { Some(steps.to_string()) } else { None };
        sections = sections.push(self.section(t, Section::Activity, "Activity", badge, || self.activity_view(t, thread)));

        let body = column![
            container(top).padding(Padding { top: 6.0, right: 6.0, bottom: 10.0, left: 6.0 }),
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

    /// A folding section: a header row and, when open, its body.
    fn section<'a>(&'a self, t: Tokens, s: Section, title: &'static str, badge: Option<String>, body: impl FnOnce() -> El<'a>) -> El<'a> {
        let open = !self.panel.closed.contains(&s);
        let head = button(
            row![
                icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground),
                text(title).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill),
                text(badge.unwrap_or_default()).size(t.s(11.0)).color(Color { a: 0.75, ..t.muted_foreground }),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press(Msg::Panel(PanelMsg::Toggle(s)))
        .padding([6, 8])
        .width(Length::Fill)
        .flat(None, t.accent, t.muted_foreground, 8.0);
        let mut col = column![head].spacing(2);
        if open {
            col = col.push(container(body()).padding(Padding { top: 0.0, right: 0.0, bottom: 8.0, left: 4.0 }));
        }
        col.into()
    }

    /// The agents in this project: this one, the others working or recently active, and a way to add one.
    fn agents_view<'a>(&'a self, t: Tokens, p: &'a Project, thread: &'a Thread) -> El<'a> {
        let mut col = Column::new().spacing(2);
        let me_running = self.running.contains_key(&thread.id);
        let line = |th: &'a Thread, running: bool, doing: Option<String>, me: bool| -> El<'a> {
            let state = match (running, doing) {
                (true, Some(d)) => format!("working · {d}"),
                (true, None) => "working".to_owned(),
                (false, _) if me => "this chat".to_owned(),
                (false, _) => "idle".to_owned(),
            };
            let dot = if running { t.success } else { Color { a: 0.4, ..t.muted_foreground } };
            let item = row![
                container(space().width(7).height(7)).style(move |_| surface(dot, Color::TRANSPARENT, 99.0)),
                crate::popups::provider_mark(t, th.provider),
                column![
                    text(if th.title.is_empty() { "New thread" } else { th.title.as_str() }).size(t.s(12.0)).color(if me { t.foreground } else { t.muted_foreground }).wrapping(Wrapping::WordOrGlyph),
                    text(state).size(t.s(11.0)).color(t.muted_foreground),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(7)
            .align_y(Alignment::Center);
            button(item)
                .on_press_maybe((!me).then(|| Msg::SelectThread(th.id.clone())))
                .padding([5, 8])
                .width(Length::Fill)
                .flat(me.then_some(t.accent), t.accent, t.foreground, 8.0)
        };
        col = col.push(line(thread, me_running, self.live.get(&thread.id).and_then(|l| l.tool.clone()), true));
        for m in self.teammates(thread) {
            col = col.push(line(m.thread, m.running, m.doing.clone(), false));
        }
        let add = |k: polaris_core::model::ProviderKind| -> El<'a> {
            button(row![crate::popups::provider_mark(t, k), text("Add").size(t.s(11.0))].spacing(5).align_y(Alignment::Center))
                .on_press(Msg::Panel(PanelMsg::AddAgent(p.id.clone(), k)))
                .padding([4, 8])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let installed: Vec<polaris_core::model::ProviderKind> =
            polaris_core::model::ProviderKind::ALL.into_iter().filter(|k| self.providers.iter().any(|(pk, f)| pk == k && f.is_some())).collect();
        let kinds = if installed.is_empty() { vec![thread.provider] } else { installed };
        col = col.push(container(row(kinds.into_iter().map(add)).spacing(6).wrap()).padding(Padding { top: 6.0, right: 8.0, bottom: 2.0, left: 8.0 }));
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
        let Some(_) = self.panel.listings.get(&p.path) else { return note(t, "Reading the folder…") };
        let mut rows: Vec<El<'a>> = vec![];
        self.tree_rows(t, &p.path, 0, &mut rows);
        if rows.is_empty() {
            return note(t, "The folder is empty.");
        }
        Column::with_children(rows).into()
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
            let line = row![
                space().width(depth as f32 * 12.0),
                icon(if !e.is_dir { "chevron-right" } else if open { "chevron-down" } else { "chevron-right" }, t.s(10.0), if e.is_dir { t.muted_foreground } else { Color::TRANSPARENT }),
                icon(ic, t.s(13.0), t.muted_foreground),
                text(e.name.as_str()).size(t.s(12.0)).color(if e.is_dir { t.foreground } else { t.muted_foreground }).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            col.push(button(line).on_press(Msg::Panel(msg)).padding([3, 6]).width(Length::Fill).flat(None, t.accent, t.foreground, 6.0));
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
        let branch = g.branch.clone().unwrap_or_else(|| "detached".into());
        let mut col = Column::new().spacing(2);
        let label = if self.panel.switching { "Switching…".to_owned() } else { branch.clone() };
        col = col.push(
            button(
                row![
                    icon("git-branch", t.s(14.0), t.muted_foreground),
                    text(label).size(t.s(13.0)).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                    icon(if self.panel.picking { "chevron-up" } else { "chevron-down" }, t.s(12.0), t.muted_foreground),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .on_press_maybe((!self.panel.switching).then_some(Msg::Panel(PanelMsg::PickBranch)))
            .padding([6, 8])
            .width(Length::Fill)
            .flat(None, t.accent, t.foreground, 8.0),
        );
        if self.panel.picking {
            let mut list = Column::new().spacing(0);
            let branches = self.panel.branches.get(&p.id).map(Vec::as_slice).unwrap_or_default();
            if branches.is_empty() {
                list = list.push(note(t, "No local branches."));
            }
            for b in branches {
                let current = *b == branch;
                list = list.push(
                    button(
                        row![
                            icon("check", t.s(12.0), if current { t.primary_text } else { Color::TRANSPARENT }),
                            text(b.as_str()).size(t.s(12.0)).font(Font::MONOSPACE).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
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
        let changes = row![
            icon("file-plus-minus", t.s(14.0), t.muted_foreground),
            text(if g.files == 0 { "No uncommitted changes".to_owned() } else { format!("{} changed file{}", g.files, if g.files == 1 { "" } else { "s" }) })
                .size(t.s(12.0))
                .color(t.muted_foreground)
                .width(Length::Fill),
            text(format!("+{}", g.added)).size(t.s(11.0)).font(Font::MONOSPACE).color(t.success),
            text(format!("-{}", g.removed)).size(t.s(11.0)).font(Font::MONOSPACE).color(t.error),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        col = col.push(button(changes).on_press_maybe((g.files > 0).then(|| Msg::Panel(PanelMsg::ShowChanges(p.id.clone())))).padding([6, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        col = col.push(container(text("Recent commits").size(t.s(11.0)).color(t.muted_foreground)).padding(Padding { top: 8.0, right: 8.0, bottom: 2.0, left: 8.0 }));
        let commits = self.panel.commits.get(&p.id).map(Vec::as_slice).unwrap_or_default();
        if commits.is_empty() {
            col = col.push(note(t, "No commits yet."));
        }
        for c in commits {
            let item = column![
                text(c.subject.as_str()).size(t.s(12.0)).wrapping(Wrapping::WordOrGlyph),
                row![
                    text(c.hash.as_str()).size(t.s(11.0)).font(Font::MONOSPACE).color(t.primary_text),
                    text(format!("{} · {}", c.author, c.when)).size(t.s(11.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
                ]
                .spacing(6),
            ]
            .spacing(2);
            col = col.push(button(item).on_press(Msg::Panel(PanelMsg::ShowCommit(p.id.clone(), c.hash.clone()))).padding([5, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        }
        col.into()
    }

    fn context_badge(&self, thread: &Thread) -> Option<String> {
        let (used, window) = self.panel.context.get(&thread.id).copied().unwrap_or_default();
        match (used, window) {
            (Some(u), Some(w)) if w > 0 => Some(format!("{}%", (u * 100 / w).min(100))),
            (Some(u), None) => Some(tokens_short(u)),
            _ => None,
        }
    }

    fn context_view<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let mut col = Column::new().spacing(6).padding([2, 8]);
        let (used, window) = self.panel.context.get(&thread.id).copied().unwrap_or_default();
        match used {
            Some(u) => {
                let line = match window {
                    Some(w) if w > 0 => format!("{} of {} tokens ({}%)", tokens_short(u), tokens_short(w), (u * 100 / w).min(100)),
                    _ => format!("{} tokens", tokens_short(u)),
                };
                col = col.push(text(line).size(t.s(12.0)));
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
                let why = if thread.provider == polaris_core::model::ProviderKind::Claude {
                    "Shown after the agent's next reply in this session."
                } else {
                    "This agent does not report how full its context is."
                };
                col = col.push(note(t, why));
            }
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
        col = col.push(fact("Model", thread.model.clone().unwrap_or_else(|| "default".into())));
        col = col.push(fact("Session", if thread.session_id.is_some() { "continues".into() } else { "new".into() }));
        col = col.push(fact("Your messages", users.to_string()));
        col = col.push(fact("Tool calls", tools.to_string()));
        if attachments > 0 {
            col = col.push(fact("Attachments", attachments.to_string()));
        }
        col = col.push(fact("Files changed", changed.len().to_string()));
        if thread.seed.is_some() {
            col = col.push(fact("Summary carried", "yes".into()));
        }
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
        let mut col = Column::new().spacing(2);
        for (i, m) in steps.iter().rev().take(STEPS) {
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
                text(summary.as_str()).size(t.s(11.0)).font(Font::MONOSPACE).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph),
            ]
            .spacing(3);
            if open {
                let out = output.as_deref().unwrap_or("Still running.");
                let shown: String = out.chars().take(1500).collect();
                let more = if out.chars().count() > 1500 { "\n…" } else { "" };
                item = item.push(
                    container(text(format!("{}{more}", shown.trim_end())).size(t.s(11.0)).font(Font::MONOSPACE).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph))
                        .padding(6)
                        .width(Length::Fill)
                        .style(move |_| surface(t.muted, t.border, 6.0)),
                );
            }
            col = col.push(button(item).on_press(Msg::ToggleWork(thread.id.clone(), STEP_KEY + i)).padding([5, 8]).width(Length::Fill).flat(None, t.accent, t.foreground, 8.0));
        }
        if steps.len() > STEPS {
            col = col.push(note(t, &format!("{} earlier steps are in the chat.", steps.len() - STEPS)));
        }
        col.into()
    }
}

fn note<'a>(t: Tokens, s: &str) -> El<'a> {
    container(text(s.to_owned()).size(t.s(11.0)).color(t.muted_foreground).wrapping(Wrapping::WordOrGlyph)).padding([4, 8]).into()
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
}
