//! Usage for every agent in the composer pop-up and the dashboard tile.

use crate::app::*;
use crate::icons::icon;
use crate::popups::{ago_long, usage_bar};
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, row};
use iced::{Alignment, Color, Length};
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

    /// Claude, Codex, Antigravity and OpenCode, one section each; with `only`, just that agent's
    /// (the composer's pop-up shows the agent of the open thread).
    pub fn usage_sections(&self, t: Tokens, only: Option<polaris_core::model::ProviderKind>) -> El<'_> {
        use polaris_core::model::ProviderKind;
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

        let mut codex = column![self.heading(t, "Codex")].spacing(8);
        match &self.codex_limits {
            Some(Ok(w)) => codex = codex.push(self.windows(t, w)),
            Some(Err(e)) => codex = codex.push(note(e.clone(), t.muted_foreground)),
            None => codex = codex.push(note("Asking codex…".into(), t.muted_foreground)),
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
        match only {
            Some(ProviderKind::Claude) => claude.into(),
            Some(ProviderKind::Codex) => codex.into(),
            Some(ProviderKind::OpenCode) => oc.into(),
            Some(ProviderKind::Antigravity) => agy.into(),
            Some(p @ (ProviderKind::Cursor | ProviderKind::Grok | ProviderKind::Pi)) => column![self.heading(t, p.label()), note(format!("{} does not report its limits here.", p.label()), t.muted_foreground)].spacing(8).into(),
            Some(ProviderKind::Acp) => column![].into(),
            None => column![claude, codex, agy, oc].spacing(18).into(),
        }
    }

    /// How tall the dashboard's usage row has to be to show every limit.
    pub fn limit_height(&self, t: Tokens) -> f32 {
        let count = |w: &[Window]| if w.is_empty() { 0 } else { w.len() + 1 };
        let opencode = self.opencode.as_ref().and_then(|o| o.as_ref().ok());
        let rows = self.usage.as_ref().map_or(0, |u| count(&u.windows))
            + self.antigravity.as_ref().and_then(|a| a.as_ref().ok()).map_or(0, |w| count(w))
            + self.codex_limits.as_ref().and_then(|a| a.as_ref().ok()).map_or(0, |w| count(w))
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
        if let Some(Ok(w)) = &self.codex_limits {
            groups.push(("Codex", t.foreground, w));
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
}
