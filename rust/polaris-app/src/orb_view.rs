//! Which orb the timeline shows, and Settings → Appearance → Activity orb, where each state's look is picked.

use crate::app::*;
use crate::orb::{Look, Orb, State};
use crate::settings_view::{card, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{button, canvas, column, container, row};
use iced::{Alignment, Color, Length};
use polaris_core::model::Thread;

/// The state an agent's current step puts the orb in, and the word beside it.
pub fn state_of(live: Option<&Live>, thinking: bool) -> (State, &'static str) {
    if thinking {
        return (State::Reasoning, "Thinking");
    }
    let tool = live.and_then(|l| l.tool.as_deref()).unwrap_or_default().to_ascii_lowercase();
    match tool.as_str() {
        t if t.contains("web") => (State::Searching, "Searching the web"),
        "task" | "agent" | "subagent" => (State::Background, "Running background tasks"),
        t if t.contains("compact") => (State::Compacting, "Compacting context"),
        _ => (State::Working, "Working"),
    }
}

impl App {
    /// The look picked for a state in Settings: its variant, `default` unless changed.
    pub fn orb_look(&self, state: State) -> Look {
        let picked = self.settings().orb_looks.iter().find(|(s, _)| s == state.id()).map_or("default", |(_, v)| v.as_str());
        Look::of(state, picked)
    }

    pub fn thread_orb(&self, thread: &Thread, thinking: bool) -> (Look, &'static str) {
        let (state, word) = state_of(self.live.get(&thread.id), thinking);
        (self.orb_look(state), word)
    }

    pub fn set_orb(&mut self, state: &str, variant: &str) {
        let Some(s) = State::from_id(state).filter(|s| s.variants().contains(&variant)) else { return };
        let looks = &mut self.store.state.settings.orb_looks;
        looks.retain(|(k, _)| k != s.id());
        if variant != "default" {
            looks.push((s.id().to_owned(), variant.to_owned()));
        }
        self.persist();
    }

    /// One tile per look, grouped by state; the picked look of each state is outlined.
    pub fn s_orbs(&self, t: Tokens) -> El<'_> {
        let mut rows: Vec<El<'_>> = vec![container(
            text("What the activity orb looks like for each thing an agent does. Pick a look per state; it shows beside “Working” and “Thinking” while a turn runs. Calm mode turns it off.")
                .size(t.s(12.0))
                .color(t.muted_foreground),
        )
        .padding([14, 16])
        .into()];
        for state in State::ALL {
            let current = self.orb_look(state);
            let mut tiles = row![].spacing(8).align_y(Alignment::Center);
            for variant in state.variants() {
                let look = Look::of(state, variant);
                let on = look == current;
                let preview = canvas(Orb { look, color: t.foreground, speed: 1.0 }).width(t.s(28.0)).height(t.s(28.0));
                let tile = button(
                    column![preview, text(if *variant == "default" { "Default" } else { variant }).size(t.s(11.0)).color(if on { t.foreground } else { t.muted_foreground })]
                        .spacing(4)
                        .align_x(Alignment::Center),
                )
                .on_press(Msg::SetOrb(state.id().to_owned(), (*variant).to_owned()))
                .padding([8, 12])
                .flat(on.then_some(t.accent), t.accent, t.foreground, 10.0);
                tiles = tiles.push(container(tile).style(move |_| surface(Color::TRANSPARENT, if on { t.primary } else { Color::TRANSPARENT }, 10.0)));
            }
            rows.push(
                container(row![text(state.label()).size(t.s(13.0)).width(Length::Fixed(t.s(210.0))), tiles].spacing(12).align_y(Alignment::Center)).padding([8, 16]).into(),
            );
        }
        rows.push(container(small_button(t, "Reset to defaults", Msg::SetOrb("reset".into(), String::new()), false)).padding([8, 16]).into());
        card(t, Some("Activity orb"), rows)
    }
}
