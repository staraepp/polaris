//! Settings → Providers: what each agent CLI is, whether it is signed in, and
//! buttons to install, update and sign in.

use crate::app::*;
use crate::popups::provider_mark;
use crate::settings_view::{card, setting_row, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, column, container, row};
use iced::{Alignment, Color, Length, Task};
use polaris_core::model::ProviderKind;
use polaris_core::setup::{self, Action, Auth, Status};
use std::collections::VecDeque;

/// Lines of installer output kept on screen.
const TAIL: usize = 8;

#[derive(Debug, Clone)]
pub enum SetupMsg {
    Check,
    Checked(Vec<Status>),
    /// Shows the command and waits for a yes.
    Ask(ProviderKind, Action),
    Cancel,
    Run(ProviderKind, Action),
    Line(String),
    Finished(Result<(), String>),
    SignIn(ProviderKind),
}

pub struct Job {
    provider: ProviderKind,
    action: Action,
    lines: VecDeque<String>,
    /// `None` while running.
    result: Option<Result<(), String>>,
}

#[derive(Default)]
pub struct Setup {
    status: Vec<Status>,
    checking: bool,
    asking: Option<(ProviderKind, Action)>,
    job: Option<Job>,
    note: Option<(ProviderKind, String)>,
    /// Ticks left during which sign-in state is looked at again.
    watching: u32,
}

impl Setup {
    fn busy(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.result.is_none())
    }

    /// Called every tick: after opening a sign-in terminal, notice the result.
    pub fn tick(&mut self) -> bool {
        let look = self.watching > 0 && !self.checking;
        self.watching = self.watching.saturating_sub(1);
        look && self.watching % 2 == 0
    }
}

fn verb(a: Action) -> &'static str {
    match a {
        Action::Install => "Install",
        Action::Update => "Update",
    }
}

impl App {
    pub fn setup_update(&mut self, msg: SetupMsg) -> Task<Msg> {
        match msg {
            SetupMsg::Check => {
                if self.setup.checking {
                    return Task::none();
                }
                self.setup.checking = true;
                return Task::perform(
                    async {
                        iced::futures::future::join_all(ProviderKind::ALL.map(setup::check)).await
                    },
                    |s| Msg::Setup(SetupMsg::Checked(s)),
                );
            }
            SetupMsg::Checked(status) => {
                self.setup.checking = false;
                self.setup.status = status;
            }
            SetupMsg::Ask(p, a) => {
                self.setup.note = None;
                if !self.setup.busy() {
                    self.setup.job = None;
                    self.setup.asking = Some((p, a));
                }
            }
            SetupMsg::Cancel => self.setup.asking = None,
            SetupMsg::Run(p, action) => {
                if self.setup.busy() {
                    return Task::none();
                }
                self.setup.asking = None;
                self.setup.job = Some(Job { provider: p, action, lines: VecDeque::new(), result: None });
                let stream = iced::stream::channel(64, async move |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
                    use iced::futures::{SinkExt, future};
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                    let mut lines = out.clone();
                    let forward = async move {
                        while let Some(l) = rx.recv().await {
                            let _ = lines.send(Msg::Setup(SetupMsg::Line(l))).await;
                        }
                    };
                    let (result, ()) = future::join(setup::run(p, action, tx), forward).await;
                    let _ = out.send(Msg::Setup(SetupMsg::Finished(result.map_err(|e| format!("{e:#}"))))).await;
                });
                return Task::run(stream, |m| m);
            }
            SetupMsg::Line(l) => {
                if let Some(j) = &mut self.setup.job {
                    j.lines.push_back(l);
                    while j.lines.len() > TAIL {
                        j.lines.pop_front();
                    }
                }
            }
            SetupMsg::Finished(r) => {
                if let Some(j) = &mut self.setup.job {
                    j.result = Some(r);
                }
                return Task::batch([load_providers(), self.setup_update(SetupMsg::Check)]);
            }
            SetupMsg::SignIn(p) => {
                self.setup.note = Some((
                    p,
                    match setup::sign_in(p) {
                        Ok(()) => {
                            // Five minutes of looking, at a tick every five seconds.
                            self.setup.watching = 60;
                            if p == ProviderKind::Pi { "Type /login in the terminal that opened, and pick a provider.".into() } else { "Finish signing in in the terminal that opened.".into() }
                        }
                        Err(e) => format!("{e:#}"),
                    },
                ));
            }
        }
        Task::none()
    }

    pub fn s_providers(&self, t: Tokens) -> Column<'_, Msg> {
        let s = &self.setup;
        let head = row![
            text("Polaris drives the agent CLIs on this computer, with your own accounts.").size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill),
            small_button(t, if s.checking { "Checking…" } else { "Check again" }, Msg::Setup(SetupMsg::Check), false),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let mut page = column![head];
        for p in ProviderKind::ALL {
            page = page.push(self.provider_card(t, p));
        }
        let bwrap = match self.bwrap {
            true => "Installed.",
            false if cfg!(target_os = "linux") => "Not installed: add the bubblewrap package with your system's package manager.",
            false => "Only available on Linux.",
        };
        page.push(card(
            t,
            Some("Isolation"),
            vec![setting_row(t, "bubblewrap", &format!("Isolated projects run their agent in a sandbox: an empty home folder, a read-only system, and write access to the project only. The network stays on. {bwrap}"), iced::widget::space().into())],
        ))
    }

    fn provider_card(&self, t: Tokens, p: ProviderKind) -> El<'_> {
        let s = &self.setup;
        let status = s.status.iter().find(|x| x.provider == p);
        let (path, version) = match status {
            Some(x) => (x.path.clone(), x.version.clone()),
            None => match self.providers.iter().find(|(k, _)| *k == p).and_then(|(_, f)| f.clone()) {
                Some((path, v)) => (Some(path), v),
                None => (None, String::new()),
            },
        };
        let known = status.is_some() || !self.providers.is_empty();
        let (state, ink) = match (&path, status.map(|x| &x.auth)) {
            (None, _) if known => ("Not installed".to_owned(), t.warning),
            (None, _) => ("Checking…".to_owned(), t.muted_foreground),
            (_, Some(Auth::SignedIn(how))) if how.is_empty() => ("Signed in".to_owned(), t.primary_text),
            (_, Some(Auth::SignedIn(how))) => (format!("Signed in, {how}"), t.primary_text),
            // OpenCode also has models that need no account.
            (_, Some(Auth::SignedOut)) if p == ProviderKind::OpenCode => ("No accounts connected".to_owned(), t.muted_foreground),
            (_, Some(Auth::SignedOut)) => ("Sign in needed".to_owned(), t.warning),
            _ => ("Installed".to_owned(), t.muted_foreground),
        };
        let about = match &path {
            Some(path) => format!("{version}  ·  {}", path.display()),
            None => format!("Installs into your home folder with the maker's installer: {}", setup::install_command(p)),
        };
        let busy = s.busy();
        let mut buttons = row![text(state).size(t.s(12.0)).color(ink)].spacing(8).align_y(Alignment::Center);
        if path.is_some() {
            let signed_in = matches!(status.map(|x| &x.auth), Some(Auth::SignedIn(_)));
            buttons = buttons.push(small_button(t, if signed_in { "Switch account" } else { "Sign in" }, Msg::Setup(SetupMsg::SignIn(p)), false));
            if !busy {
                buttons = buttons.push(small_button(t, "Update", Msg::Setup(SetupMsg::Ask(p, Action::Update)), false));
            }
        } else if known && !busy {
            buttons = buttons.push(small_button(t, "Install", Msg::Setup(SetupMsg::Ask(p, Action::Install)), false));
        }
        let title = row![provider_mark(t, p), text(p.label()).size(t.s(14.0)).width(Length::Fill), buttons].spacing(10).align_y(Alignment::Center);
        let mut body = column![title, text(about).size(t.s(11.5)).color(t.muted_foreground)].spacing(8);
        if let Some((_, note)) = s.note.as_ref().filter(|(k, _)| *k == p) {
            let command = format!("{} {}", p.binary(), setup::login_args(p).join(" ")).trim_end().to_owned();
            body = body.push(row![text(note.clone()).size(t.s(12.0)).width(Length::Fill), small_button(t, "Copy command", Msg::CopyText(command), false)].spacing(8).align_y(Alignment::Center));
        }
        if let Some((_, action)) = s.asking.filter(|(k, _)| *k == p) {
            let warn = match action {
                Action::Install => "This downloads and runs a script from the maker of the tool. It may add the tool to your shell's PATH.",
                Action::Update => "This runs the tool's own updater.",
            };
            let command = setup::shown(p, action);
            body = body.push(
                column![
                    text(warn).size(t.s(12.0)),
                    code(t, command.clone()),
                    row![
                        small_button(t, &format!("{} now", verb(action)), Msg::Setup(SetupMsg::Run(p, action)), false),
                        small_button(t, "Copy", Msg::CopyText(command), false),
                        small_button(t, "Cancel", Msg::Setup(SetupMsg::Cancel), false),
                    ]
                    .spacing(8)
                ]
                .spacing(8),
            );
        }
        if let Some(j) = s.job.as_ref().filter(|j| j.provider == p) {
            let (words, ink) = match &j.result {
                None => (format!("{} running…", verb(j.action)), t.muted_foreground),
                Some(Ok(())) => (format!("{} finished.", verb(j.action)), t.primary_text),
                Some(Err(e)) => (e.clone(), t.error),
            };
            body = body.push(text(words).size(t.s(12.0)).color(ink));
            if !j.lines.is_empty() {
                body = body.push(code(t, j.lines.iter().cloned().collect::<Vec<_>>().join("\n")));
            }
        }
        card(t, None, vec![container(body).padding(16).into()])
    }
}

pub fn code<'a>(t: Tokens, words: String) -> El<'a> {
    container(text(words).size(t.s(11.5)).font(crate::uifont::code_font()))
        .padding([8, 10])
        .width(Length::Fill)
        .clip(true)
        .style(move |_| surface(t.accent, Color::TRANSPARENT, 8.0))
        .into()
}
