//! "New pull request": from the sidebar or a project's menu. Reads the
//! folder's branch, its commits the base lacks and its uncommitted changes
//! (`polaris_core::pulls::outline`), takes a title and description, then
//! pushes the branch and opens the pull request through the GitHub CLI.
//! _Write with AI_ hands the changes to an agent of your choice (one
//! read-only turn) and streams its description into the form.

use crate::app::*;
use crate::icons::icon;
use crate::tasks::Choice;
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, button, column, container, mouse_area, row, space, stack, text_editor};
use iced::futures::{SinkExt, future};
use iced::{Alignment, Background, Border, Color, Length, Shadow, Task, Vector};
use polaris_core::provider::{AgentEvent, TurnRequest};
use polaris_core::pulls::{Outline, Plan, RepoCheck};
use std::path::PathBuf;

pub struct NewPull {
    pub project_id: String,
    /// The repositories in the project folder (`pulls::repos_in`); `None` while they are looked for.
    pub dirs: Option<Vec<PathBuf>>,
    /// The one the pull request comes from: the folder itself, or one picked inside it.
    pub dir: Option<PathBuf>,
    /// `None` while the folder is read.
    pub outline: Option<Result<Outline, String>>,
    pub base: String,
    pub branch: String,
    pub title: String,
    pub body: text_editor::Content,
    pub draft: bool,
    pub commit: bool,
    /// List every uncommitted file, however many there are.
    pub all_files: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// The new pull request's address, once made.
    pub done: Option<String>,
    /// The model that writes the description (_Write with AI_).
    pub writer: Option<String>,
    /// The writing turn; dropping it (Stop, closing) stops the agent.
    pub writing: Option<iced::task::Handle>,
    /// What the agent has written so far.
    pub written: String,
    /// The GitHub repository (`owner/name`) the pull request goes to: the one
    /// the folder was cloned from until another is picked.
    pub repo: Option<String>,
    pub repo_state: RepoState,
    /// What is typed while picking another repository.
    pub repo_edit: Option<String>,
    /// Name and email to commit with when git has none; filled from GitHub.
    pub ident_name: String,
    pub ident_email: String,
    pub save_identity: bool,
    ident_asked: bool,
}

/// Whether the target repository passed the checks (`pulls::check_repo`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RepoState {
    #[default]
    Unchecked,
    Checking,
    Ok(RepoCheck),
    Failed(String),
}

impl NewPull {
    fn new(project_id: String) -> Self {
        Self {
            project_id,
            dirs: None,
            dir: None,
            outline: None,
            base: String::new(),
            branch: String::new(),
            title: String::new(),
            body: text_editor::Content::new(),
            draft: false,
            commit: true,
            all_files: false,
            busy: false,
            error: None,
            done: None,
            writer: None,
            writing: None,
            written: String::new(),
            repo: None,
            repo_state: RepoState::Unchecked,
            repo_edit: None,
            ident_name: String::new(),
            ident_email: String::new(),
            save_identity: true,
            ident_asked: false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum NewPullMsg {
    /// Opens the dialog for a project, or the one in view.
    Open(Option<String>),
    Close,
    Project(String),
    /// The repositories found in a project's folder.
    Repos(String, Vec<PathBuf>),
    /// Make the pull request from another of them.
    Repo(Choice),
    /// Read the folder again, against this base.
    Reload,
    /// An outline read from this repository folder.
    Loaded(PathBuf, Result<Outline, String>),
    Base(String),
    Branch(String),
    Title(String),
    Body(text_editor::Action),
    Draft(bool),
    Commit(bool),
    AllFiles,
    Create,
    Created(Result<String, String>),
    OpenLink,
    CopyLink,
    /// Pick another repository: open the field, type, check, or give up.
    RepoEdit,
    RepoInput(String),
    RepoSubmit,
    RepoCancel,
    RepoChecked(String, Result<RepoCheck, String>),
    RepoOpen,
    IdentName(String),
    IdentEmail(String),
    SaveIdentity(bool),
    IdentityFound(Result<(String, String), String>),
    /// The model to write the description with.
    Writer(Choice),
    /// Ask the agent for a description.
    Describe,
    StopDescribe,
    Described(AgentEvent),
}

fn wrap(m: NewPullMsg) -> Msg {
    Msg::NewPull(m)
}

impl App {
    /// Local projects a pull request can come from.
    fn pull_projects(&self) -> Vec<Choice> {
        self.store.state.projects.iter().filter(|p| !p.hidden && !p.computer && p.remote.is_none()).map(|p| Choice(p.id.clone(), p.name.clone())).collect()
    }

    /// Models that can write a description: every model whose agent is installed
    /// (ACP agents left out).
    fn writer_choices(&self) -> Vec<Choice> {
        polaris_core::catalog::models()
            .into_iter()
            .filter(|m| m.provider != polaris_core::model::ProviderKind::Acp && self.provider_available(m.provider))
            .map(|m| Choice(m.id.to_owned(), m.name.to_owned()))
            .collect()
    }

    /// The open thread's model when it can write, else its agent's default, else the first.
    fn default_writer(&self) -> Option<String> {
        let choices = self.writer_choices();
        let thread = self.active_thread.as_deref().and_then(|id| self.thread(id));
        let wanted = thread.and_then(|t| t.model.clone()).into_iter().chain(thread.map(|t| polaris_core::catalog::default_model(t.provider).id.to_owned()));
        wanted.into_iter().find(|w| choices.iter().any(|c| &c.0 == w)).or_else(|| choices.first().map(|c| c.0.clone()))
    }

    fn describe(&mut self) -> Task<Msg> {
        let dir = self.new_pull_dir();
        let isolated = self.new_pull.as_ref().and_then(|np| self.project(&np.project_id)).is_some_and(|p| p.isolated);
        let Some(np) = &mut self.new_pull else { return Task::none() };
        let (Some(Ok(outline)), Some(dir)) = (np.outline.clone(), dir) else { return Task::none() };
        let Some(model) = np.writer.clone().and_then(|id| polaris_core::catalog::find_model(&id)) else {
            np.error = Some("Pick an agent to write the description.".into());
            return Task::none();
        };
        let plan = plan_of(np, &outline);
        let branch = plan.new_branch.clone().unwrap_or_else(|| outline.branch.clone());
        let (base, title, with_uncommitted) = (plan.base, plan.title, plan.commit);
        let provider = model.provider;
        let req = TurnRequest {
            provider,
            project_dir: dir.clone(),
            prompt: String::new(),
            attachments: vec![],
            session_id: None,
            model: Some(model.id.to_owned()).filter(|id| provider != polaris_core::model::ProviderKind::Codex || *id != polaris_core::catalog::CODEX_FALLBACK.id),
            effort: None,
            service_tier: (provider == polaris_core::model::ProviderKind::Codex).then(|| "default".to_owned()),
            // Read-only: it may look around the project, never change it.
            access: polaris_core::catalog::Access::Supervised,
            sandbox: isolated,
            remote: None,
            acp: None,
        };
        np.error = None;
        np.written.clear();
        let stream = iced::stream::channel(64, async move |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
            let o = outline.clone();
            let b = base.clone();
            let diff = tokio::task::spawn_blocking(move || polaris_core::pulls::describe_diff(&dir, &o, &b, with_uncommitted)).await.unwrap_or_default();
            let req = TurnRequest { prompt: polaris_core::pulls::describe_prompt(&outline, &base, &branch, &title, &diff), ..req };
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let forward = async {
                while let Some(ev) = rx.recv().await {
                    let _ = out.send(wrap(NewPullMsg::Described(ev))).await;
                }
            };
            future::join(polaris_core::provider::run_turn(req, tx), forward).await;
        });
        let (task, handle) = Task::run(stream, |m| m).abortable();
        np.writing = Some(handle.abort_on_drop());
        task
    }

    /// Checks the picked repository in the background (`pulls::check_repo`).
    fn check_target(&mut self) -> Task<Msg> {
        let dir = self.new_pull_dir();
        let Some(np) = &mut self.new_pull else { return Task::none() };
        let (Some(repo), Some(Ok(o)), Some(dir)) = (np.repo.clone(), np.outline.as_ref(), dir) else { return Task::none() };
        if !o.gh {
            np.repo_state = RepoState::Unchecked;
            return Task::none();
        }
        np.repo_state = RepoState::Checking;
        let (push, fork_point, forge) = (o.push_repo.clone(), o.fork_point.clone(), o.forge.clone());
        let r = repo.clone();
        Task::perform(polaris_core::pulls::check_repo(dir, forge, r, push, fork_point), move |res| wrap(NewPullMsg::RepoChecked(repo.clone(), res)))
    }

    /// The repository folder the open dialog works in.
    fn new_pull_dir(&self) -> Option<PathBuf> {
        self.new_pull.as_ref().and_then(|np| np.dir.clone())
    }

    /// Looks for the repositories in a project's folder, off the UI thread.
    fn find_repos(&self, project_id: String) -> Task<Msg> {
        let Some(root) = self.project(&project_id).map(|p| self.checkout_path(p).clone()) else { return Task::none() };
        Task::perform(
            async move { tokio::task::spawn_blocking(move || polaris_core::pulls::repos_in(&root)).await.unwrap_or_default() },
            move |dirs| wrap(NewPullMsg::Repos(project_id.clone(), dirs)),
        )
    }

    fn load_outline(&self, base: Option<String>) -> Task<Msg> {
        let Some(dir) = self.new_pull_dir() else { return Task::none() };
        let key = dir.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || polaris_core::pulls::outline(&dir, base.as_deref()).map_err(|e| e.to_string()))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |r| wrap(NewPullMsg::Loaded(key.clone(), r)),
        )
    }

    /// The repository choices for the open dialog, named by their path in the project folder.
    fn repo_choices(&self, np: &NewPull) -> Vec<Choice> {
        let root = self.project(&np.project_id).map(|p| self.checkout_path(p).clone()).unwrap_or_default();
        np.dirs.iter().flatten().map(|d| Choice(d.display().to_string(), repo_label(&root, d))).collect()
    }

    pub fn new_pull_update(&mut self, msg: NewPullMsg) -> Task<Msg> {
        match msg {
            NewPullMsg::Open(id) => {
                self.menu = None;
                self.popup = None;
                let choices = self.pull_projects();
                let id = id.or_else(|| self.active_project_id()).filter(|id| choices.iter().any(|c| &c.0 == id)).or_else(|| choices.first().map(|c| c.0.clone()));
                let Some(id) = id else {
                    self.notice = Some("Pull requests come from a project folder on this computer: add one first.".into());
                    return Task::none();
                };
                let mut np = NewPull::new(id.clone());
                np.writer = self.default_writer();
                self.new_pull = Some(np);
                return self.find_repos(id);
            }
            NewPullMsg::Close => {
                // A push in flight finishes on its own; only the dialog goes.
                self.new_pull = None;
            }
            NewPullMsg::Project(id) => {
                let mut np = NewPull::new(id.clone());
                np.writer = self.new_pull.as_ref().and_then(|old| old.writer.clone()).or_else(|| self.default_writer());
                self.new_pull = Some(np);
                return self.find_repos(id);
            }
            NewPullMsg::Repos(id, dirs) => {
                let Some(np) = self.new_pull.as_mut().filter(|np| np.project_id == id) else { return Task::none() };
                np.dir = dirs.first().cloned();
                np.dirs = Some(dirs);
                if np.dir.is_none() {
                    np.outline = Some(Err("There is no git repository in this folder or the folders inside it.".into()));
                    return Task::none();
                }
                return self.load_outline(None);
            }
            NewPullMsg::Repo(c) => {
                let Some(old) = self.new_pull.take() else { return Task::none() };
                let dir = PathBuf::from(c.0);
                if old.dir.as_ref() == Some(&dir) || old.busy {
                    self.new_pull = Some(old);
                    return Task::none();
                }
                // Another repository: its own branch, commits and target, so the form starts over.
                let mut np = NewPull::new(old.project_id.clone());
                np.writer = old.writer.clone();
                np.dirs = old.dirs.clone();
                np.dir = Some(dir);
                self.new_pull = Some(np);
                return self.load_outline(None);
            }
            NewPullMsg::Reload => {
                if let Some(np) = &mut self.new_pull {
                    np.outline = None;
                    np.error = None;
                    if np.dir.is_none() {
                        // None was found: look again, one may have been cloned since.
                        let id = np.project_id.clone();
                        return self.find_repos(id);
                    }
                    let base = Some(np.base.clone()).filter(|b| !b.is_empty());
                    return self.load_outline(base);
                }
            }
            NewPullMsg::Loaded(dir, r) => {
                let Some(np) = self.new_pull.as_mut().filter(|np| np.dir.as_ref() == Some(&dir)) else { return Task::none() };
                if let Ok(o) = &r {
                    np.base = o.base.clone();
                    if np.title.is_empty() {
                        np.title = o.suggested_title();
                    }
                    if np.body.text().trim().is_empty() {
                        np.body = text_editor::Content::with_text(&o.suggested_body());
                    }
                    if np.branch.is_empty() && o.needs_branch(&o.base) {
                        np.branch = polaris_core::pulls::branch_from_title(&np.title);
                    }
                }
                let first = np.repo.is_none() && np.repo_edit.is_none();
                np.outline = Some(r);
                // Git cannot sign a commit: suggest the GitHub account's name and private email, once.
                let ident = match &np.outline {
                    Some(Ok(o)) if o.needs_identity && o.gh && o.forge.is_github() && !np.ident_asked => {
                        np.ident_asked = true;
                        Some(dir).map(|d| Task::perform(async move { polaris_core::pulls::github_identity(d).await.map_err(|e| e.to_string()) }, |r| wrap(NewPullMsg::IdentityFound(r))))
                    }
                    _ => None,
                }
                .unwrap_or_else(Task::none);
                let Some(np) = self.new_pull.as_mut() else { return ident };
                // The repository the folder was cloned from is the default target.
                if first && let Some(Ok(o)) = &np.outline {
                    match o.origin_repo.clone() {
                        Some(repo) => {
                            np.repo = Some(repo);
                            return Task::batch([ident, self.check_target()]);
                        }
                        None => {
                            np.repo_state = RepoState::Failed(format!("This folder was not cloned from {}: write the repository the pull request goes to.", o.forge.name()));
                            np.repo_edit = Some(String::new());
                        }
                    }
                }
                return ident;
            }
            NewPullMsg::IdentName(v) => {
                if let Some(np) = &mut self.new_pull {
                    np.ident_name = v;
                }
            }
            NewPullMsg::IdentEmail(v) => {
                if let Some(np) = &mut self.new_pull {
                    np.ident_email = v.trim().to_owned();
                }
            }
            NewPullMsg::SaveIdentity(on) => {
                if let Some(np) = &mut self.new_pull {
                    np.save_identity = on;
                }
            }
            NewPullMsg::IdentityFound(r) => {
                if let (Some(np), Ok((name, email))) = (&mut self.new_pull, r) {
                    // Only fills what is still empty: typing wins.
                    if np.ident_name.is_empty() {
                        np.ident_name = name;
                    }
                    if np.ident_email.is_empty() {
                        np.ident_email = email;
                    }
                }
            }
            NewPullMsg::Base(b) => {
                if let Some(np) = &mut self.new_pull
                    && np.base != b
                {
                    np.base = b;
                    return self.new_pull_update(NewPullMsg::Reload);
                }
            }
            NewPullMsg::Branch(b) => {
                if let Some(np) = &mut self.new_pull {
                    np.branch = b.trim().to_owned();
                }
            }
            NewPullMsg::Title(s) => {
                if let Some(np) = &mut self.new_pull {
                    // While the branch name still follows the title, keep it following.
                    if np.branch == polaris_core::pulls::branch_from_title(&np.title) {
                        np.branch = polaris_core::pulls::branch_from_title(&s);
                    }
                    np.title = s;
                }
            }
            NewPullMsg::Body(a) => {
                if let Some(np) = &mut self.new_pull {
                    // While the agent writes, the text is its: selecting and scrolling only.
                    if np.writing.is_none() || !a.is_edit() {
                        np.body.perform(a);
                    }
                }
            }
            NewPullMsg::Writer(c) => {
                if let Some(np) = &mut self.new_pull {
                    np.writer = Some(c.0);
                }
            }
            NewPullMsg::Describe => return self.describe(),
            NewPullMsg::StopDescribe => {
                if let Some(np) = &mut self.new_pull {
                    // Dropping the handle stops the agent; keep what it wrote.
                    np.writing = None;
                    if !np.written.trim().is_empty() {
                        set_text(&mut np.body, &polaris_core::pulls::clean_description(&np.written));
                    }
                }
            }
            NewPullMsg::Described(ev) => {
                let Some(np) = self.new_pull.as_mut().filter(|np| np.writing.is_some()) else { return Task::none() };
                match ev {
                    AgentEvent::Text(s) => {
                        np.written.push_str(&s);
                        set_text(&mut np.body, &np.written);
                        np.body.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                    }
                    AgentEvent::Error(e) => np.error = Some(format!("The agent could not write it: {e}")),
                    AgentEvent::Done => {
                        np.writing = None;
                        if np.written.trim().is_empty() {
                            np.error.get_or_insert_with(|| "The agent wrote nothing.".into());
                        } else {
                            set_text(&mut np.body, &polaris_core::pulls::clean_description(&np.written));
                            np.body.perform(text_editor::Action::Move(text_editor::Motion::DocumentStart));
                        }
                    }
                    _ => {}
                }
            }
            NewPullMsg::Draft(on) => {
                if let Some(np) = &mut self.new_pull {
                    np.draft = on;
                }
            }
            NewPullMsg::Commit(on) => {
                if let Some(np) = &mut self.new_pull {
                    np.commit = on;
                }
            }
            NewPullMsg::AllFiles => {
                if let Some(np) = &mut self.new_pull {
                    np.all_files = !np.all_files;
                }
            }
            NewPullMsg::Create => {
                let busy_project = self.new_pull.as_ref().is_some_and(|np| self.running.keys().any(|tid| self.thread(tid).is_some_and(|t| t.project_id == np.project_id)));
                let dir = self.new_pull_dir();
                let Some(np) = &mut self.new_pull else { return Task::none() };
                let (Some(Ok(outline)), Some(dir)) = (np.outline.clone(), dir) else { return Task::none() };
                let plan = plan_of(np, &outline);
                if !matches!(np.repo_state, RepoState::Ok(_)) {
                    np.error = Some("The repository has to pass its check first.".into());
                    return Task::none();
                }
                if let Err(e) = polaris_core::pulls::check_plan(&outline, &plan) {
                    np.error = Some(e);
                    return Task::none();
                }
                if busy_project && (plan.commit || plan.new_branch.is_some()) {
                    np.error = Some("An agent is working in this project: wait for it before committing or switching branches.".into());
                    return Task::none();
                }
                np.busy = true;
                np.error = None;
                return Task::perform(async move { polaris_core::pulls::create(dir, outline, plan).await.map_err(|e| e.to_string()) }, |r| wrap(NewPullMsg::Created(r)));
            }
            NewPullMsg::Created(r) => {
                let Some(np) = &mut self.new_pull else { return Task::none() };
                np.busy = false;
                match r {
                    Ok(url) => np.done = Some(url),
                    Err(e) => np.error = Some(e),
                }
                // The branch, commits and changes moved: the panel reads them again,
                // and after a failure the form does too, so a second try starts from what is there now.
                let (id, failed) = (np.project_id.clone(), np.done.is_none());
                if failed && matches!(np.outline, Some(Ok(_))) {
                    let base = Some(np.base.clone());
                    return Task::batch([self.panel_update(crate::panel::PanelMsg::Refresh(id.clone())), self.load_outline(base)]);
                }
                return self.panel_update(crate::panel::PanelMsg::Refresh(id));
            }
            NewPullMsg::OpenLink => {
                if let Some(url) = self.new_pull.as_ref().and_then(|np| np.done.clone()).filter(|u| u.starts_with("https://")) {
                    polaris_core::platform::open_url(&url);
                }
            }
            NewPullMsg::RepoEdit => {
                if let Some(np) = &mut self.new_pull {
                    np.repo_edit = Some(np.repo.clone().unwrap_or_default());
                }
            }
            NewPullMsg::RepoInput(v) => {
                if let Some(np) = &mut self.new_pull {
                    np.repo_edit = Some(v);
                }
            }
            NewPullMsg::RepoCancel => {
                if let Some(np) = &mut self.new_pull
                    && np.repo.is_some()
                {
                    np.repo_edit = None;
                    if matches!(np.repo_state, RepoState::Failed(_)) {
                        return self.check_target();
                    }
                }
            }
            NewPullMsg::RepoSubmit => {
                let Some(np) = &mut self.new_pull else { return Task::none() };
                let Some(input) = np.repo_edit.clone() else { return Task::none() };
                let forge = match &np.outline {
                    Some(Ok(o)) => o.forge.clone(),
                    _ => Default::default(),
                };
                match polaris_core::pulls::parse_repo_input(&input, &forge) {
                    Ok(repo) => {
                        np.repo = Some(repo);
                        np.repo_edit = None;
                        return self.check_target();
                    }
                    Err(e) => np.repo_state = RepoState::Failed(e),
                }
            }
            NewPullMsg::RepoChecked(repo, r) => {
                let Some(np) = self.new_pull.as_mut().filter(|np| np.repo.as_deref() == Some(repo.as_str())) else { return Task::none() };
                match r {
                    Ok(check) => {
                        // A base the repository lacks becomes its default branch.
                        let reload = !check.branches.contains(&np.base);
                        if reload {
                            np.base = check.default_branch.clone();
                        }
                        np.repo_state = RepoState::Ok(check);
                        if reload {
                            return self.new_pull_update(NewPullMsg::Reload);
                        }
                    }
                    Err(e) => {
                        np.repo_state = RepoState::Failed(e);
                        np.repo_edit.get_or_insert_with(|| repo.clone());
                    }
                }
            }
            NewPullMsg::RepoOpen => {
                if let Some(url) = self.new_pull.as_ref().and_then(repo_url).filter(|u| u.starts_with("https://")) {
                    polaris_core::platform::open_url(&url);
                }
            }
            NewPullMsg::CopyLink => {
                if let Some(url) = self.new_pull.as_ref().and_then(|np| np.done.clone()) {
                    return Task::batch([iced::clipboard::write(url), self.show_toast("Copied the link".into())]);
                }
            }
        }
        Task::none()
    }

    pub fn new_pull_overlay<'a>(&'a self, t: Tokens, np: &'a NewPull) -> El<'a> {
        let close = button(icon("x", t.s(14.0), t.muted_foreground)).on_press(wrap(NewPullMsg::Close)).padding(6).flat(None, t.accent, t.muted_foreground, 6.0);
        let head = row![icon("git-pull-request", t.s(16.0), t.primary_text), text("New pull request").size(t.s(15.0)), space::horizontal(), close].spacing(10).align_y(Alignment::Center);

        let body: El<'a> = if let Some(url) = &np.done {
            self.new_pull_done(t, url)
        } else {
            self.new_pull_form(t, np)
        };
        let card = container(column![head, body].spacing(14))
            .padding(18)
            .width(Length::Fixed(580.0_f32.min(self.window.width - 40.0).max(320.0)))
            .max_height((self.window.height - 60.0).max(240.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.card)),
                border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 16.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.4), offset: Vector::new(0.0, 14.0), blur_radius: 44.0 },
                ..Default::default()
            });
        // Clicks outside the card close it, unless a push is under way.
        let close_msg = if np.busy { Msg::Nothing } else { wrap(NewPullMsg::Close) };
        let backdrop = mouse_area(container(space()).width(Length::Fill).height(Length::Fill)).on_press(close_msg);
        stack![backdrop, container(crate::anim::reveal(solid(card), t.card, 16.0).pop()).center(Length::Fill)].into()
    }

    fn new_pull_done<'a>(&'a self, t: Tokens, url: &'a str) -> El<'a> {
        let links = row![
            primary_button(t, &format!("Open on {}", polaris_core::pulls::site_name(url)), Some(wrap(NewPullMsg::OpenLink))),
            button(text("Copy link").size(t.s(13.0))).on_press(wrap(NewPullMsg::CopyLink)).padding([8, 16]).flat(Some(t.accent), t.row_hover, t.foreground, 10.0),
            space::horizontal(),
            button(text("Close").size(t.s(13.0))).on_press(wrap(NewPullMsg::Close)).padding([8, 16]).flat(None, t.accent, t.foreground, 10.0),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        column![
            row![icon("circle-check", t.s(16.0), t.success), text("Pull request created").size(t.s(14.0))].spacing(8).align_y(Alignment::Center),
            text(url.to_owned()).size(t.s(12.0)).color(t.muted_foreground),
            links,
        ]
        .spacing(12)
        .into()
    }

    fn new_pull_form<'a>(&'a self, t: Tokens, np: &'a NewPull) -> El<'a> {
        let label = |s: &str| text(s.to_owned()).size(t.s(12.0)).color(t.muted_foreground);
        let projects = self.pull_projects();
        let project = projects.iter().find(|c| c.0 == np.project_id).cloned();
        let mut col = Column::new().spacing(12);
        col = col.push(
            row![
                icon("folder", t.s(14.0), t.muted_foreground),
                ghost_pick(t, projects, project, |c: Choice| wrap(NewPullMsg::Project(c.0))),
                space::horizontal(),
                button(icon("refresh-cw", t.s(13.0), t.muted_foreground)).on_press_maybe((!np.busy).then_some(wrap(NewPullMsg::Reload))).padding(6).flat(None, t.accent, t.muted_foreground, 6.0),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
        // Which repository, when the project folder holds several or the one is inside it.
        let repos = self.repo_choices(np);
        let root = self.project(&np.project_id).map(|p| self.checkout_path(p));
        if repos.len() > 1 || np.dir.as_ref().is_some_and(|d| Some(d) != root) {
            let picked = np.dir.as_ref().and_then(|d| repos.iter().find(|c| c.0 == d.display().to_string()).cloned());
            col = col.push(
                row![
                    icon("git-branch", t.s(14.0), t.muted_foreground),
                    label("Repository folder"),
                    ghost_pick(t, repos, picked, |c: Choice| wrap(NewPullMsg::Repo(c))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }

        let o = match &np.outline {
            None => return col.push(text("Reading the folder…").size(t.s(13.0)).color(t.muted_foreground)).into(),
            Some(Err(e)) => return col.push(banner(t, "triangle-alert", e.clone(), t.error)).into(),
            Some(Ok(o)) => o,
        };

        if !o.gh {
            col = col.push(banner(
                t,
                "triangle-alert",
                "GitHub CLI (gh) wasn't found. Install it from cli.github.com, then sign in with gh auth login, to create pull requests. For a Forgejo server, sign in with fj (see docs/forgejo.md).".into(),
                t.warning,
            ));
        }

        col = col.push(self.repo_row(t, np, o));

        // Branch → base: the target repository's branches once it is checked.
        let mut bases = match &np.repo_state {
            RepoState::Ok(c) => c.branches.clone(),
            _ => o.bases.clone(),
        };
        if !bases.contains(&np.base) {
            bases.insert(0, np.base.clone());
        }
        let needs_branch = o.needs_branch(&np.base);
        let from: El<'a> = if needs_branch {
            crate::fields::input("new-branch-name", &np.branch, |s| wrap(NewPullMsg::Branch(s)), |i| i.font(crate::uifont::current()).size(t.s(13.0)).padding([6, 8]).width(200).style(move |_, s| input_style(t, s)))
        } else {
            chip(t, &o.branch)
        };
        col = col.push(
            row![icon("git-branch", t.s(14.0), t.muted_foreground), from, icon("arrow-right", t.s(13.0), t.muted_foreground), ghost_pick(t, bases, Some(np.base.clone()), |b: String| wrap(NewPullMsg::Base(b)))]
                .spacing(8)
                .align_y(Alignment::Center),
        );
        if needs_branch {
            col = col.push(label(&format!("You are on {}: the pull request goes from a new branch, started here with your work.", np.base)));
        }

        // What it holds: commits and changed files.
        let (added, removed) = o.files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        let summary = if o.commits.is_empty() {
            format!("No commits that {} lacks yet", np.base)
        } else {
            format!("{} commit{} · {} file{} · +{added} −{removed}", o.commits.len(), plural(o.commits.len()), o.files.len(), plural(o.files.len()))
        };
        let mut list = Column::new().spacing(2);
        // The whole form scrolls; this list is kept short instead of scrolling too.
        for c in o.commits.iter().take(LIST_MAX) {
            list = list.push(
                row![
                    text(c.hash.clone()).size(t.s(11.0)).color(t.muted_foreground).font(iced::Font::MONOSPACE),
                    text(ellipsize(&c.subject, 60)).size(t.s(12.0)).width(Length::Fill),
                    text(c.when.clone()).size(t.s(11.0)).color(t.muted_foreground),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if !o.commits.is_empty() && !o.files.is_empty() {
            list = list.push(space().height(4));
        }
        for f in o.files.iter().take(LIST_MAX) {
            list = list.push(file_line(t, f));
        }
        let hidden = o.commits.len().saturating_sub(LIST_MAX) + o.files.len().saturating_sub(LIST_MAX);
        if hidden > 0 {
            list = list.push(label(&format!("…and {hidden} more")));
        }
        let mut changes = column![row![icon("git-commit", t.s(14.0), t.muted_foreground), text(summary).size(t.s(13.0))].spacing(8).align_y(Alignment::Center)].spacing(6);
        if !o.commits.is_empty() || !o.files.is_empty() {
            changes = changes.push(container(list).width(Length::Fill).padding([6, 10]).style(move |_| surface(t.sidebar_control, Color::TRANSPARENT, 8.0)));
        }
        col = col.push(changes);

        // Uncommitted work in the folder: exactly the files named here are committed.
        if !o.uncommitted.is_empty() {
            let (a, r) = o.uncommitted.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
            let n = o.uncommitted.len();
            let ask = row![
                column![
                    text(format!("Commit the {n} uncommitted file{} first", plural(n))).size(t.s(13.0)),
                    label(&format!("+{a} −{r}, only the files listed here, with the title as the message")),
                ]
                .spacing(2)
                .width(Length::Fill),
                crate::settings_view::sw(t, np.commit, |on| wrap(NewPullMsg::Commit(on))),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            let mut list = Column::new().spacing(2);
            for f in o.uncommitted.iter().take(if np.all_files { n } else { UNCOMMITTED_SHOWN }) {
                list = list.push(file_line(t, f));
            }
            if n > UNCOMMITTED_SHOWN {
                let more = if np.all_files { "Show fewer".to_owned() } else { format!("Show all {n}") };
                list = list.push(button(text(more).size(t.s(11.0)).color(t.primary_text)).on_press(wrap(NewPullMsg::AllFiles)).padding([4, 8]).flat(None, t.accent, t.primary_text, 6.0));
            }
            col = col.push(column![ask, container(list).width(Length::Fill).padding([6, 10]).style(move |_| surface(t.sidebar_control, Color::TRANSPARENT, 8.0))].spacing(6));
        }
        if o.left_out > 0 {
            col = col.push(label(&format!("Stays uncommitted: {} change{} outside this folder or in repositories inside it.", o.left_out, plural(o.left_out))));
        }

        if !o.exposed.is_empty() {
            let line = format!("Commits already on this branch carry {}. Polaris signs its own commit with GitHub's private address but does not rewrite yours.", o.exposed.join(" and "));
            col = col.push(
                row![icon("info", t.s(13.0), t.warning), text(line).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(crate::uifont::Wrapping::WordOrGlyph)]
                    .spacing(8),
            );
        }

        if o.needs_identity && np.commit && !o.uncommitted.is_empty() {
            let field = |hint: &'static str, v: &'a str, f: fn(String) -> NewPullMsg| -> El<'a> {
                crate::fields::input(hint, v, move |s| wrap(f(s)), |i| i.font(crate::uifont::current()).size(t.s(13.0)).padding([6, 8]).style(move |_, s| input_style(t, s)))
            };
            col = col.push(
                column![
                    row![icon("user", t.s(14.0), t.warning), text("Git doesn't know who you are yet").size(t.s(13.0))].spacing(8).align_y(Alignment::Center),
                    label(if o.forge.is_github() {
                        "Every commit is signed with a name and email. Filled in from your GitHub account; the email is GitHub's private one, so your real address stays hidden."
                    } else {
                        "Every commit is signed with a name and email. Use the ones you want to appear in the repository's history."
                    }),
                    row![field("Name", &np.ident_name, NewPullMsg::IdentName), field("Email", &np.ident_email, NewPullMsg::IdentEmail)].spacing(8),
                    row![
                        column![text("Use for every repository").size(t.s(13.0)), label("Saves them in git (git config --global), so other commits work too")].spacing(2).width(Length::Fill),
                        crate::settings_view::sw(t, np.save_identity, |on| wrap(NewPullMsg::SaveIdentity(on))),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                ]
                .spacing(6),
            );
        }

        let title = crate::fields::input("Title", &np.title, |s| wrap(NewPullMsg::Title(s)), |i| i.font(crate::uifont::current()).size(t.s(14.0)).padding(10).style(move |_, s| input_style(t, s)));
        let body = text_editor(&np.body)
            .font(crate::uifont::current())
            .placeholder("Description (Markdown): what changes and why")
            .on_action(|a| wrap(NewPullMsg::Body(a)))
            .height(Length::Shrink)
            .min_height(130)
            .max_height(260)
            .size(t.s(13.0))
            .padding(10)
            .style(move |_, _| text_editor::Style {
                background: t.sidebar_control.into(),
                border: Border { color: crate::theme::edge(t.sidebar_control, t.input), width: 1.0, radius: 8.0.into() },
                placeholder: t.muted_foreground,
                value: t.foreground,
                selection: t.primary_subtle,
            });
        let body = crate::fields::editor(body, "pull-body", &np.body, move |a| wrap(NewPullMsg::Body(a)));
        let writers = self.writer_choices();
        let writer = writers.iter().find(|c| Some(&c.0) == np.writer.as_ref()).cloned();
        let writing = np.writing.is_some();
        let ai: El<'a> = if writing {
            button(row![icon("square", t.s(12.0), t.foreground), text("Stop").size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press(wrap(NewPullMsg::StopDescribe))
                .padding([5, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        } else {
            button(row![icon("sparkles", t.s(13.0), t.primary_text), text("Write with AI").size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press_maybe((!np.busy && writer.is_some()).then_some(wrap(NewPullMsg::Describe)))
                .padding([5, 10])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let describe_bar = row![
            label("Description"),
            space::horizontal(),
            // A fixed width: at its own width the list is as wide as its longest model name,
            // which pushed the button out of the dialog.
            ghost_pick(t, writers, writer, |c: Choice| wrap(NewPullMsg::Writer(c))).placeholder("No agent installed").width(t.s(220.0)),
            ai,
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mut describe = column![describe_bar, body].spacing(5);
        if writing {
            let who = np.writer.as_deref().map(|id| polaris_core::catalog::model_name(polaris_core::catalog::find_model(id).map_or(polaris_core::model::ProviderKind::Claude, |m| m.provider), Some(id))).unwrap_or_default();
            let status = if np.written.is_empty() { format!("{who} is reading the changes…") } else { format!("{who} is writing…") };
            describe = describe.push(label(&status));
        }
        col = col.push(column![label("Title"), title].spacing(5)).push(describe);

        col = col.push(
            row![
                column![text("Draft").size(t.s(13.0)), label("Open it as a draft, not ready for review yet")].spacing(2).width(Length::Fill),
                crate::settings_view::sw(t, np.draft, |on| wrap(NewPullMsg::Draft(on))),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );

        if let Some(e) = &np.error {
            col = col.push(banner(t, "circle-alert", e.clone(), t.error));
        }
        let go_label = if np.busy { "Pushing and creating…" } else { "Create pull request" };
        let can = !np.busy && o.gh && np.writing.is_none() && matches!(np.repo_state, RepoState::Ok(_)) && np.repo_edit.is_none();
        // The note gets a line of its own, so a long branch name never squeezes the buttons.
        col = col.push(label(&format!(
            "Pushes {} to {} first.",
            if needs_branch { np.branch.as_str() } else { o.branch.as_str() },
            if plan_of(np, o).via_fork { "your fork" } else { o.remote.as_str() }
        )));
        col = col.push(
            row![
                space::horizontal(),
                button(text("Cancel").size(t.s(13.0)).wrapping(crate::uifont::Wrapping::None)).on_press_maybe((!np.busy).then_some(wrap(NewPullMsg::Close))).padding([8, 16]).flat(None, t.accent, t.foreground, 10.0),
                primary_button(t, go_label, can.then_some(wrap(NewPullMsg::Create))),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        // Only as tall as the form; scrolls when the window is shorter.
        iced::widget::scrollable(col.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 6.0, left: 0.0 }))
            .height(Length::Shrink)
            .direction(iced::widget::scrollable::Direction::Vertical(iced::widget::scrollable::Scrollbar::new().width(4).scroller_width(4)))
            .into()
    }
}

/// Commits, and files, listed in the dialog before "…and N more".
const LIST_MAX: usize = 6;

/// Uncommitted files listed before "Show all": more than fit without scrolling, as they get pushed.
const UNCOMMITTED_SHOWN: usize = 40;

/// The target repository's page: as the forge gave it once checked, else built from its name.
fn repo_url(np: &NewPull) -> Option<String> {
    let forge = match &np.outline {
        Some(Ok(o)) => o.forge.clone(),
        _ => Default::default(),
    };
    match &np.repo_state {
        RepoState::Ok(c) if !c.url.is_empty() => Some(c.url.clone()),
        _ => np.repo.as_ref().map(|r| forge.repo_url(r)),
    }
}

impl App {
    /// "Repository": the target, linked, its check, and Change; or the field to pick another.
    fn repo_row<'a>(&'a self, t: Tokens, np: &'a NewPull, o: &'a Outline) -> El<'a> {
        let lead = row![icon("link", t.s(14.0), t.muted_foreground), text("Repository").size(t.s(12.0)).color(t.muted_foreground)].spacing(8).align_y(Alignment::Center);
        let small = |label: &'static str, msg: Option<Msg>| -> El<'a> { button(text(label).size(t.s(12.0))).on_press_maybe(msg).padding([5, 10]).flat(Some(t.accent), t.border, t.foreground, 8.0) };
        let mut col = Column::new().spacing(6);
        if let Some(input) = &np.repo_edit {
            let hint = if o.forge.is_github() { "owner/name or its github.com address" } else { "owner/name or its address" };
            let field = crate::fields::input(hint, input, |v| wrap(NewPullMsg::RepoInput(v)), |i| {
                i.font(crate::uifont::current()).on_submit(wrap(NewPullMsg::RepoSubmit)).size(t.s(13.0)).padding([6, 8]).style(move |_, s| input_style(t, s))
            });
            let mut r = row![lead, field, small("Check", (!np.busy && o.gh).then_some(wrap(NewPullMsg::RepoSubmit)))].spacing(8).align_y(Alignment::Center);
            if np.repo.is_some() {
                r = r.push(small("Cancel", Some(wrap(NewPullMsg::RepoCancel))));
            }
            col = col.push(r);
        } else {
            let name = np.repo.clone().unwrap_or_default();
            let link = button(row![text(name).size(t.s(13.0)).color(t.primary_text), icon("external-link", t.s(12.0), t.primary_text)].spacing(5).align_y(Alignment::Center))
                .on_press(wrap(NewPullMsg::RepoOpen))
                .padding([4, 6])
                .flat(None, t.accent, t.primary_text, 6.0);
            let status: El<'a> = match &np.repo_state {
                RepoState::Checking => text("Checking…").size(t.s(11.0)).color(t.muted_foreground).into(),
                RepoState::Ok(_) => row![icon("circle-check", t.s(12.0), t.success), text("Checked").size(t.s(11.0)).color(t.success)].spacing(4).align_y(Alignment::Center).into(),
                RepoState::Failed(_) => row![icon("circle-alert", t.s(12.0), t.error), text("Not usable").size(t.s(11.0)).color(t.error)].spacing(4).align_y(Alignment::Center).into(),
                RepoState::Unchecked => text("Not checked (needs gh)").size(t.s(11.0)).color(t.muted_foreground).into(),
            };
            col = col.push(row![lead, link, status, space::horizontal(), small("Change", (!np.busy).then_some(wrap(NewPullMsg::RepoEdit)))].spacing(8).align_y(Alignment::Center));
        }
        match &np.repo_state {
            RepoState::Failed(e) => col = col.push(banner(t, "circle-alert", e.clone(), t.error)),
            RepoState::Ok(c) => {
                let mut notes = vec![];
                if np.repo.as_deref() == o.origin_repo.as_deref() {
                    notes.push("the repository this folder was cloned from".to_owned());
                }
                if let Some(parent) = &c.fork_of {
                    notes.push(format!("a fork of {parent}"));
                }
                if let Some(push) = o.push_repo.as_deref().filter(|p| !p.eq_ignore_ascii_case(&c.repo)) {
                    notes.push(format!("opened from your branch on {push}"));
                }
                if !notes.is_empty() {
                    let mut line = notes.join(", ");
                    line[..1].make_ascii_uppercase();
                    col = col.push(text(line).size(t.s(11.0)).color(t.muted_foreground));
                }
                if !c.can_push_branch {
                    let push = o.push_repo.as_deref().unwrap_or(&c.repo);
                    col = col.push(banner(
                        t,
                        "git-fork",
                        if o.forge.is_github() {
                            format!("Your GitHub account can't push to {push}, so your branch goes to your own fork of it (Polaris makes one with gh if you have none) and the pull request opens from there.")
                        } else {
                            format!("Your account can't push to {push}. Fork it on {}, add the fork as a remote and push your branch there first.", o.forge.name())
                        },
                        t.primary_text,
                    ));
                }
            }
            _ => {}
        }
        col.into()
    }
}

/// The plan the form describes.
fn plan_of(np: &NewPull, o: &Outline) -> Plan {
    Plan {
        repo: np.repo.clone().unwrap_or_default(),
        base: np.base.clone(),
        title: np.title.trim().to_owned(),
        body: np.body.text().trim_end().to_owned(),
        draft: np.draft,
        new_branch: o.needs_branch(&np.base).then(|| np.branch.clone()),
        commit: np.commit && !o.uncommitted.is_empty(),
        identity: o.needs_identity.then(|| (np.ident_name.trim().to_owned(), np.ident_email.trim().to_owned())),
        save_identity: o.needs_identity && np.save_identity,
        via_fork: matches!(&np.repo_state, RepoState::Ok(c) if !c.can_push_branch),
    }
}

/// Replaces an editor's text in place. A fresh `Content` swapped in under a
/// laid-out editor can stay blank until the next edit.
fn set_text(content: &mut text_editor::Content, s: &str) {
    content.perform(text_editor::Action::SelectAll);
    let edit = if s.is_empty() { text_editor::Edit::Delete } else { text_editor::Edit::Paste(std::sync::Arc::new(s.to_owned())) };
    content.perform(text_editor::Action::Edit(edit));
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn chip<'a>(t: Tokens, label: &str) -> El<'a> {
    container(text(label.to_owned()).size(t.s(12.0)).font(iced::Font::MONOSPACE)).padding([4, 8]).style(move |_| surface(t.accent, Color::TRANSPARENT, 6.0)).into()
}

fn file_line<'a>(t: Tokens, f: &polaris_core::model::FileChange) -> El<'a> {
    row![
        text(f.path.clone()).size(t.s(12.0)).width(Length::Fill).wrapping(crate::uifont::Wrapping::WordOrGlyph),
        text(format!("+{}", f.added)).size(t.s(11.0)).color(t.success),
        text(format!("−{}", f.removed)).size(t.s(11.0)).color(t.error),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn banner<'a>(t: Tokens, ic: &'static str, msg: String, ink: Color) -> El<'a> {
    container(row![icon(ic, t.s(14.0), ink), text(msg).size(t.s(12.0)).width(Length::Fill)].spacing(8).align_y(Alignment::Start))
        .padding([8, 10])
        .width(Length::Fill)
        .style(move |_| surface(Color { a: 0.12, ..ink }, Color { a: 0.35, ..ink }, 8.0))
        .into()
}

fn primary_button<'a>(t: Tokens, label: &str, msg: Option<Msg>) -> El<'a> {
    button(text(label.to_owned()).size(t.s(13.0)).color(t.primary_foreground).wrapping(crate::uifont::Wrapping::None))
        .on_press_maybe(msg)
        .padding([8, 18])
        .style(move |_, status| iced::widget::button::Style {
            background: Some(Background::Color(match status {
                iced::widget::button::Status::Disabled => t.primary_subtle,
                iced::widget::button::Status::Hovered => t.primary_hover,
                _ => t.primary,
            })),
            text_color: t.primary_foreground,
            border: Border { radius: 10.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
}

/// A repository's name in the folder picker: its path inside the project folder.
fn repo_label(root: &std::path::Path, dir: &std::path::Path) -> String {
    match dir.strip_prefix(root) {
        Ok(rel) if rel.as_os_str().is_empty() => "This folder".into(),
        Ok(rel) => rel.display().to_string(),
        Err(_) => dir.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_are_named_by_their_place_in_the_project() {
        let root = std::path::Path::new("/work/site");
        assert_eq!(repo_label(root, root), "This folder");
        assert_eq!(repo_label(root, &root.join("backend")), "backend");
        assert_eq!(repo_label(root, &root.join("libs/core")), "libs/core");
    }

    #[test]
    fn the_form_becomes_a_plan() {
        let o = Outline { gh: true, branch: "main".into(), remote: "origin".into(), base: "main".into(), ..Default::default() };
        let mut np = NewPull::new("p".into());
        np.base = "main".into();
        np.title = "  Fix it ".into();
        np.branch = "fix-it".into();
        np.body = text_editor::Content::with_text("Why\n\n");
        np.repo = Some("o/r".into());
        let plan = plan_of(&np, &o);
        assert_eq!((plan.title.as_str(), plan.body.as_str(), plan.new_branch.as_deref()), ("Fix it", "Why", Some("fix-it")));
        assert!(!plan.commit, "nothing to commit");
        assert_eq!(plan.repo, "o/r");
        assert_eq!(repo_url(&np).as_deref(), Some("https://github.com/o/r"));
        set_text(&mut np.body, "A\nB");
        set_text(&mut np.body, "C");
        assert_eq!(np.body.text().trim_end(), "C");
        let on_feature = Outline { branch: "fix-it".into(), ..o };
        assert_eq!(plan_of(&np, &on_feature).new_branch, None);
    }
}
