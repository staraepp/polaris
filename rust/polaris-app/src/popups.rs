//! The composer's pickers: model (search, rail, favorites), reasoning level and access.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
const CONTENT_WIDTH: f32 = 730.0;
use iced::widget::{Column, button, column, container, mouse_area, row, space, stack, text, text_input};
use iced::{Alignment, Background, Border, Color, Length, Padding, Shadow, Vector};
use polaris_core::catalog::{self, Access};
use polaris_core::model::*;

/// A composer pill: icon, label, chevron. Opens `kind`.
pub fn pill<'a>(t: Tokens, lead: El<'a>, label: String, kind: PopupKind, active: bool) -> El<'a> {
    button(row![lead, text(label).size(t.s(13.0)), icon("chevron-down", t.s(12.0), t.muted_foreground)].spacing(6).align_y(Alignment::Center))
        .on_press(Msg::OpenPopup(kind))
        .padding([6, 10])
        .style(flat_button(active.then_some(t.accent), t.accent, t.foreground, 10.0))
        .into()
}

pub fn provider_mark<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    match p {
        ProviderKind::Claude => text("✳").size(t.s(14.0)).color(Color::from_rgb8(0xd9, 0x77, 0x57)).into(),
        ProviderKind::Codex => text("◎").size(t.s(14.0)).color(t.foreground).into(),
    }
}

fn access_icon(a: Access) -> &'static str {
    match a {
        Access::Supervised => "lock",
        Access::AutoEdits => "pencil",
        Access::Auto => "sparkles",
        Access::Full => "lock-open",
    }
}

pub fn access_icon_name(a: Access) -> &'static str {
    access_icon(a)
}

fn popup_surface(t: Tokens) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(if t.dark { Color::from_rgb8(0x16, 0x16, 0x16) } else { Color::WHITE })),
        border: Border { color: if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.1) } else { t.border }, width: 1.0, radius: 14.0.into() },
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.35), offset: Vector::new(0.0, 10.0), blur_radius: 28.0 },
        ..Default::default()
    }
}

impl App {
    pub fn popup_overlay<'a>(&'a self, t: Tokens, popup: &'a Popup) -> El<'a> {
        let Some(thread) = self.active_thread.as_deref().and_then(|id| self.thread(id)) else {
            return space().into();
        };
        let (content, w): (El<'a>, f32) = match popup.kind {
            PopupKind::Access => (self.access_popup(t, thread), 340.0),
            PopupKind::Effort => (self.effort_popup(t, thread), 270.0),
            PopupKind::Model => (self.model_popup(t, thread), 430.0),
        };
        let bg = if t.dark { Color::from_rgb8(0x16, 0x16, 0x16) } else { Color::WHITE };
        let boxed = crate::anim::reveal(container(content).width(w).padding(6).style(popup_surface(t)), bg, 14.0);
        // Always the same place: just above the composer's left edge.
        let main_w = (self.window.width - 286.0 - 8.0).max(200.0);
        let card_w = CONTENT_WIDTH.min(main_w - 40.0);
        let left = 286.0 + (main_w - card_w) / 2.0 + 6.0;
        let lines = self.editor.line_count().max(1) as f32;
        let card_h = 28.0 + (lines * 21.0 + 6.0).clamp(48.0, 220.0) + 10.0 + 38.0;
        let bottom = 8.0 + 20.0 + card_h + 8.0;
        stack![
            mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::ClosePopup).on_right_press(Msg::ClosePopup),
            container(boxed)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_bottom(Length::Fill)
                .padding(Padding { top: 0.0, left, right: 0.0, bottom })
        ]
        .into()
    }

    fn access_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let mut col = Column::new().spacing(2);
        for a in Access::ALL {
            let on = thread.access == a;
            col = col.push(
                button(
                    row![
                        icon(access_icon(a), t.s(14.0), t.muted_foreground),
                        column![text(a.label()).size(t.s(13.0)), text(a.hint()).size(t.s(11.0)).color(t.muted_foreground)].spacing(2),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Start),
                )
                .on_press(Msg::PickAccess(a))
                .width(Length::Fill)
                .padding([8, 10])
                .style(flat_button(on.then_some(t.accent), t.accent, t.foreground, 8.0)),
            );
        }
        col.into()
    }

    fn effort_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let cur = thread.effort.as_deref().unwrap_or(catalog::DEFAULT_LEVEL);
        let mut col = Column::new().spacing(1);
        col = col.push(container(text("Reasoning").size(t.s(11.0)).color(t.muted_foreground)).padding([6, 10]));
        for l in catalog::LEVELS {
            let mut c = column![text(l.label).size(t.s(13.0))].spacing(2);
            if !l.hint.is_empty() {
                c = c.push(text(l.hint).size(t.s(11.0)).color(t.muted_foreground));
            }
            col = col.push(
                button(c)
                    .on_press(Msg::PickLevel(l.id.to_owned()))
                    .width(Length::Fill)
                    .padding([7, 10])
                    .style(flat_button((cur == l.id).then_some(t.accent), t.accent, t.foreground, 8.0)),
            );
        }
        col.into()
    }

    fn model_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let fav = &self.settings().favorites;
        let rail_btn = |ic: El<'a>, r: Rail| -> El<'a> {
            let on = self.rail == r;
            let b = button(container(ic).center_x(28).center_y(28))
                .on_press(Msg::SetRail(r))
                .padding(2)
                .style(flat_button(on.then_some(t.accent), t.accent, t.foreground, 8.0));
            row![
                container(space().width(2).height(18)).style(move |_| surface(if on { t.primary } else { Color::TRANSPARENT }, Color::TRANSPARENT, 2.0)),
                b
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .into()
        };
        let rail = column![
            rail_btn(icon("star", t.s(15.0), t.foreground).into(), Rail::Starred),
            rail_btn(provider_mark(t, ProviderKind::Codex), Rail::Codex),
            rail_btn(provider_mark(t, ProviderKind::Claude), Rail::Claude),
        ]
        .spacing(6);

        let q = self.model_query.to_lowercase();
        let search = column![
            row![
                icon("search", t.s(14.0), t.muted_foreground),
                text_input("Search models…", &self.model_query)
                    .on_input(Msg::ModelQuery)
                    .size(t.s(13.0))
                    .padding(0)
                    .style(move |_, _| iced::widget::text_input::Style {
                        background: Background::Color(Color::TRANSPARENT),
                        border: Border::default(),
                        icon: t.muted_foreground,
                        placeholder: t.muted_foreground,
                        value: t.foreground,
                        selection: t.primary_subtle,
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .padding([4, 6]),
            container(space().height(1)).width(Length::Fill).style(move |_| surface(t.primary, Color::TRANSPARENT, 0.0)),
        ]
        .spacing(4);

        let mut list = Column::new().spacing(2);
        let mut any = false;
        for (i, m) in catalog::MODELS.iter().enumerate() {
            let in_rail = match self.rail {
                Rail::Starred => fav.iter().any(|f| f == m.id),
                Rail::Codex => m.provider == ProviderKind::Codex,
                Rail::Claude => m.provider == ProviderKind::Claude,
            };
            let hit = if q.is_empty() { in_rail } else { m.name.to_lowercase().contains(&q) };
            if !hit {
                continue;
            }
            any = true;
            let selected = thread.model.as_deref() == Some(m.id) || (thread.model.is_none() && catalog::default_model(thread.provider).id == m.id && m.provider == thread.provider);
            let starred = fav.iter().any(|f| f == m.id);
            let main = button(
                row![
                    column![
                        text(m.name).size(t.s(13.0)),
                        row![provider_mark(t, m.provider), text(m.provider.label().split(' ').next().unwrap_or("")).size(t.s(11.0)).color(t.muted_foreground)].spacing(4).align_y(Alignment::Center),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    if i < 9 {
                        container(text(format!("Ctrl+{}", i + 1)).size(t.s(11.0)).color(t.muted_foreground)).padding([2, 6]).style(move |_| surface(t.accent, t.border, 6.0))
                    } else {
                        container(space())
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .on_press(Msg::PickModel(m.id.to_owned()))
            .width(Length::Fill)
            .padding([7, 10])
            .style(flat_button(selected.then_some(t.accent), t.accent, t.foreground, 8.0));
            let star = button(icon("star", t.s(14.0), if starred { t.warning } else { t.muted_foreground }))
                .on_press(Msg::ToggleFavorite(m.id.to_owned()))
                .padding(6)
                .style(flat_button(None, t.accent, t.muted_foreground, 6.0));
            list = list.push(row![main, star].align_y(Alignment::Center));
        }
        if !any {
            list = list.push(container(text(if self.rail == Rail::Starred && q.is_empty() { "Star a model to pin it here." } else { "No models match." }).size(t.s(12.0)).color(t.muted_foreground)).padding(12));
        }
        row![container(rail).padding([8, 2]), column![search, container(smooth(t, list, key_of(&self.rail), false)).height(250)].spacing(8).width(Length::Fill)].spacing(8).into()
    }
}
