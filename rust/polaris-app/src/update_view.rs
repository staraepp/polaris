//! Settings → Updates: check GitHub for a newer Polaris, build it and restart.

use crate::app::*;
use crate::settings_view::{card, setting_row, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use iced::widget::{Column, column, container, row, space};
use iced::{Alignment, Length, Task};
use polaris_core::update::{self, Check};
use std::collections::VecDeque;
use std::path::PathBuf;

/// Output lines kept on the card.
const TAIL: usize = 14;

#[derive(Debug, Clone)]
pub enum UpdMsg {
    Check,
    Checked(Result<Check, String>),
    /// Asks before building (it takes minutes and replaces the program).
    Ask,
    Cancel,
    Run,
    Line(String),
    Finished(Result<PathBuf, String>),
    Restart(PathBuf),
}

#[derive(Default)]
pub struct Updater {
    pub checking: bool,
    pub check: Option<Result<Check, String>>,
    pub asking: bool,
    pub running: bool,
    pub lines: VecDeque<String>,
    pub done: Option<Result<PathBuf, String>>,
}

fn short(c: &str) -> &str {
    &c[..c.len().min(8)]
}

impl App {
    pub fn update_update(&mut self, msg: UpdMsg) -> Task<Msg> {
        let u = &mut self.updater;
        match msg {
            UpdMsg::Check => {
                if u.checking || u.running {
                    return Task::none();
                }
                u.checking = true;
                return Task::perform(async { update::check().await.map_err(|e| format!("{e:#}")) }, |r| Msg::Update(UpdMsg::Checked(r)));
            }
            UpdMsg::Checked(r) => (u.checking, u.check) = (false, Some(r)),
            UpdMsg::Ask => u.asking = true,
            UpdMsg::Cancel => u.asking = false,
            UpdMsg::Run => {
                if u.running {
                    return Task::none();
                }
                (u.asking, u.running, u.done) = (false, true, None);
                u.lines.clear();
                let stream = iced::stream::channel(64, async move |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
                    use iced::futures::{SinkExt, future};
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                    let mut lines = out.clone();
                    let forward = async move {
                        while let Some(l) = rx.recv().await {
                            let _ = lines.send(Msg::Update(UpdMsg::Line(l))).await;
                        }
                    };
                    let (result, ()) = future::join(update::install(tx), forward).await;
                    let _ = out.send(Msg::Update(UpdMsg::Finished(result.map_err(|e| format!("{e:#}"))))).await;
                });
                return Task::run(stream, |m| m);
            }
            UpdMsg::Line(l) => {
                u.lines.push_back(l);
                while u.lines.len() > TAIL {
                    u.lines.pop_front();
                }
            }
            UpdMsg::Finished(r) => (u.running, u.done) = (false, Some(r)),
            UpdMsg::Restart(exe) => {
                if !self.running.is_empty() {
                    self.updater.done = Some(Err("An agent is still working. Restart when it has finished.".into()));
                    return Task::none();
                }
                self.persist();
                return match update::restart(&exe) {
                    Ok(()) => iced::exit(),
                    Err(e) => {
                        self.updater.done = Some(Err(format!("{e:#}")));
                        Task::none()
                    }
                };
            }
        }
        Task::none()
    }

    pub fn s_updates(&self, t: Tokens) -> Column<'_, Msg> {
        let u = &self.updater;
        let current = update::current_commit();
        let version = match &current {
            Some(c) => format!("Version {} · commit {}", env!("CARGO_PKG_VERSION"), short(c)),
            None => format!("Version {} · commit unknown", env!("CARGO_PKG_VERSION")),
        };
        let mut body = column![
            row![
                column![text("Polaris").size(t.s(14.0)), text(version).size(t.s(12.0)).color(t.muted_foreground)].spacing(4).width(Length::Fill),
                small_button(t, if u.checking { "Checking…" } else { "Check for updates" }, Msg::Update(UpdMsg::Check), false),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        ]
        .spacing(10);
        match &u.check {
            None => {}
            Some(Err(e)) => body = body.push(text(e.clone()).size(t.s(12.0)).color(t.error)),
            Some(Ok(c)) if c.newer.is_empty() && !c.unknown_base => body = body.push(text("You have the latest version.").size(t.s(12.0)).color(t.primary_text)),
            Some(Ok(c)) => {
                let head = if c.unknown_base {
                    format!("The latest is {}. This build's commit is unknown, so updating builds it to be sure.", short(&c.latest))
                } else {
                    format!("{} new change{} on GitHub:", c.newer.len(), if c.newer.len() == 1 { "" } else { "s" })
                };
                let mut list = column![text(head).size(t.s(12.0))].spacing(3);
                for s in c.newer.iter().take(12) {
                    list = list.push(text(format!("•  {s}")).size(t.s(12.0)).color(t.muted_foreground));
                }
                if c.newer.len() > 12 {
                    list = list.push(text(format!("and {} more", c.newer.len() - 12)).size(t.s(12.0)).color(t.muted_foreground));
                }
                body = body.push(list);
                if let Some(why) = update::blocker() {
                    body = body.push(text(why).size(t.s(12.0)).color(t.warning));
                } else if !u.running && !u.asking && !matches!(u.done, Some(Ok(_))) {
                    body = body.push(small_button(t, "Update", Msg::Update(UpdMsg::Ask), false));
                }
            }
        }
        if u.asking {
            body = body.push(
                column![
                    text(format!(
                        "Polaris downloads {} into {}, builds it with your Rust (a few minutes, the app keeps working), and puts the new program in place of this one.",
                        update::REPO,
                        update::source_dir().display()
                    ))
                    .size(t.s(12.0)),
                    row![small_button(t, "Download and build", Msg::Update(UpdMsg::Run), false), small_button(t, "Cancel", Msg::Update(UpdMsg::Cancel), false)].spacing(8),
                ]
                .spacing(8),
            );
        }
        if u.running {
            body = body.push(text("Updating…").size(t.s(12.0)).color(t.muted_foreground));
        }
        match &u.done {
            Some(Ok(exe)) => {
                body = body.push(
                    row![
                        text("The update is installed. Restart to use it.").size(t.s(12.0)).color(t.primary_text).width(Length::Fill),
                        small_button(t, "Restart now", Msg::Update(UpdMsg::Restart(exe.clone())), false),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
            Some(Err(e)) => body = body.push(text(e.clone()).size(t.s(12.0)).color(t.error)),
            None => {}
        }
        if !u.lines.is_empty() {
            body = body.push(crate::providers_view::code(t, u.lines.iter().cloned().collect::<Vec<_>>().join("\n")));
        }
        column![
            card(t, Some("Updates"), vec![container(body).padding(16).into()]),
            card(
                t,
                Some("How it works"),
                vec![setting_row(
                    t,
                    "From the GitHub repository",
                    "Checking only fetches with git. Updating builds the latest main with cargo (Rust 1.85 or later) and needs nothing else. Your threads and settings stay as they are.",
                    space().into()
                )]
            ),
        ]
    }
}
