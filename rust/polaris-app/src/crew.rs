//! Several agents in one thread. Each added agent is a thread of its own (its session,
//! model, draft and turns) whose `lead` is the thread it joined; the chat shows them as
//! tabs over the timeline, each in its own colour, and the sidebar lists the thread once.

use crate::app::*;
use crate::icons::icon;
use crate::panel::PanelMsg;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Row, button, column, container, row, space};
use iced::{Alignment, Color, Length, Padding};
use polaris_core::catalog;
use polaris_core::model::{ProviderKind, Thread};

/// What a tab calls an agent: its model, numbered when two agents run the same one.
pub fn agent_label(crew: &[&Thread], i: usize) -> String {
    let name = |t: &Thread| catalog::model_name(t.provider, t.model.as_deref());
    let me = name(crew[i]);
    let same: Vec<usize> = (0..crew.len()).filter(|j| name(crew[*j]) == me).collect();
    match same.iter().position(|j| *j == i) {
        Some(n) if same.len() > 1 => format!("{me} {}", n + 1),
        _ => me,
    }
}

impl App {
    /// Agent CLIs found on this machine (the given one when none is found yet).
    pub fn installed_providers(&self, fallback: ProviderKind) -> Vec<ProviderKind> {
        let found: Vec<ProviderKind> = ProviderKind::ALL.into_iter().filter(|k| self.providers.iter().any(|(pk, f)| pk == k && f.is_some())).collect();
        if found.is_empty() { vec![fallback] } else { found }
    }

    /// A row of "add this agent" buttons, one per installed CLI.
    pub fn add_agent_row<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let add = |k: ProviderKind| -> El<'a> {
            button(row![crate::popups::provider_mark(t, k), text(k.label()).size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press(Msg::Panel(PanelMsg::AddAgent(thread.id.clone(), k)))
                .padding([4, 9])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        };
        let agents = self.store.state.acp_agents.iter().map(|agent| -> El<'a> {
            button(row![crate::popups::provider_mark(t, ProviderKind::Acp), text(agent.name.clone()).size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                .on_press(Msg::Panel(PanelMsg::AddAcpAgent(thread.id.clone(), agent.id.clone())))
                .padding([4, 9])
                .flat(Some(t.accent), t.border, t.foreground, 8.0)
        });
        Row::with_children(self.installed_providers(thread.provider).into_iter().filter(|k| *k != ProviderKind::Acp).map(add).chain(agents)).spacing(6).wrap().into()
    }

    /// The tabs over a chat with several agents (or while one is being added): one per agent,
    /// in its colour, with what it is doing; a click shows that agent's timeline and composer.
    pub fn crew_strip<'a>(&'a self, t: Tokens, thread: &'a Thread) -> Option<El<'a>> {
        let crew = self.store.state.crew(&thread.id);
        if crew.len() < 2 && !self.adding_agent {
            return None;
        }
        let mut tabs = Row::new().spacing(4).align_y(Alignment::End);
        for (i, a) in crew.iter().enumerate() {
            let on = a.id == thread.id;
            let lane = crate::theme::lane(t, i);
            let running = self.running.contains_key(&a.id);
            let state: El<'a> = if running {
                icon("loader-circle", t.s(11.0), lane).into()
            } else {
                container(space().width(7).height(7)).style(move |_| surface(lane, Color::TRANSPARENT, 99.0)).into()
            };
            let mut body = row![
                state,
                crate::popups::model_mark(t, a.provider, a.model.as_deref()),
                text(agent_label(&crew, i)).size(t.s(12.0)).color(if on { t.foreground } else { t.muted_foreground }).wrapping(Wrapping::None),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if i > 0 && on && !running {
                body = body.push(
                    button(icon("x", t.s(11.0), t.muted_foreground))
                        .on_press(Msg::DeleteThread(a.id.clone()))
                        .padding(2)
                        .flat(None, t.error_surface, t.muted_foreground, 6.0),
                );
            }
            let tab = button(body).on_press_maybe((!on).then(|| Msg::PickAgent(a.id.clone()))).padding([5, 10]).flat(on.then_some(t.accent), t.accent, t.foreground, 8.0);
            // The agent's colour underlines its tab; brighter on the one shown.
            let ink = if on { lane } else { Color { a: 0.35, ..lane } };
            tabs = tabs.push(column![tab, container(space().height(2)).width(Length::Fill).style(move |_| surface(ink, Color::TRANSPARENT, 1.0))].spacing(3).width(Length::Shrink));
        }
        let plus = button(row![icon(if self.adding_agent { "x" } else { "plus" }, t.s(13.0), t.muted_foreground), text("Agent").size(t.s(12.0)).color(t.muted_foreground)].spacing(4).align_y(Alignment::Center))
            .on_press(Msg::ToggleAddAgent)
            .padding([5, 9])
            .flat(None, t.accent, t.muted_foreground, 8.0);
        tabs = tabs.push(column![plus, space().height(5)]);
        let mut col = column![container(tabs).width(Length::Fill)].spacing(8);
        if self.adding_agent {
            col = col.push(
                row![text("Add to this thread:").size(t.s(12.0)).color(t.muted_foreground), self.add_agent_row(t, thread)].spacing(10).align_y(Alignment::Center).wrap(),
            );
        }
        let rule = container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0));
        Some(column![container(col).padding(Padding { top: 6.0, right: 20.0, bottom: 6.0, left: 20.0 }), rule].into())
    }

    /// The composer's hint, naming the agent when the thread has several.
    pub fn composer_hint(&self, thread: &Thread) -> String {
        let crew = self.store.state.crew(&thread.id);
        match crew.iter().position(|a| a.id == thread.id) {
            Some(i) if crew.len() > 1 => format!("Message {}, the others keep their own chats", agent_label(&crew, i)),
            _ => "Ask for changes, send follow-ups, or attach images".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(provider: ProviderKind, model: Option<&str>) -> Thread {
        let mut t = Thread::new("t".into(), "p".into(), provider, String::new(), 0);
        t.model = model.map(str::to_owned);
        t
    }

    #[test]
    fn labels_number_repeated_models() {
        let (a, b, c) = (agent(ProviderKind::Claude, Some("claude-opus-5-5")), agent(ProviderKind::Codex, None), agent(ProviderKind::Claude, Some("claude-opus-5-5")));
        let crew = [&a, &b, &c];
        assert_eq!(agent_label(&crew, 0), "Claude Opus 5.5 1");
        assert_eq!(agent_label(&crew, 1), "Codex");
        assert_eq!(agent_label(&crew, 2), "Claude Opus 5.5 2");
        assert_eq!(agent_label(&crew[..2], 0), "Claude Opus 5.5");
    }
}
