//! Pull requests: a filtered list beside one request's summary and changes.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, markdown, row, space, text_input};
use iced::{Alignment, Color, Length, Padding, Task};
use polaris_core::pulls::{self, Action, Checks, Detail, Listing, Pull, State, Who};
use std::path::PathBuf;

/// The largest diff drawn, in lines.
const DIFF_LINES: usize = 1500;

#[derive(Debug, Clone)]
pub enum PrMsg {
    State(State),
    Who(Who),
    Refresh,
    Loaded(State, Who, Listing),
    Open(String),
    Detail(String, Result<Detail, String>),
    Changes(bool),
    Comment(String),
    /// Asks before doing something others will see.
    Ask(Action),
    Confirm,
    Cancel,
    Done(String, Result<&'static str, String>),
    Checkout,
    /// A new thread with a review request ready in the composer.
    Review,
    Browser,
}

/// The open pull request, parsed for drawing.
pub struct Shown {
    pub detail: Detail,
    body: markdown::Content,
    notes: Vec<markdown::Content>,
}

#[derive(Default)]
pub struct Pulls {
    pub state: State,
    pub who: Who,
    /// The list for the current filters (`None` while first loading).
    pub list: Option<Listing>,
    /// Open requests from everyone, for the dashboard.
    pub open: Option<Listing>,
    pub loading: bool,
    pub pick: Option<String>,
    pub shown: Option<Result<Shown, String>>,
    pub changes: bool,
    pub comment: String,
    pub confirm: Option<Action>,
    pub busy: bool,
    pub note: Option<Result<&'static str, String>>,
}

fn checks_icon(t: Tokens, c: Checks) -> Option<El<'static>> {
    let (name, color) = match c {
        Checks::None => return None,
        Checks::Passing => ("circle-check", t.primary_text),
        Checks::Pending => ("circle-dot", t.warning),
        Checks::Failing => ("circle-x", t.error),
    };
    Some(icon(name, t.s(13.0), color).into())
}

fn state_icon<'a>(t: Tokens, p: &Pull) -> El<'a> {
    let (name, color) = match (p.state.as_str(), p.draft) {
        ("merged", _) => ("git-merge", Color::from_rgb8(0xa7, 0x8b, 0xfa)),
        ("closed", _) => ("git-pull-request-closed", t.error),
        (_, true) => ("git-pull-request-draft", t.muted_foreground),
        _ => ("git-pull-request", t.primary_text),
    };
    icon(name, t.s(15.0), color).into()
}

impl App {
    fn project_dirs(&self) -> Vec<(String, PathBuf)> {
        self.store.state.projects.iter().filter(|p| !p.hidden && p.path.is_dir()).map(|p| (p.id.clone(), p.path.clone())).collect()
    }

    pub fn load_pulls(&mut self, state: State, who: Who) -> Task<Msg> {
        Task::perform(pulls::list(self.project_dirs(), state, who), move |l| Msg::Pr(PrMsg::Loaded(state, who, l)))
    }

    pub fn open_pulls_page(&mut self) -> Task<Msg> {
        self.page = Page::PullRequests;
        self.prs.loading = true;
        self.load_pulls(self.prs.state, self.prs.who)
    }

    fn picked_pull(&self) -> Option<&Pull> {
        let url = self.prs.pick.as_deref()?;
        [&self.prs.list, &self.prs.open].into_iter().flatten().flat_map(|l| &l.pulls).find(|p| p.url == url)
    }

    fn pull_dir(&self) -> Option<PathBuf> {
        self.picked_pull().and_then(|p| self.project(&p.project_id)).map(|p| p.path.clone())
    }

    fn fetch_detail(&self) -> Task<Msg> {
        match (self.pull_dir(), self.prs.pick.clone()) {
            (Some(dir), Some(url)) => {
                let id = url.clone();
                Task::perform(async move { pulls::detail(dir, url).await.map_err(|e| format!("{e:#}")) }, move |r| Msg::Pr(PrMsg::Detail(id.clone(), r)))
            }
            _ => Task::none(),
        }
    }

    pub fn pr_update(&mut self, msg: PrMsg) -> Task<Msg> {
        match msg {
            PrMsg::State(s) => {
                (self.prs.state, self.prs.list, self.prs.loading) = (s, None, true);
                return self.load_pulls(s, self.prs.who);
            }
            PrMsg::Who(w) => {
                (self.prs.who, self.prs.list, self.prs.loading) = (w, None, true);
                return self.load_pulls(self.prs.state, w);
            }
            PrMsg::Refresh => {
                self.prs.loading = true;
                return Task::batch([self.load_pulls(self.prs.state, self.prs.who), self.fetch_detail()]);
            }
            PrMsg::Loaded(state, who, listing) => {
                if state == State::Open && who == Who::Everyone {
                    self.prs.open = Some(listing.clone());
                }
                if state == self.prs.state && who == self.prs.who {
                    (self.prs.list, self.prs.loading) = (Some(listing), false);
                }
                // Screenshot hook: open the first request.
                let shot = std::env::var("POLARIS_SHOT_PAGE").unwrap_or_default();
                if shot.starts_with("pr") && shot != "projects" && self.prs.pick.is_none() {
                    if let Some(url) = self.prs.list.as_ref().and_then(|l| l.pulls.first()).map(|p| p.url.clone()) {
                        self.prs.changes = shot == "prdiff";
                        self.prs.pick = Some(url);
                        return self.fetch_detail();
                    }
                }
            }
            PrMsg::Open(url) => {
                if self.prs.pick.as_deref() != Some(&url) {
                    (self.prs.pick, self.prs.shown, self.prs.comment, self.prs.confirm, self.prs.note, self.prs.changes) = (Some(url), None, String::new(), None, None, false);
                }
                let fetch = self.fetch_detail();
                if self.page != Page::PullRequests {
                    return Task::batch([self.open_pulls_page(), fetch]);
                }
                return fetch;
            }
            PrMsg::Detail(url, result) => {
                if self.prs.pick.as_deref() == Some(&url) {
                    self.prs.shown = Some(result.map(|detail| Shown {
                        body: markdown::Content::parse(if detail.body.trim().is_empty() { "*No description.*" } else { &detail.body }),
                        notes: detail.notes.iter().map(|n| markdown::Content::parse(&n.body)).collect(),
                        detail,
                    }));
                }
            }
            PrMsg::Changes(on) => self.prs.changes = on,
            PrMsg::Comment(c) => self.prs.comment = c,
            PrMsg::Ask(action) => (self.prs.confirm, self.prs.note) = (Some(action), None),
            PrMsg::Cancel => self.prs.confirm = None,
            PrMsg::Confirm => {
                let (Some(dir), Some(url), Some(action)) = (self.pull_dir(), self.prs.pick.clone(), self.prs.confirm.take()) else { return Task::none() };
                self.prs.busy = true;
                let said = match action {
                    Action::Comment(_) => "Comment posted.",
                    Action::Approve => "Approved.",
                    Action::Merge => "Merged.",
                    Action::Close => "Closed.",
                    Action::Reopen => "Reopened.",
                };
                let id = url.clone();
                return Task::perform(async move { pulls::act(dir, url, action).await.map(|()| said).map_err(|e| format!("{e:#}")) }, move |r| Msg::Pr(PrMsg::Done(id.clone(), r)));
            }
            PrMsg::Checkout => {
                let (Some(dir), Some(url)) = (self.pull_dir(), self.prs.pick.clone()) else { return Task::none() };
                self.prs.busy = true;
                let id = url.clone();
                return Task::perform(async move { pulls::checkout(dir, url).await.map(|()| "Checked out in the project folder.").map_err(|e| format!("{e:#}")) }, move |r| Msg::Pr(PrMsg::Done(id.clone(), r)));
            }
            PrMsg::Done(url, result) => {
                self.prs.busy = false;
                if self.prs.pick.as_deref() != Some(&url) {
                    return Task::none();
                }
                if result == Ok("Comment posted.") {
                    self.prs.comment.clear();
                }
                self.prs.note = Some(result);
                return Task::batch([self.load_pulls(self.prs.state, self.prs.who), self.fetch_detail(), self.git_all()]);
            }
            PrMsg::Review => {
                let Some(p) = self.picked_pull().cloned() else { return Task::none() };
                let id = match self.store.add_thread(&p.project_id, self.settings().default_provider) {
                    Ok(id) => id,
                    Err(e) => {
                        self.notice = Some(format!("{e:#}"));
                        return Task::none();
                    }
                };
                self.active_thread = Some(id);
                self.page = Page::Chat;
                self.editor = iced::widget::text_editor::Content::with_text(&format!(
                    "Review pull request #{} of {} ({}). Read it with `gh pr view {} --comments` and `gh pr diff {}`, then tell me what is wrong or risky. Do not post anything.",
                    p.number, p.repository, p.title, p.url, p.url
                ));
            }
            PrMsg::Browser => {
                if let Some(url) = self.prs.pick.as_deref().filter(|u| u.starts_with("https://")) {
                    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
                }
            }
        }
        Task::none()
    }

    pub fn pulls_page(&self, t: Tokens) -> El<'_> {
        let seg = |items: Vec<(String, bool, Msg)>| crate::pages::segmented(t, items);
        let states = seg([(State::Open, "Open"), (State::Merged, "Merged"), (State::Closed, "Closed")].map(|(s, l)| (l.to_owned(), s == self.prs.state, Msg::Pr(PrMsg::State(s)))).to_vec());
        let who = seg([(Who::Everyone, "All"), (Who::Mine, "Mine"), (Who::ReviewRequested, "To review")].map(|(w, l)| (l.to_owned(), w == self.prs.who, Msg::Pr(PrMsg::Who(w)))).to_vec());
        let refresh = button(icon("refresh-cw", t.s(14.0), t.muted_foreground)).on_press(Msg::Pr(PrMsg::Refresh)).padding(7).flat(None, t.accent, t.muted_foreground, 8.0);

        let mut list = Column::new().spacing(2);
        match &self.prs.list {
            None => list = list.push(hint(t, "Reading pull requests…".into())),
            Some(l) => {
                for p in &l.pulls {
                    let on = self.prs.pick.as_deref() == Some(p.url.as_str());
                    let name = p.repository.rsplit('/').next().unwrap_or(&p.repository);
                    let mut meta = row![text(ellipsize(&format!("{name} #{} · {} · {}", p.number, p.author, ago(p.updated_at)), 44)).size(t.s(11.5)).color(t.muted_foreground).wrapping(Wrapping::None).width(Length::Fill)]
                        .spacing(6)
                        .align_y(Alignment::Center);
                    if let Some(i) = checks_icon(t, p.checks) {
                        meta = meta.push(i);
                    }
                    let line = row![state_icon(t, p), column![text(ellipsize(&p.title, 44)).size(t.s(13.5)).wrapping(Wrapping::None), meta].spacing(4)].spacing(10);
                    list = list.push(button(line).on_press(Msg::Pr(PrMsg::Open(p.url.clone()))).width(Length::Fill).padding([8, 10]).clip(true).flat(on.then_some(t.accent), t.accent, t.foreground, 8.0));
                }
                if l.pulls.is_empty() {
                    list = list.push(hint(t, if self.prs.loading { "Reading pull requests…".into() } else { "No pull requests match.".into() }));
                }
                for e in &l.errors {
                    list = list.push(container(text(e.clone()).size(t.s(11.0)).color(t.warning)).padding([4, 10]));
                }
            }
        }
        let left = container(column![row![states, space::horizontal(), refresh].align_y(Alignment::Center), who, container(smooth(t, list, 31, false)).height(Length::Fill)].spacing(8))
            .padding(Padding { top: 6.0, right: 10.0, bottom: 10.0, left: 10.0 })
            .width(t.s(350.0))
            .height(Length::Fill);

        let right: El<'_> = match self.picked_pull() {
            None => container(text("Pick a pull request to read it.").size(t.s(14.0)).color(t.muted_foreground)).center(Length::Fill).into(),
            Some(p) => self.pull_view(t, p),
        };
        let rule = container(space().width(1).height(Length::Fill)).style(move |_| surface(crate::theme::edge(t.background, t.border), Color::TRANSPARENT, 0.0));
        row![left, rule, container(right).width(Length::Fill).height(Length::Fill)].into()
    }

    fn pull_view<'a>(&'a self, t: Tokens, p: &'a Pull) -> El<'a> {
        let button_of = |ic: &'static str, label: &'static str, msg: PrMsg| {
            button(row![icon(ic, t.s(13.0), t.foreground), text(label).size(t.s(12.5))].spacing(6).align_y(Alignment::Center))
                .on_press_maybe((!self.prs.busy).then_some(Msg::Pr(msg)))
                .padding([6, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let mut meta = format!("{} #{} · {} wants {} into {}", p.repository, p.number, p.author, p.head, p.base);
        if !p.review.is_empty() {
            meta.push_str(&format!(" · {}", p.review));
        }
        let head = column![
            text(p.title.clone()).size(t.s(19.0)),
            text(meta).size(t.s(12.0)).color(t.muted_foreground),
            row![text(format!("+{}", p.additions)).size(t.s(12.0)).color(t.primary_text), text(format!("−{}", p.deletions)).size(t.s(12.0)).color(t.error)].spacing(8),
            row![
                button_of("bot", "Review in a thread", PrMsg::Review),
                button_of("git-branch", "Check out", PrMsg::Checkout),
                button_of("external-link", "Open on GitHub", PrMsg::Browser),
            ]
            .spacing(8),
        ]
        .spacing(8);
        let tabs = crate::pages::segmented(t, vec![("Summary".into(), !self.prs.changes, Msg::Pr(PrMsg::Changes(false))), ("Changes".into(), self.prs.changes, Msg::Pr(PrMsg::Changes(true)))]);
        let body: El<'a> = match &self.prs.shown {
            None => hint(t, "Reading…".into()),
            Some(Err(e)) => hint(t, e.clone()),
            Some(Ok(shown)) if self.prs.changes => diff_view(t, &shown.detail),
            Some(Ok(shown)) => self.summary_view(t, p, shown),
        };
        let mut page = column![head, tabs].spacing(16);
        if let Some(note) = &self.prs.note {
            let (words, color) = match note {
                Ok(s) => ((*s).to_owned(), t.primary_text),
                Err(e) => (e.clone(), t.error),
            };
            page = page.push(text(words).size(t.s(12.5)).color(color));
        }
        if self.prs.busy {
            page = page.push(text("Working…").size(t.s(12.5)).color(t.muted_foreground));
        }
        if let Some(action) = &self.prs.confirm {
            let what = match action {
                Action::Comment(_) => "Post this comment",
                Action::Approve => "Approve",
                Action::Merge => "Merge (merge commit)",
                Action::Close => "Close",
                Action::Reopen => "Reopen",
            };
            let ask = row![
                text(format!("{what} on {} #{}? Everyone with access will see it.", p.repository, p.number)).size(t.s(12.5)).width(Length::Fill),
                button_of("check", "Confirm", PrMsg::Confirm),
                button_of("x", "Cancel", PrMsg::Cancel),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            page = page.push(container(ask).padding(12).style(move |_| surface(t.accent, t.warning, 10.0)));
        }
        let page = page.push(body);
        smooth(t, container(container(page).max_width(880)).padding(Padding { top: 14.0, right: 24.0, bottom: 40.0, left: 24.0 }), key_of(&(&p.url, self.prs.changes)), false)
    }

    fn summary_view<'a>(&'a self, t: Tokens, p: &'a Pull, shown: &'a Shown) -> El<'a> {
        let d = &shown.detail;
        let viewer = CopyViewer { t, copied: self.copied.as_deref() };
        let sheet = |content: &'a markdown::Content| markdown::view_with(content.items(), markdown::Settings::with_text_size(t.s(13.5), md_style(t)), &viewer);
        let boxed = |body: El<'a>| container(body).padding(16).width(Length::Fill).style(move |_| surface(Color::TRANSPARENT, t.border, 12.0));
        let mut col = column![boxed(sheet(&shown.body))].spacing(12);
        if !d.checks.is_empty() {
            let mut list = column![text(format!("Checks ({})", d.checks.len())).size(t.s(12.0)).color(t.muted_foreground)].spacing(6);
            for (name, state) in &d.checks {
                let mark = checks_icon(t, *state).unwrap_or_else(|| space().into());
                list = list.push(row![mark, text(name.clone()).size(t.s(12.5))].spacing(8).align_y(Alignment::Center));
            }
            col = col.push(boxed(list.into()));
        }
        for (note, content) in d.notes.iter().zip(&shown.notes) {
            let head = text(format!("{} {} · {} ago", note.author, note.kind, ago(note.at))).size(t.s(12.0)).color(t.muted_foreground);
            let mut inner = column![head].spacing(8);
            if !note.body.trim().is_empty() {
                inner = inner.push(sheet(content));
            }
            col = col.push(boxed(inner.into()));
        }
        if p.state == "open" {
            let comment = text_input("Write a comment", &self.prs.comment)
                .font(crate::uifont::current())
                .on_input(|c| Msg::Pr(PrMsg::Comment(c)))
                .size(t.s(13.0))
                .padding([8, 10])
                .style(move |_, s| input_style(t, s));
            let act = |label: &'static str, msg: Option<Action>| {
                button(text(label).size(t.s(12.5))).on_press_maybe(msg.filter(|_| !self.prs.busy).map(|a| Msg::Pr(PrMsg::Ask(a)))).padding([7, 12]).flat(Some(t.accent), t.border, t.foreground, 8.0)
            };
            let body = self.prs.comment.trim().to_owned();
            col = col.push(comment).push(
                row![
                    act("Comment", (!body.is_empty()).then(|| Action::Comment(body.clone()))),
                    space::horizontal(),
                    act("Close", Some(Action::Close)),
                    act("Approve", Some(Action::Approve)),
                    act("Merge", (!p.draft && d.mergeable != "CONFLICTING").then_some(Action::Merge)),
                ]
                .spacing(8),
            );
            if d.mergeable == "CONFLICTING" {
                col = col.push(text("This branch has conflicts with its base.").size(t.s(12.0)).color(t.warning));
            }
        } else if p.state == "closed" {
            col = col.push(button(text("Reopen").size(t.s(12.5))).on_press(Msg::Pr(PrMsg::Ask(Action::Reopen))).padding([7, 12]).flat(Some(t.accent), t.border, t.foreground, 8.0));
        }
        col.into()
    }
}

fn hint<'a>(t: Tokens, s: String) -> El<'a> {
    container(text(s).size(t.s(13.0)).color(t.muted_foreground)).padding(12).into()
}

fn diff_view<'a>(t: Tokens, d: &'a Detail) -> El<'a> {
    let mut files = column![text(format!("{} files", d.files.len())).size(t.s(12.0)).color(t.muted_foreground)].spacing(5);
    for (path, added, removed) in d.files.iter().take(200) {
        files = files.push(row![
            text(path.clone()).size(t.s(12.0)).width(Length::Fill),
            text(format!("+{added}")).size(t.s(12.0)).color(t.primary_text),
            text(format!("−{removed}")).size(t.s(12.0)).color(t.error),
        ]
        .spacing(10));
    }
    let mut lines = Column::new();
    let total = d.diff.lines().count();
    for line in d.diff.lines().take(DIFF_LINES) {
        let (color, wash) = if line.starts_with("diff --git") {
            (t.foreground, Some(t.accent))
        } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("index ") || line.starts_with("@@") {
            (t.muted_foreground, None)
        } else if line.starts_with('+') {
            (t.primary_text, Some(Color { a: 0.12, ..t.primary_text }))
        } else if line.starts_with('-') {
            (t.error, Some(Color { a: 0.12, ..t.error }))
        } else {
            (t.foreground, None)
        };
        let words = text(if line.is_empty() { " ".to_owned() } else { line.replace('\t', "    ") }).size(t.s(11.5)).font(iced::Font::MONOSPACE).color(color);
        let mut cell = container(words).width(Length::Fill).padding([0, 8]);
        if let Some(bg) = wash {
            cell = cell.style(move |_| surface(bg, Color::TRANSPARENT, 0.0));
        }
        lines = lines.push(cell);
    }
    if total > DIFF_LINES {
        lines = lines.push(container(text(format!("{} more lines: open the pull request on GitHub to read them.", total - DIFF_LINES)).size(t.s(12.0)).color(t.muted_foreground)).padding(8));
    }
    let boxed = |body: El<'a>| container(body).width(Length::Fill).style(move |_| surface(Color::TRANSPARENT, t.border, 12.0));
    column![boxed(container(files).padding(14).into()), boxed(container(lines).padding([10, 1]).into())].spacing(12).into()
}
