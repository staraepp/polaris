//! The pet: the chosen mascot sitting on the composer's top edge, showing what the agent is doing
//! (thinking, reading, writing, done, out of usage), falling asleep when nothing happens and waking
//! when you type. Click the star to pet it; right-click for its menu. On a new thread it is the
//! hero above the question instead.

use crate::app::*;
use crate::bot::{Mood, Tone};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{column, container, row, space, stack};
use iced::{Alignment, Length, Padding};
use polaris_core::model::{Mascot, Message, Thread};

/// The width the chat column and the composer share.
const COLUMN: f32 = 730.0;

impl App {
    /// The mascot at `size` for a thread, in the state its turn is in.
    pub fn pet(&self, t: Tokens, thread: &Thread, running: bool, size: f32, key: u64) -> El<'_> {
        let calm = self.settings().calm;
        match self.settings().mascot {
            Mascot::Star => self.star_pet(Some(&thread.id), size, None),
            // His picture leaves room round him for hops and flies: a larger box looks the same size.
            Mascot::Frog => crate::frog_view::frog(self.frog_state(thread, running), size * 1.3, key, !calm, self.frog_gpu()),
            Mascot::Orbie => {
                let mood = if running { Mood::Working } else { Mood::Idle };
                crate::bot::Bot { shape: crate::bot::ORBIE_SHAPE, mood, tone: Tone::orbie(t.dark), live: !calm, seed: 0x0b1e, size }.into()
            }
        }
    }

    /// What the pet's word says: the running step, or that usage ran out.
    fn pet_word(&self, thread: &Thread, running: bool) -> Option<&'static str> {
        if running {
            let thinking = matches!(thread.messages.last(), Some(Message::Thinking { .. }));
            return Some(self.thread_orb(thread, thinking).1);
        }
        self.out_of_usage().then_some("Out of usage")
    }

    /// The composer with the pet sitting on its top edge, at the right, its word beside it.
    pub fn perched<'a>(&'a self, t: Tokens, thread: &'a Thread, running: bool, composer: El<'a>) -> El<'a> {
        if self.settings().mascot == Mascot::Star && !self.star_visible() {
            return composer;
        }
        let size = t.s(54.0);
        // How far the pet's feet go down onto the composer's edge.
        let sink = t.s(14.0);
        let mut seat = row![].spacing(8).align_y(Alignment::Center);
        // The word keeps its seat when there is none: the pet after it would otherwise start over
        // (and jump) each time a turn starts or ends.
        seat = seat.push(match self.pet_word(thread, running) {
            Some(word) => crate::anim::shimmer(text(word).size(t.s(13.0)), t.muted_foreground),
            None => space().into(),
        });
        seat = seat.push(self.pet(t, thread, running, size, 2));
        let layer = container(container(seat).width(Length::Fill).align_right(Length::Fill).padding(Padding { right: t.s(26.0), ..Padding::ZERO }))
            .max_width(COLUMN)
            .center_x(Length::Fill)
            .padding(Padding { left: 20.0, right: 20.0, ..Padding::ZERO });
        let lowered = column![space().height(size - sink), composer];
        let menu: El<'a> = if self.settings().mascot == Mascot::Star { container(self.star_menu(t)).width(Length::Fill).align_right(Length::Fill).max_width(COLUMN).into() } else { space().height(0).into() };
        column![container(menu).center_x(Length::Fill), stack![lowered, layer]].into()
    }

    /// The pet as the new-thread hero, larger, with its name under it for Frogurt.
    pub fn hero_pet<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let calm = self.settings().calm;
        match self.settings().mascot {
            Mascot::Star if !self.star_visible() => space().height(0).into(),
            Mascot::Star => column![self.star_pet(Some(&thread.id), t.s(120.0), None), self.star_menu(t)].spacing(6).align_x(Alignment::Center).into(),
            Mascot::Frog => crate::frog_view::framed(t, polaris_frog::State::Idle, t.s(150.0), 3, !calm, self.frog_gpu(), Some("Frogurt")),
            Mascot::Orbie => crate::bot::Bot { shape: crate::bot::ORBIE_SHAPE, mood: Mood::Idle, tone: Tone::orbie(t.dark), live: !calm, seed: 0x0b1e, size: t.s(96.0) }.into(),
        }
    }
}
