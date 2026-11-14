//! The composer's pickers: model (search, rail, favorites), reasoning level and access.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use iced::widget::{Column, button, column, container, mouse_area, row, space, stack, text_input};
use crate::uifont::text;
use iced::{Alignment, Background, Border, Color, Length, Padding, Shadow, Vector};
use polaris_core::catalog::{self, Access};
use polaris_core::model::*;

/// A composer pill: icon, label, chevron. Opens `kind`.
pub fn pill<'a>(t: Tokens, lead: El<'a>, label: String, kind: PopupKind, active: bool) -> El<'a> {
    let b = button(row![lead, text(label).size(t.s(13.0)), icon("chevron-down", t.s(12.0), t.muted_foreground)].spacing(6).align_y(Alignment::Center))
        .on_press(Msg::OpenPopup(kind))
        .padding([6, 10])
        .flat(active.then_some(t.accent), t.accent, t.foreground, 10.0);
    // The pop-up opens above this very button.
    crate::anim::probe(b, move |r| Msg::PillAt(kind, r))
}

pub fn provider_mark<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    match p {
        ProviderKind::Claude => text("✳").size(t.s(14.0)).color(Color::from_rgb8(0xd9, 0x77, 0x57)).into(),
        ProviderKind::Codex => text("◎").size(t.s(14.0)).color(t.foreground).into(),
        ProviderKind::OpenCode => text("▣").size(t.s(14.0)).color(t.foreground).into(),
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
        background: Some(Background::Color(popup_bg(t))),
        border: Border { color: crate::theme::edge(popup_bg(t), if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.1) } else { t.border }), width: 1.0, radius: 14.0.into() },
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
            PopupKind::Usage => (self.usage_popup(t, thread), 320.0),
        };
        let bg = popup_bg(t);
        let boxed = crate::anim::reveal(container(content).width(w).padding(6).style(popup_surface(t)), bg, 14.0);
        // Above the button that opened it: left edges line up, except the usage
        // button on the right, whose pop-up lines up with its right edge.
        let (left, bottom) = match self.pill_at.get(&popup.kind) {
            Some(r) => {
                let x = if popup.kind == PopupKind::Usage { r.x + r.width - w - 12.0 } else { r.x - 6.0 };
                (x, (self.window.height - r.y + 8.0).max(0.0))
            }
            None => (300.0, 140.0),
        };
        let left = left.clamp(8.0, (self.window.width - w - 20.0).max(8.0));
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
                .flat(on.then_some(t.accent), t.accent, t.foreground, 8.0),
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
                    .flat((cur == l.id).then_some(t.accent), t.accent, t.foreground, 8.0),
            );
        }
        col.into()
    }

    fn model_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let fav = &self.settings().favorites;
        let rail_btn = |ic: El<'a>, r: Rail| -> El<'a> {
            let on = self.rail == r;
            let locked = match r {
                Rail::Starred => false,
                Rail::Codex => !self.provider_available(ProviderKind::Codex),
                Rail::OpenCode => !self.provider_available(ProviderKind::OpenCode),
                Rail::Claude => !self.provider_available(ProviderKind::Claude),
            };
            let ic: El<'a> = if locked { row![ic, icon("lock", t.s(10.0), t.muted_foreground)].spacing(2).align_y(Alignment::Center).into() } else { ic };
            let b = button(container(ic).center_x(28).center_y(28))
                .on_press(Msg::SetRail(r))
                .padding(2)
                .flat(on.then_some(t.accent), t.accent, t.foreground, 8.0);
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
            rail_btn(provider_mark(t, ProviderKind::OpenCode), Rail::OpenCode),
            rail_btn(provider_mark(t, ProviderKind::Codex), Rail::Codex),
            rail_btn(provider_mark(t, ProviderKind::Claude), Rail::Claude),
        ]
        .spacing(6);

        let q = self.model_query.to_lowercase();
        let search = column![
            row![
                icon("search", t.s(14.0), t.muted_foreground),
                text_input("Search models…", &self.model_query).font(crate::uifont::current())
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
        for (i, m) in catalog::models().into_iter().enumerate() {
            let in_rail = match self.rail {
                Rail::Starred => fav.iter().any(|f| f == m.id),
                Rail::Codex => m.provider == ProviderKind::Codex,
                Rail::OpenCode => m.provider == ProviderKind::OpenCode,
                Rail::Claude => m.provider == ProviderKind::Claude,
            };
            let hit = if q.is_empty() { in_rail } else { m.name.to_lowercase().contains(&q) };
            if !hit {
                continue;
            }
            any = true;
            let locked = !self.provider_available(m.provider);
            let selected = thread.model.as_deref() == Some(m.id) || (thread.model.is_none() && catalog::default_model(thread.provider).id == m.id && m.provider == thread.provider);
            let starred = fav.iter().any(|f| f == m.id);
            let main = button(
                row![
                    column![
                        text(m.name).size(t.s(13.0)).color(if locked { t.muted_foreground } else { t.foreground }),
                        row![provider_mark(t, m.provider), text(if locked { format!("{} not found on this PC", m.provider.label()) } else { m.provider.label().split(' ').next().unwrap_or("").to_owned() }).size(t.s(11.0)).color(t.muted_foreground)].spacing(4).align_y(Alignment::Center),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    if locked {
                        container(icon("lock", t.s(13.0), t.muted_foreground))
                    } else if i < 9 {
                        container(text(format!("Ctrl+{}", i + 1)).size(t.s(11.0)).color(t.muted_foreground)).padding([2, 6]).style(move |_| surface(t.accent, t.border, 6.0))
                    } else {
                        container(space())
                    },
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .on_press_maybe((!locked).then(|| Msg::PickModel(m.id.to_owned())))
            .width(Length::Fill)
            .padding([7, 10])
            .flat(selected.then_some(t.accent), t.accent, t.foreground, 8.0);
            let star = button(icon("star", t.s(14.0), if starred { t.warning } else { t.muted_foreground }))
                .on_press(Msg::ToggleFavorite(m.id.to_owned()))
                .padding(6)
                .flat(None, t.accent, t.muted_foreground, 6.0);
            list = list.push(row![main, star].align_y(Alignment::Center));
        }
        if !any {
            list = list.push(container(text(if self.rail == Rail::Starred && q.is_empty() { "Star a model to pin it here." } else { "No models match." }).size(t.s(12.0)).color(t.muted_foreground)).padding(12));
        }
        row![container(rail).padding([8, 2]), column![search, container(smooth(t, list, key_of(&self.rail), false)).height(250)].spacing(8).width(Length::Fill)].spacing(8).into()
    }

    /// Claude subscription usage: bars for the session and weekly limits and a refresh button.
    fn usage_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let refresh = button(
            row![
                icon("refresh-cw", t.s(13.0), t.muted_foreground),
                text(if self.usage_loading { "Refreshing…" } else { "Refresh" }).size(t.s(12.0)).color(t.muted_foreground),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press_maybe((!self.usage_loading).then_some(Msg::RefreshUsage))
        .padding([4, 10])
        .flat(Some(t.accent), t.border, t.muted_foreground, 8.0);
        let title = match self.usage.as_ref().and_then(|u| u.plan.as_deref()) {
            Some(plan) => format!("Claude usage · {}", plan.to_uppercase()),
            None => "Claude usage".to_owned(),
        };
        let mut col = Column::new().spacing(12).padding([8, 10]);
        col = col.push(row![text(title).size(t.s(13.0)), space::horizontal(), refresh].align_y(Alignment::Center));
        match (&self.usage, &self.usage_error) {
            (Some(u), _) => {
                for w in &u.windows {
                    col = col.push(usage_bar(t, w));
                }
                let age = now_secs().saturating_sub(u.fetched_at);
                col = col.push(
                    text(if age < 5 { "Updated just now".to_owned() } else { format!("Updated {} ago", ago_long(age)) })
                        .size(t.s(11.0))
                        .color(t.muted_foreground),
                );
            }
            (None, None) => col = col.push(text("Reading usage…").size(t.s(12.0)).color(t.muted_foreground)),
            (None, Some(_)) => {}
        }
        if let Some(e) = &self.usage_error {
            col = col.push(text(e.clone()).size(t.s(12.0)).color(t.error));
        }
        if thread.provider != ProviderKind::Claude {
            col = col.push(text("Usage is not shown for this provider yet.").size(t.s(11.0)).color(t.muted_foreground));
        }
        col.into()
    }
}

/// "5 min", "2 h 14 min", "3 d 4 h".
pub fn ago_long(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min", secs / 60),
        3600..=86_399 => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
        _ => format!("{} d {} h", secs / 86_400, secs % 86_400 / 3600),
    }
}

/// How full the bar is for `used` percent: green, then amber, then red.
pub fn usage_color(t: Tokens, used: f32) -> Color {
    if used >= 95.0 {
        t.error
    } else if used >= 80.0 {
        t.warning
    } else {
        t.primary_text
    }
}

fn usage_bar<'a>(t: Tokens, w: &polaris_core::usage::Window) -> El<'a> {
    let left = (100.0 - w.used).max(0.0);
    let color = usage_color(t, w.used);
    let filled = (w.used.round() as u16).min(100);
    let track = container(
        row![
            container(space()).width(Length::FillPortion(filled.max(1))).height(6).style(move |_| surface(color, Color::TRANSPARENT, 3.0)),
            space().width(Length::FillPortion(100 - filled.min(99))),
        ],
    )
    .width(Length::Fill)
    .style(move |_| surface(if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.08) } else { t.accent }, Color::TRANSPARENT, 3.0));
    let reset = match w.resets_at {
        Some(at) if at > now_secs() => format!("resets in {}", ago_long(at - now_secs())),
        Some(_) => "reset".to_owned(),
        None => String::new(),
    };
    column![
        row![
            text(w.label.clone()).size(t.s(12.0)),
            space::horizontal(),
            text(format!("{left:.0}% left")).size(t.s(12.0)).color(color),
        ],
        // The bar shows what is used, so it fills up as the limit gets close.
        crate::anim::reveal(track, popup_bg(t), 3.0).rise(0.0).duration(0.35),
        text(format!("{:.0}% used{}{}", w.used, if reset.is_empty() { "" } else { " · " }, reset)).size(t.s(11.0)).color(t.muted_foreground),
    ]
    .spacing(5)
    .into()
}
