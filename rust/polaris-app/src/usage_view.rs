//! Usage for every agent (the composer pop-up, the dashboard tile and
//! Tools → Usage) and the Import page.

use crate::app::*;
use crate::icons::icon;
use crate::popups::{ago_long, usage_bar, usage_color};
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space};
use iced::{Alignment, Color, Length, Padding};
use polaris_core::discord::{fmt_cost, fmt_tokens};
use polaris_core::model::now_secs;
use polaris_core::usage::Window;

impl App {
    fn heading<'a>(&self, t: Tokens, name: &str) -> El<'a> {
        text(name.to_owned()).size(t.s(13.0)).into()
    }

    fn windows<'a>(&'a self, t: Tokens, list: &'a [Window]) -> El<'a> {
        list.iter().fold(Column::new().spacing(10), |c, w| c.push(usage_bar(t, w))).into()
    }

    /// Claude, Antigravity and OpenCode, one section each.
    pub fn usage_sections(&self, t: Tokens) -> El<'_> {
        let note = |s: String, c: Color| -> El<'_> { text(s).size(t.s(12.0)).color(c).into() };
        let claude_title = match self.usage.as_ref().and_then(|u| u.plan.as_deref()) {
            Some(p) => format!("Claude · {}", p.to_uppercase()),
            None => "Claude".to_owned(),
        };
        let mut claude = column![self.heading(t, &claude_title)].spacing(8);
        match &self.usage {
            Some(u) => claude = claude.push(self.windows(t, &u.windows)),
            None if self.usage_error.is_none() => claude = claude.push(note("Reading usage…".into(), t.muted_foreground)),
            None => {}
        }
        if let Some(e) = &self.usage_error {
            claude = claude.push(note(e.clone(), t.error));
        }

        let mut agy = column![self.heading(t, "Antigravity")].spacing(8);
        match &self.antigravity {
            Some(Ok(w)) => agy = agy.push(self.windows(t, w)),
            Some(Err(e)) => agy = agy.push(note(e.clone(), t.muted_foreground)),
            None => agy = agy.push(note("Asking agy…".into(), t.muted_foreground)),
        }

        let mut oc = column![self.heading(t, "OpenCode · last 30 days")].spacing(8);
        match &self.opencode {
            Some(Ok(u)) => {
                oc = oc.push(note(
                    format!("{} tokens · {} cached · {} · {} session(s)", fmt_tokens(u.tokens), fmt_tokens(u.cached), fmt_cost(u.cost), u.sessions),
                    t.foreground,
                ));
                for (model, steps, tokens) in u.models.iter().take(4) {
                    oc = oc.push(
                        row![
                            text(model.clone()).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                            text(format!("{} · {steps} steps", fmt_tokens(*tokens))).size(t.s(11.0)).color(t.muted_foreground),
                        ]
                        .spacing(8),
                    );
                }
                if !u.go.is_empty() {
                    oc = oc.push(self.windows(t, &u.go));
                }
            }
            Some(Err(e)) => oc = oc.push(note(e.clone(), t.muted_foreground)),
            None => oc = oc.push(note("Asking opencode…".into(), t.muted_foreground)),
        }
        column![claude, agy, oc].spacing(18).into()
    }

    /// How tall the dashboard's usage row has to be to show every limit.
    pub fn limit_height(&self, t: Tokens) -> f32 {
        let count = |w: &[Window]| if w.is_empty() { 0 } else { w.len() + 1 };
        let opencode = self.opencode.as_ref().and_then(|o| o.as_ref().ok());
        let rows = self.usage.as_ref().map_or(0, |u| count(&u.windows))
            + self.antigravity.as_ref().and_then(|a| a.as_ref().ok()).map_or(0, |w| count(w))
            + opencode.map_or(0, |u| count(&u.go) + 1);
        (110.0 + rows.max(1) as f32 * (t.s(11.0) * 1.35 + 6.0)).max(250.0)
    }

    /// One aligned grid of what is left, per agent (`UsageTile.tsx`).
    pub fn limit_grid(&self, t: Tokens) -> El<'_> {
        let claude = Color::from_rgb8(0xd9, 0x77, 0x57);
        let mut groups: Vec<(&str, Color, &[Window])> = vec![];
        if let Some(u) = &self.usage {
            groups.push(("Claude", claude, &u.windows));
        }
        if let Some(Ok(w)) = &self.antigravity {
            groups.push(("Antigravity", t.foreground, w));
        }
        if let Some(Ok(u)) = &self.opencode
            && !u.go.is_empty()
        {
            groups.push(("OpenCode", t.foreground, &u.go));
        }
        let mut col = Column::new().spacing(6);
        for (name, color, windows) in &groups {
            col = col.push(text((*name).to_owned()).size(t.s(11.0)).color(t.muted_foreground));
            for w in windows.iter() {
                let left = (100.0 - w.used).clamp(0.0, 100.0);
                let low = left < 20.0;
                let ink = if low { t.error } else { *color };
                col = col.push(
                    row![
                        text(w.label.clone()).size(t.s(11.0)).color(t.muted_foreground).width(t.s(136.0)).wrapping(Wrapping::None),
                        crate::dashboard::bar(t, left / 100.0, ink, 6.0),
                        container(text(format!("{left:.0}%")).size(t.s(11.0)).color(if low { t.error } else { t.foreground })).align_right(t.s(34.0)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
        }
        if let Some(Ok(u)) = &self.opencode {
            col = col.push(text(format!("OpenCode · {} tokens in 30 days", fmt_tokens(u.tokens))).size(t.s(11.0)).color(t.muted_foreground));
        }
        if groups.is_empty() {
            let why = self.usage_error.clone().unwrap_or_else(|| "Reading usage…".into());
            col = col.push(text(why).size(t.s(12.0)).color(t.muted_foreground));
        }
        col.into()
    }

    pub fn refresh_button<'a>(&'a self, t: Tokens) -> El<'a> {
        let busy = self.usage_loading || self.quota_pending > 0;
        button(
            row![
                icon("refresh-cw", t.s(13.0), t.muted_foreground),
                text(if busy { "Refreshing…" } else { "Refresh" }).size(t.s(12.0)).color(t.muted_foreground),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press_maybe((!busy).then_some(Msg::RefreshUsage))
        .padding([4, 10])
        .flat(Some(t.accent), t.border, t.muted_foreground, 8.0)
        .into()
    }

    pub fn updated_line(&self) -> String {
        match self.usage.as_ref().map(|u| now_secs().saturating_sub(u.fetched_at)) {
            Some(a) if a < 5 => "Updated just now".into(),
            Some(a) => format!("Claude updated {} ago", ago_long(a)),
            None => String::new(),
        }
    }

    pub fn usage_page(&self, t: Tokens) -> El<'_> {
        let card = container(self.usage_sections(t)).padding(18).width(Length::Fill).style(move |_| surface(t.card, t.border, 14.0));
        let worst = self.usage.iter().flat_map(|u| &u.windows).map(|w| w.used).fold(0.0f32, f32::max);
        let top = row![
            back(t),
            space::horizontal(),
            text(self.updated_line()).size(t.s(11.0)).color(if worst > 80.0 { usage_color(t, worst) } else { t.muted_foreground }),
            self.refresh_button(t)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        crate::hubs::page(t, "Usage", "How much of each agent's limits is left, and what OpenCode has used.", column![top, card].spacing(14).into())
    }

    pub fn import_page(&self, t: Tokens) -> El<'_> {
        let mut list = Column::new().spacing(8);
        for s in &self.sources {
            list = list.push(
                container(
                    row![
                        column![
                            text(s.label.clone()).size(t.s(13.0)),
                            text(s.path.display().to_string()).size(t.s(11.0)).color(t.muted_foreground),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        small(t, "Import", (!self.importing).then(|| Msg::Import(vec![s.clone()]))),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(Padding { top: 12.0, right: 14.0, bottom: 12.0, left: 14.0 })
                .width(Length::Fill)
                .style(move |_| surface(t.card, t.border, 12.0)),
            );
        }
        if self.sources.is_empty() {
            list = list.push(text("No other Polaris, T3 Code or OpenCode data was found. Choose a folder to look elsewhere.").size(t.s(13.0)).color(t.muted_foreground));
        }
        let actions = row![
            back(t),
            space::horizontal(),
            small(t, "Choose folder…", (!self.importing).then_some(Msg::ImportPick)),
            small(t, "Import all", (!self.importing && !self.sources.is_empty()).then(|| Msg::Import(self.sources.clone()))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let notice: El<'_> = match &self.notice {
            Some(n) => text(n.clone()).size(t.s(12.0)).color(t.muted_foreground).into(),
            None => space().into(),
        };
        crate::hubs::page(
            t,
            "Import",
            "Projects and threads from other Polaris instances, T3 Code and OpenCode. Sources are only read; importing again only adds what is new.",
            column![actions, notice, list].spacing(12).into(),
        )
    }
}

fn back<'a>(t: Tokens) -> El<'a> {
    button(text("← Tools").size(t.s(12.0))).on_press(Msg::GoTools).padding([4, 10]).flat(None, t.accent, t.muted_foreground, 8.0).into()
}

fn small<'a>(t: Tokens, label: &str, msg: Option<Msg>) -> El<'a> {
    button(text(label.to_owned()).size(t.s(12.0))).on_press_maybe(msg).padding([6, 12]).flat(Some(t.accent), t.border, t.foreground, 8.0).into()
}
