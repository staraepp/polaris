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
    let b = button(row![lead, text(label).size(t.s(13.0)).wrapping(crate::uifont::Wrapping::None), icon("chevron-down", t.s(12.0), t.muted_foreground)].spacing(6).align_y(Alignment::Center))
        .on_press(Msg::OpenPopup(kind))
        .padding([6, 10])
        .flat(active.then_some(t.accent), t.accent, t.foreground, 10.0);
    // The pop-up opens above this very button.
    crate::anim::probe(b, move |r| Msg::PillAt(kind, r))
}

pub fn provider_mark<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    crate::icons::provider_logo(crate::pages::logo_id(p), t.s(15.0), t)
}

/// A model's logo: its maker's for OpenCode models (Gemini, DeepSeek, ...), else the agent's.
pub fn model_mark<'a>(t: Tokens, p: ProviderKind, model: Option<&str>) -> El<'a> {
    if p == ProviderKind::OpenCode
        && let Some(el) = model.and_then(catalog::model_logo).and_then(|l| crate::icons::model_logo(l, t.s(15.0), t))
    {
        return el;
    }
    provider_mark(t, p)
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
            PopupKind::DraftProject => {
                let mut list = Column::new().spacing(2);
                for p in self.store.state.projects.iter().filter(|p| !p.hidden && !p.computer) {
                    let selected = p.id == thread.project_id;
                    let path = if p.remote.is_some() { self.location(p) } else { p.path.display().to_string() };
                    let label = column![
                        text(ellipsize(&p.name, 31)).size(t.s(14.0)),
                        text(ellipsize(&path, 42)).size(t.s(11.0)).color(t.muted_foreground)
                    ].spacing(2).width(Length::Fill);
                    let line = row![icon("folder", t.s(16.0), t.muted_foreground), label]
                        .push(selected.then(|| icon("check", t.s(15.0), t.primary_text)))
                        .spacing(10).align_y(Alignment::Center);
                    list = list.push(button(line).on_press(Msg::DraftProject(p.id.clone()))
                        .padding([7, 10]).width(Length::Fill).flat(selected.then_some(t.accent), t.row_hover, t.foreground, 8.0));
                }
                let add = button(row![icon("folder-plus", t.s(15.0), t.muted_foreground), text("Add project").size(t.s(13.0))].spacing(10).align_y(Alignment::Center))
                    .on_press(Msg::TogglePathInput).width(Length::Fill).padding([8,10]).flat(None, t.accent, t.foreground, 8.0);
                (column![iced::widget::scrollable(list).height(Length::Shrink), add].spacing(4).into(), 320.0)
            }
            PopupKind::Access => (self.access_popup(t, thread), 340.0),
            PopupKind::Usage => (self.usage_popup(t, thread), 340.0),
            // One click shows both: the model list, and the reasoning bar under it.
            PopupKind::Tune => {
                let rule = container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0));
                (column![self.model_popup(t, thread, self.model_list_height()), rule, self.tune_popup(t, thread)].spacing(8).into(), 430.0)
            }
        };
        if popup.kind == PopupKind::DraftProject {
            let r = self.pill_at.get(&popup.kind).copied().unwrap_or_default();
            let left = (r.x + (r.width - w) / 2.0).clamp(8.0, (self.window.width - w - 8.0).max(8.0));
            let top = r.y + r.height + 6.0;
            let menu = container(content).width(w).max_height((self.window.height - top - 12.0).clamp(80.0, 320.0)).padding(6).style(popup_surface(t));
            return stack![
                mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::ClosePopup),
                container(solid(menu)).padding(Padding { top, left, ..Padding::ZERO })
            ].into();
        }
        let bg = popup_bg(t);
        let r = self.pill_at.get(&popup.kind).copied();
        let below = r.is_some_and(|r| opens_below(r, self.window.height, popup_height(popup.kind)));
        // Grows away from the button: up when above it, down when below.
        let boxed = crate::anim::reveal(solid(container(content).width(w).padding(6).style(popup_surface(t))), bg, 14.0).rise(if below { -8.0 } else { 8.0 });
        // Next to the button that opened it: left edges line up, except the usage
        // button on the right, whose pop-up lines up with its right edge.
        let left = match r {
            Some(r) if popup.kind == PopupKind::Usage => r.x + r.width - w - 12.0,
            Some(r) => r.x - 6.0,
            None => 300.0,
        };
        let left = left.clamp(8.0, (self.window.width - w - 20.0).max(8.0));
        let place = container(boxed).width(Length::Fill).height(Length::Fill);
        let place = match r {
            Some(r) if below => place.padding(Padding { top: r.y + r.height + 8.0, left, right: 0.0, bottom: 0.0 }),
            Some(r) => place.align_bottom(Length::Fill).padding(Padding { top: 0.0, left, right: 0.0, bottom: (self.window.height - r.y + 8.0).max(0.0) }),
            None => place.align_bottom(Length::Fill).padding(Padding { top: 0.0, left, right: 0.0, bottom: 140.0 }),
        };
        stack![
            mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::ClosePopup).on_right_press(Msg::ClosePopup),
            place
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

    /// The model list's height: 250 px, less when the window is short, so the
    /// picker and the reasoning bar fit on the roomier side of the composer.
    fn model_list_height(&self) -> f32 {
        let room = match self.pill_at.get(&PopupKind::Tune) {
            Some(r) => r.y.max(self.window.height - r.y - r.height),
            None => self.window.height,
        };
        (room - (popup_height(PopupKind::Tune) - MODEL_LIST_H) - 16.0).clamp(110.0, MODEL_LIST_H)
    }

    fn model_popup<'a>(&'a self, t: Tokens, thread: &'a Thread, list_h: f32) -> El<'a> {
        let fav = &self.settings().favorites;
        let rail_btn = |ic: El<'a>, r: Rail| -> El<'a> {
            let on = self.rail == r;
            let locked = match r {
                Rail::Starred => false,
                Rail::Codex => !self.provider_available(ProviderKind::Codex),
                Rail::OpenCode => !self.provider_available(ProviderKind::OpenCode),
                Rail::Claude => !self.provider_available(ProviderKind::Claude),
                Rail::Antigravity => !self.provider_available(ProviderKind::Antigravity),
                Rail::Acp => !self.provider_available(ProviderKind::Acp),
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
            rail_btn(provider_mark(t, ProviderKind::Antigravity), Rail::Antigravity),
            rail_btn(provider_mark(t, ProviderKind::Acp), Rail::Acp),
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
        // Starred models are pinned to the top of every list; `i` stays the Ctrl+N shortcut.
        let mut all: Vec<_> = catalog::models().into_iter().enumerate().collect();
        all.sort_by_key(|(_, m)| !fav.iter().any(|f| f == m.id));
        for (i, m) in all {
            let in_rail = match self.rail {
                Rail::Starred => fav.iter().any(|f| f == m.id),
                Rail::Codex => m.provider == ProviderKind::Codex,
                Rail::OpenCode => m.provider == ProviderKind::OpenCode,
                Rail::Claude => m.provider == ProviderKind::Claude,
                Rail::Antigravity => m.provider == ProviderKind::Antigravity,
                Rail::Acp => m.provider == ProviderKind::Acp,
            };
            let hit = if q.is_empty() { in_rail } else { m.name.to_lowercase().contains(&q) };
            if !hit {
                continue;
            }
            any = true;
            let locked = !self.provider_available(m.provider);
            let selected = thread.model.as_deref() == Some(m.id)
                || (thread.model.is_none() && m.provider == thread.provider && (catalog::default_model(thread.provider).id == m.id || catalog::codex_default_id() == Some(m.id)));
            let starred = fav.iter().any(|f| f == m.id);
            let main = button(
                row![
                    column![
                        text(m.name).size(t.s(13.0)).color(if locked { t.muted_foreground } else { t.foreground }),
                        row![model_mark(t, m.provider, Some(m.id)), text(if locked { format!("{} is not installed: set it up", m.provider.label()) } else { m.provider.label().split(' ').next().unwrap_or("").to_owned() }).size(t.s(11.0)).color(t.muted_foreground)].spacing(4).align_y(Alignment::Center),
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
            // A model whose agent is missing leads to where it can be installed.
            .on_press(if locked { Msg::GoSection(Section::Providers) } else { Msg::PickModel(m.id.to_owned()) })
            .width(Length::Fill)
            .padding([7, 10])
            .flat(selected.then_some(t.accent), t.accent, t.foreground, 8.0);
            let star = button(if starred { crate::icons::icon_filled("star", t.s(14.0), t.warning) } else { icon("star", t.s(14.0), t.muted_foreground) })
                .on_press(Msg::ToggleFavorite(m.id.to_owned()))
                .padding(6)
                .flat(None, t.accent, t.muted_foreground, 6.0);
            list = list.push(row![main, star].align_y(Alignment::Center));
        }
        if !any {
            list = list.push(container(text(if self.rail == Rail::Starred && q.is_empty() { "Star a model to pin it here." } else { "No models match." }).size(t.s(12.0)).color(t.muted_foreground)).padding(12));
        }
        row![container(rail).padding([8, 2]), column![search, container(smooth(t, list, key_of(&self.rail), false)).height(list_h)].spacing(8).width(Length::Fill)].spacing(8).into()
    }

    /// The usage of the open thread's agent and a refresh button.
    fn usage_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let top = row![text("Usage").size(t.s(13.0)), space::horizontal(), self.refresh_button(t)].align_y(Alignment::Center);
        let body = container(smooth(t, self.usage_sections(t, Some(thread.provider)), 17, false)).height(Length::Fixed((self.window.height - 220.0).clamp(180.0, 440.0)));
        let updated = if thread.provider == ProviderKind::Claude { self.updated_line() } else { String::new() };
        column![top, body, text(updated).size(t.s(11.0)).color(t.muted_foreground)].spacing(12).padding([8, 10]).into()
    }
}

/// The model list's full height in the composer's picker.
const MODEL_LIST_H: f32 = 250.0;

/// About how tall a pop-up is, to choose the side of its button it opens on.
fn popup_height(kind: PopupKind) -> f32 {
    match kind {
        // Search, list, rule and the reasoning bar with its labels.
        PopupKind::Tune => MODEL_LIST_H + 190.0,
        PopupKind::Access => 260.0,
        PopupKind::Usage => 300.0,
        PopupKind::DraftProject => 0.0,
    }
}

/// Pop-ups open above their button; below only when it does not fit above
/// and there is more room below (a new thread's composer near the top).
fn opens_below(button: iced::Rectangle, window_h: f32, height: f32) -> bool {
    let above = button.y - 8.0;
    let under = window_h - button.y - button.height - 8.0;
    above < height && under > above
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

pub fn usage_bar<'a>(t: Tokens, w: &polaris_core::usage::Window) -> El<'a> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_opens_below_only_when_it_cannot_fit_above() {
        let h = popup_height(PopupKind::Tune);
        // A chat's composer at the bottom: above.
        assert!(!opens_below(iced::Rectangle::new(iced::Point::new(60.0, 800.0), iced::Size::new(200.0, 34.0)), 900.0, h));
        // A new thread's composer near the top of a short window: below.
        assert!(opens_below(iced::Rectangle::new(iced::Point::new(60.0, 190.0), iced::Size::new(200.0, 34.0)), 660.0, h));
        // Too little room either way: the roomier side.
        assert!(!opens_below(iced::Rectangle::new(iced::Point::new(60.0, 300.0), iced::Size::new(200.0, 34.0)), 500.0, h));
    }
}
