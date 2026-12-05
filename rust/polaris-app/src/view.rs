//! Drawing. Colors come from `Tokens` (copied from the web UI's CSS tokens).
//! Layout follows the Electron app: gradient sidebar header, thread cards,
//! centered chat column, floating composer card, floating project panel.

use crate::app::*;
use crate::beam::Beam;
use crate::bot::{Bot, Mood, Tone};
use crate::orbs::Orb;
use crate::fx;
use crate::icons::icon;
use crate::theme::{Tokens, oklch};
use iced::widget::{
    Column, button, canvas, column, container, markdown, mouse_area, pick_list, row, space, stack,
    text_editor, text_input,
};
use crate::uifont::{Wrapping, text};
use iced::{Alignment, Background, Border, Color, Element, Font, Gradient, Length, Padding, Shadow, Vector};
use polaris_core::model::*;

pub const SIDEBAR_WIDTH: f32 = 270.0;
const CONTENT_WIDTH: f32 = 730.0;

pub type El<'a> = Element<'a, Msg>;

pub fn surface(bg: Color, border: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border { color: crate::theme::edge(bg, border), width: if border.a > 0.0 { 1.0 } else { 0.0 }, radius: radius.into() },
        ..Default::default()
    }
}

/// Popups, menus and pickers sit on this surface.
pub fn popup_bg(t: Tokens) -> Color {
    if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE }
}

/// A flat button whose hover background fades in and out (`anim::Hover`)
/// instead of snapping, like the web app's `transition-colors`.
pub trait Flat<'a> {
    fn flat(self, bg: Option<Color>, hover: Color, fg: Color, radius: f32) -> El<'a>;
}

impl<'a> Flat<'a> for iced::widget::Button<'a, Msg> {
    fn flat(self, bg: Option<Color>, hover: Color, fg: Color, radius: f32) -> El<'a> {
        let b = self.style(move |_, status| button::Style {
            background: match (status, bg) {
                // A press darkens a little on top of the hover.
                (button::Status::Pressed, Some(b)) => Some(Background::Color(crate::theme::edge(b, Color { a: hover.a * 0.6, ..hover }))),
                (button::Status::Pressed, None) => Some(Background::Color(Color { a: hover.a * 0.6, ..hover })),
                (_, Some(b)) => Some(Background::Color(b)),
                _ => None,
            },
            text_color: fg,
            border: Border { radius: radius.into(), ..Default::default() },
            snap: false,
            ..button::Style::default()
        });
        crate::anim::hover(b, hover, radius).into()
    }
}

pub fn input_style(t: Tokens, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(t.sidebar_control),
        border: Border { color: crate::theme::edge(t.sidebar_control, if focused { t.primary } else { t.input }), width: 1.0, radius: 8.0.into() },
        icon: t.muted_foreground,
        placeholder: t.muted_foreground,
        value: t.foreground,
        selection: t.primary_subtle,
    }
}

pub fn ghost_pick<'a, T, L, V>(
    t: Tokens,
    options: L,
    selected: Option<V>,
    on: impl Fn(T) -> Msg + 'a,
) -> pick_list::PickList<'a, T, L, V, Msg>
where
    T: ToString + PartialEq + Clone + 'a,
    L: std::borrow::Borrow<[T]> + 'a,
    V: std::borrow::Borrow<T> + 'a,
{
    pick_list(options, selected, on)
        .font(crate::uifont::current())
        .text_size(t.s(13.0))
        .padding([5, 8])
        .style(move |_, status| pick_list::Style {
            text_color: t.foreground,
            placeholder_color: t.muted_foreground,
            handle_color: t.muted_foreground,
            background: Background::Color(if matches!(status, pick_list::Status::Hovered | pick_list::Status::Opened { .. }) {
                t.accent
            } else {
                Color::TRANSPARENT
            }),
            border: Border { radius: 8.0.into(), ..Default::default() },
        })
        .menu_style(move |_| iced::overlay::menu::Style {
            background: Background::Color(if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE }),
            border: Border { color: crate::theme::edge(popup_bg(t), t.input), width: 1.0, radius: 10.0.into() },
            text_color: t.foreground,
            selected_text_color: t.foreground,
            selected_background: Background::Color(t.accent),
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.3), offset: Vector::new(0.0, 6.0), blur_radius: 18.0 },
        })
}

/// Eased wheel scrolling with a fading scrollbar (`anim::SmoothScroll`).
pub fn smooth<'a>(t: Tokens, content: impl Into<El<'a>>, key: u64, bottom: bool) -> El<'a> {
    crate::anim::smooth_scroll(content, key, bottom, Color { a: 0.5, ..t.muted_foreground })
}

pub fn key_of<K: std::hash::Hash>(k: &K) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}

/// What a thread's bot does (`orbie.ts`): hops while running, dozes off after
/// 30 minutes without activity, otherwise awake.
pub fn mood_for(running: bool, updated_at: u64) -> Mood {
    if running {
        Mood::Working
    } else if now_secs().saturating_sub(updated_at) >= 30 * 60 {
        Mood::Sleeping
    } else {
        Mood::Idle
    }
}

/// Cuts `s` to `max` characters with an ellipsis (Iced has no text-overflow).
pub fn ellipsize(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    if line.chars().count() <= max {
        return line.to_owned();
    }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{} …", cut.trim_end().trim_end_matches('…').trim_end_matches("..."))
}

pub fn ago(ts: u64) -> String {
    let d = now_secs().saturating_sub(ts);
    match d {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", d / 60),
        3600..=86399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

/// Small square avatar with the project's initial and a color from its name.
pub fn avatar<'a>(t: Tokens, name: &str, size: f32) -> El<'a> {
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let bg = oklch(if t.dark { 0.55 } else { 0.6 }, 0.12, hue as f32);
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    container(text(initial).size((size * 0.58).round()).color(Color::WHITE))
        .center_x(size)
        .center_y(size)
        .style(move |_| surface(bg, Color::TRANSPARENT, 5.0))
        .into()
}

/// Orbie, the assistant's own bot (a ball in the brand color).
pub fn orbie<'a>(t: Tokens, size: f32, mood: Mood, live: bool) -> El<'a> {
    Bot { shape: crate::bot::ORBIE_SHAPE, mood, tone: Tone::orbie(t.dark), live, seed: 0x0b1e, size }.into()
}

/// A project's own bot: shape (`botLook.ts`) and color (`projectIdentity.ts`) from its name.
pub fn project_bot<'a>(t: Tokens, name: &str, size: f32, mood: Mood, live: bool) -> El<'a> {
    tinted_bot(t, name, size, mood, live, None)
}

/// A project's bot that takes the running turn's effort colour while it works.
pub fn tinted_bot<'a>(t: Tokens, name: &str, size: f32, mood: Mood, live: bool, tier: Option<Tone>) -> El<'a> {
    let tone = tier.filter(|_| mood == Mood::Working).unwrap_or_else(|| Tone::project(name, t.dark));
    Bot { shape: crate::beam::shape_for(name) as usize, mood, tone, live, seed: crate::bot::seed_of(name), size }.into()
}

/// The bot colour for a thread's effort level (`OrbieAvatar.tsx`): the tier's
/// first beam colour. High is the rainbow tier, which keeps the project colour.
fn effort_tone(t: Tokens, effort: Option<&str>) -> Option<Tone> {
    let slot = match fx::tier_for(Some(effort.unwrap_or(polaris_core::catalog::DEFAULT_LEVEL))) {
        fx::Tier::Low => 0,
        fx::Tier::Medium => 1,
        fx::Tier::XHigh => 2,
        fx::Tier::Max => 3,
        _ => return None,
    };
    Some(Tone::tier(slot, t.dark))
}

fn provider_glyph<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    match p {
        ProviderKind::Claude => text("✳").size(t.s(13.0)).color(Color::from_rgb8(0xd9, 0x77, 0x57)).into(),
        ProviderKind::Codex => text("◎").size(t.s(13.0)).color(t.muted_foreground).into(),
        ProviderKind::OpenCode => text("▣").size(t.s(13.0)).color(t.muted_foreground).into(),
    }
}

/// Thin invisible handles around the window so a borderless window can still be resized.
fn resize_edges<'a>() -> El<'a> {
    use iced::mouse::Interaction as I;
    use iced::window::Direction as D;
    let h = |dir: D, w: Length, hh: Length, i: I| -> El<'a> {
        mouse_area(space().width(w).height(hh)).on_press(Msg::ResizeEdge(dir)).interaction(i).into()
    };
    let e = 6.0;
    column![
        row![h(D::NorthWest, e.into(), e.into(), I::ResizingDiagonallyDown), h(D::North, Length::Fill, e.into(), I::ResizingVertically), h(D::NorthEast, e.into(), e.into(), I::ResizingDiagonallyUp)].height(e),
        row![h(D::West, e.into(), Length::Fill, I::ResizingHorizontally), space().width(Length::Fill), h(D::East, e.into(), Length::Fill, I::ResizingHorizontally)].height(Length::Fill),
        row![h(D::SouthWest, e.into(), e.into(), I::ResizingDiagonallyUp), h(D::South, Length::Fill, e.into(), I::ResizingVertically), h(D::SouthEast, e.into(), e.into(), I::ResizingDiagonallyDown)].height(e),
    ]
    .into()
}

/// Offset that keeps thinking-line toggles apart from "Worked for" toggles in `expanded`.
const THINK_KEY: usize = 1_000_000;

impl App {
    pub fn view(&self) -> El<'_> {
        let t = self.tokens();
        let side = match self.page {
            Page::Chat | Page::Dashboard | Page::Workspace | Page::Tools | Page::Skills | Page::Usage | Page::Import => self.sidebar(t),
            Page::Settings(s) => self.settings_sidebar(t, s),
        };
        let main = match self.page {
            Page::Dashboard => self.with_bar(t, "Home", self.dashboard_page(t)),
            Page::Workspace => self.with_bar(t, "Workspace", self.workspace_page(t)),
            Page::Tools => self.with_bar(t, "Tools", self.tools_page(t)),
            Page::Skills => self.with_bar(t, "Skills", self.skills_page(t)),
            Page::Usage => self.with_bar(t, "Usage", self.usage_page(t)),
            Page::Import => self.with_bar(t, "Import", self.import_page(t)),
            Page::Chat => self.chat_pane(t),
            Page::Settings(s) => self.with_bar(t, "Settings", self.settings_page(t, s)),
        };
        let frame_bg = if t.dark { Color::from_rgb8(0x07, 0x07, 0x0a) } else { Color::from_rgb8(0xe9, 0xe9, 0xec) };
        // Pages fade and rise in when you switch (`key` changes).
        let page_key = key_of(&(format!("{:?}", self.page), if self.page == Page::Chat { self.active_thread.clone() } else { None }));
        let main: El<'_> = crate::anim::reveal(main, t.background, 12.0).rise(6.0).duration(0.22).key(page_key).into();
        let side_key = key_of(&matches!(self.page, Page::Settings(_)));
        let side: El<'_> = crate::anim::reveal(side, t.sidebar, 12.0).rise(4.0).duration(0.2).key(side_key).into();
        // One rounded window, the sidebar and the main area side by side with a
        // hairline between them, as in the Electron app.
        let side_bg = t.sidebar;
        let side_panel = container(side).width(SIDEBAR_WIDTH).height(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(side_bg)),
            border: Border { radius: iced::border::left(11.0), ..Default::default() },
            text_color: Some(t.foreground),
            ..Default::default()
        });
        let divider = container(space().width(1).height(Length::Fill)).style(move |_| surface(crate::theme::edge(t.background, t.border), Color::TRANSPARENT, 0.0));
        let main_panel = container(main).width(Length::Fill).height(Length::Fill);
        let _ = frame_bg;
        let base = container(row![side_panel, divider, main_panel])
            .padding(1)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.background)),
                border: Border { color: crate::theme::edge(t.background, t.input), width: 1.0, radius: 12.0.into() },
                text_color: Some(t.foreground),
                ..Default::default()
            });
        let mut layers = stack![base];
        if let Some(menu) = &self.menu {
            layers = layers.push(self.menu_overlay(t, menu));
        }
        if let Some(a) = &self.add {
            layers = layers.push(self.add_project_overlay(t, a));
        }
        if let Some(pop) = &self.popup {
            layers = layers.push(self.popup_overlay(t, pop));
        }
        if let Some(d) = &self.diff {
            layers = layers.push(self.diff_overlay(t, d));
        }
        if self.fresh_open {
            layers = layers.push(self.fresh_overlay(t));
        }
        if let Some(what) = &self.coming_soon {
            layers = layers.push(self.coming_soon_overlay(t, what));
        }
        if self.drop_hover && self.page == Page::Chat && self.active_thread.is_some() {
            layers = layers.push(self.drop_overlay(t));
        }
        layers.push(resize_edges()).into()
    }

    /// The title bar: left content, right content and the window buttons. Drags the window.
    pub fn bar<'a>(&self, t: Tokens, left: El<'a>, right: El<'a>) -> El<'a> {
        let ctl = |name: &'static str, msg: Msg, close: bool| -> El<'a> {
            button(icon(name, t.s(13.0), t.muted_foreground))
                .on_press(msg)
                .padding([6, 9])
                .flat(None, if close { t.error_surface } else { t.accent }, t.muted_foreground, 6.0)
                .into()
        };
        let controls = row![ctl("minus", Msg::Minimize, false), ctl("square", Msg::ToggleMaximize, false), ctl("x", Msg::CloseWindow, true)].spacing(2);
        mouse_area(
            container(row![left, space::horizontal(), right, controls].spacing(8).align_y(Alignment::Center))
                .padding([8, 12])
                .width(Length::Fill),
        )
        .on_press(Msg::DragWindow)
        .on_double_click(Msg::ToggleMaximize)
        .into()
    }

    fn with_bar<'a>(&self, t: Tokens, title: &str, body: El<'a>) -> El<'a> {
        let left = text(title.to_owned()).size(t.s(13.0)).color(t.muted_foreground).into();
        column![self.bar(t, left, space().into()), body].into()
    }

    /// A small dialog for features that are not in the Rust build yet.
    fn coming_soon_overlay<'a>(&'a self, t: Tokens, what: &'a str) -> El<'a> {
        let card = container(
            column![
                row![icon("shield", t.s(16.0), t.muted_foreground), text(what).size(t.s(15.0))].spacing(10).align_y(Alignment::Center),
                text("Coming soon").size(t.s(22.0)),
                text("This isn't ready yet. Agents run with the access you pick in the composer.").size(t.s(13.0)).color(t.muted_foreground),
                row![
                    space::horizontal(),
                    button(text("OK").size(t.s(13.0)).color(t.primary_foreground))
                        .on_press(Msg::CloseComingSoon)
                        .padding([7, 18])
                        .flat(Some(t.primary), t.primary_hover, t.primary_foreground, 8.0),
                ],
            ]
            .spacing(12),
        )
        .padding(22)
        .width(380)
        .style(move |_| container::Style {
            background: Some(Background::Color(popup_bg(t))),
            border: Border { color: crate::theme::edge(popup_bg(t), t.input), width: 1.0, radius: 16.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: Vector::new(0.0, 14.0), blur_radius: 40.0 },
            ..Default::default()
        });
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(Color::from_rgba(0.0, 0.0, 0.0, 0.45), Color::TRANSPARENT, 0.0)))
                .on_press(Msg::CloseComingSoon),
            container(crate::anim::reveal(card, popup_bg(t), 16.0).rise(12.0)).center(Length::Fill)
        ]
        .into()
    }

    /// Shown while a file is dragged over a chat: a card that pops in over a dimmed window.
    fn drop_overlay<'a>(&'a self, t: Tokens) -> El<'a> {
        let card = container(
            column![
                container(icon("paperclip", t.s(26.0), t.primary_text)).padding(16).style(move |_| surface(t.primary_subtle, Color::TRANSPARENT, 99.0)),
                text("Drop to attach").size(t.s(20.0)),
                text("Release the file to add it to this message.").size(t.s(13.0)).color(t.muted_foreground),
            ]
            .spacing(10)
            .align_x(Alignment::Center),
        )
        .padding([28, 44])
        .style(move |_| container::Style {
            background: Some(Background::Color(popup_bg(t))),
            border: Border { color: t.primary, width: 1.5, radius: 20.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: Vector::new(0.0, 14.0), blur_radius: 40.0 },
            ..Default::default()
        });
        stack![
            container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(Color::from_rgba(0.0, 0.0, 0.0, 0.4), Color::TRANSPARENT, 0.0)),
            container(crate::anim::reveal(card, popup_bg(t), 20.0).rise(16.0).duration(0.22)).center(Length::Fill)
        ]
        .into()
    }

    /// "New chat" in the same project: pick what carries over.
    fn fresh_overlay<'a>(&'a self, t: Tokens) -> El<'a> {
        let option = |icon_name: &'static str, title: &'static str, hint: &'static str, mode: Fresh| -> El<'a> {
            button(
                row![
                    icon(icon_name, t.s(16.0), t.primary_text),
                    column![text(title).size(t.s(14.0)), text(hint).size(t.s(12.0)).color(t.muted_foreground)].spacing(2),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .on_press(Msg::FreshStart(mode))
            .width(Length::Fill)
            .padding([10, 12])
            .flat(None, t.accent, t.foreground, 10.0)
        };
        let card = container(
            column![
                text("New chat in this project").size(t.s(18.0)),
                text("The agent forgets this conversation. Choose what it keeps.").size(t.s(13.0)).color(t.muted_foreground),
                option("square-pen", "Clean slate", "Nothing carried over.", Fresh::Blank),
                option("sparkles", "Start with /init", "The agent studies the project and writes it into CLAUDE.md first.", Fresh::Init),
                option("archive", "Carry a summary", "A compressed recap of this chat (requests, results, changed files) goes with your first message.", Fresh::Summary),
                row![
                    space::horizontal(),
                    button(text("Cancel").size(t.s(13.0))).on_press(Msg::FreshClose).padding([7, 16]).flat(None, t.accent, t.foreground, 8.0),
                ],
            ]
            .spacing(8),
        )
        .padding(20)
        .width(440)
        .style(move |_| container::Style {
            background: Some(Background::Color(popup_bg(t))),
            border: Border { color: crate::theme::edge(popup_bg(t), t.input), width: 1.0, radius: 16.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: Vector::new(0.0, 14.0), blur_radius: 40.0 },
            ..Default::default()
        });
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(Color::from_rgba(0.0, 0.0, 0.0, 0.45), Color::TRANSPARENT, 0.0)))
                .on_press(Msg::FreshClose),
            container(crate::anim::reveal(card, popup_bg(t), 16.0).rise(12.0)).center(Length::Fill)
        ]
        .into()
    }

    fn diff_overlay<'a>(&'a self, t: Tokens, diff: &'a str) -> El<'a> {
        let mut lines = Column::new().spacing(0);
        for l in diff.lines().take(4000) {
            let color = if l.starts_with('+') && !l.starts_with("+++") {
                t.success
            } else if l.starts_with('-') && !l.starts_with("---") {
                t.error
            } else if l.starts_with("@@") || l.starts_with("diff ") {
                t.primary_text
            } else {
                t.muted_foreground
            };
            lines = lines.push(text(l.to_owned()).size(t.s(12.0)).font(Font::MONOSPACE).color(color));
        }
        let card = container(
            column![
                row![text("Changes").size(t.s(14.0)), space::horizontal(), button(icon("x", t.s(14.0), t.muted_foreground)).on_press(Msg::CloseDiff).padding(6).flat(None, t.accent, t.muted_foreground, 6.0)]
                    .align_y(Alignment::Center),
                container(smooth(t, lines.padding(Padding { right: 12.0, ..Padding::ZERO }), 1, false)).height(Length::Fill),
            ]
            .spacing(10),
        )
        .padding(16)
        .max_width(980)
        .max_height(680)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.card)),
            border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 14.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.4), offset: Vector::new(0.0, 12.0), blur_radius: 40.0 },
            ..Default::default()
        });
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(Color::from_rgba(0.0, 0.0, 0.0, 0.5), Color::TRANSPARENT, 0.0))).on_press(Msg::CloseDiff),
            container(crate::anim::reveal(card, t.card, 14.0)).center(Length::Fill).padding(40)
        ]
        .into()
    }

    // ---------------------------------------------------------------- sidebar

    fn sidebar(&self, t: Tokens) -> El<'_> {
        // The green glow fades out over the header and the search row, with
        // the blueprint art drawn faintly on top.
        let glow = Gradient::Linear(
            iced::gradient::Linear::new(std::f32::consts::PI)
                .add_stop(0.0, Color { a: if t.dark { 0.42 } else { 0.2 }, ..t.primary })
                .add_stop(0.55, Color { a: if t.dark { 0.12 } else { 0.06 }, ..t.primary })
                .add_stop(1.0, Color { a: 0.0, ..t.primary }),
        );
        let backdrop = stack![
            container(space()).width(Length::Fill).height(78).style(move |_| container::Style {
                background: Some(Background::Gradient(glow)),
                border: Border { radius: iced::border::top_left(11.0), ..Default::default() },
                ..Default::default()
            }),
            canvas(crate::beam::HeaderArt { ink: if t.dark { Color::WHITE } else { t.primary } }).width(Length::Fill).height(64),
        ];
        let top = mouse_area(
            container(
                row![
                    button(icon("panel-left", t.s(15.0), t.foreground)).padding(4).on_press(Msg::GoHome).flat(None, Color { a: 0.08, ..Color::WHITE }, t.foreground, 6.0),
                    row![icon("sparkle", t.s(11.0), t.foreground), text("Polaris").size(t.s(13.0))].spacing(5).align_y(Alignment::Center),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(Padding { top: 10.0, right: 14.0, bottom: 4.0, left: 12.0 })
            .width(Length::Fill),
        )
        .on_press(Msg::DragWindow);

        let tool = |name: &'static str, msg: Msg| -> El<'_> {
            button(icon(name, t.s(15.0), t.muted_foreground))
                .on_press(msg)
                .padding(5)
                .flat(None, t.accent, t.muted_foreground, 6.0)
                .into()
        };
        let new_thread = self
            .active_project_id()
            .map(Msg::NewThread)
            .unwrap_or(Msg::TogglePathInput);
        let search = row![
            icon("search", t.s(14.0), t.muted_foreground),
            text_input("Search", &self.search).font(crate::uifont::current())
                .on_input(Msg::Search)
                .size(t.s(13.0))
                .padding(0)
                .style(move |_, _| text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: t.muted_foreground,
                    placeholder: t.foreground,
                    value: t.foreground,
                    selection: t.primary_subtle,
                })
                .width(Length::Fill),
            tool("folder", Msg::OpenAdd),
            tool("folder-plus", Msg::OpenAdd),
            tool("square-pen", new_thread),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0, 12]);

        let mut cards = Column::new().spacing(6).padding([0, 10]);
        if self.path_open {
            cards = cards.push(
                text_input("Project folder path, then Enter", &self.path_input).font(crate::uifont::current())
                    .on_input(Msg::PathInput)
                    .on_submit(Msg::AddProject)
                    .size(t.s(13.0))
                    .padding(8)
                    .style(move |_, s| input_style(t, s)),
            );
        }
        let q = self.search.to_lowercase();
        let mut threads: Vec<&Thread> = self
            .store
            .state
            .threads
            .iter()
            .filter(|th| self.project(&th.project_id).is_some_and(|p| !p.hidden))
            .filter(|th| {
                q.is_empty()
                    || th.title.to_lowercase().contains(&q)
                    || self.project(&th.project_id).is_some_and(|p| p.name.to_lowercase().contains(&q))
            })
            .collect();
        threads.sort_by_key(|th| std::cmp::Reverse(th.updated_at));
        // One card per project (its latest thread); searching lists every match.
        let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for th in &self.store.state.threads {
            *count.entry(th.project_id.as_str()).or_default() += 1;
        }
        let mut seen = std::collections::HashSet::new();
        for th in threads {
            if q.is_empty() && !seen.insert(th.project_id.as_str()) {
                continue;
            }
            let n = if q.is_empty() { count.get(th.project_id.as_str()).copied().unwrap_or(1) } else { 1 };
            cards = cards.push(self.thread_card(t, th, n));
        }
        // Projects with no thread yet still need a row to reach their menu.
        for p in self.store.state.projects.iter().filter(|p| !p.hidden) {
            if !self.store.state.threads.iter().any(|th| th.project_id == p.id) && q.is_empty() {
                cards = cards.push(
                    mouse_area(
                        button(
                            row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground), space::horizontal(),
                                 text("New thread").size(t.s(11.0)).color(t.primary_text)]
                                .spacing(8)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::NewThread(p.id.clone()))
                        .width(Length::Fill)
                        .padding(10)
                        .flat(None, t.row_hover, t.foreground, 10.0),
                    )
                    .on_right_press(Msg::OpenMenu(p.id.clone())),
                );
            }
        }

        let hidden_n = self.store.state.projects.iter().filter(|p| p.hidden).count();
        let mut bottom = Column::new().spacing(2);
        if hidden_n > 0 {
            bottom = bottom.push(
                button(
                    row![
                        text(format!("Hidden ({hidden_n})")).size(t.s(12.0)).color(t.muted_foreground),
                        space::horizontal(),
                        icon(if self.show_hidden { "chevron-down" } else { "chevron-right" }, t.s(13.0), t.muted_foreground),
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Msg::ToggleHiddenSection)
                .width(Length::Fill)
                .padding([6, 14])
                .flat(None, t.row_hover, t.muted_foreground, 8.0),
            );
            if self.show_hidden {
                let mut hl = Column::new().spacing(2).padding([0, 10]);
                for p in self.store.state.projects.iter().filter(|p| p.hidden) {
                    hl = hl.push(
                        mouse_area(
                            container(
                                row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground)]
                                    .spacing(8)
                                    .align_y(Alignment::Center),
                            )
                            .padding([6, 10])
                            .width(Length::Fill),
                        )
                        .on_right_press(Msg::OpenMenu(p.id.clone())),
                    );
                }
                bottom = bottom.push(hl);
            }
        }
        if let Some(n) = &self.notice {
            // Import progress and results are news, not failures.
            let news = n.starts_with("Found") || n.starts_with("Importing");
            let ink = if news { t.muted_foreground } else { t.error };
            bottom = bottom.push(container(text(n.clone()).size(t.s(11.0)).color(ink)).padding([4, 14]));
        }
        let foot = |name: &'static str, msg: Msg| -> El<'_> {
            button(icon(name, t.s(15.0), t.muted_foreground)).on_press(msg).padding(7).flat(None, t.accent, t.muted_foreground, 8.0)
        };
        let footer = row![
            foot("settings", Msg::OpenSettings),
            foot("layout-grid", Msg::GoHome),
            foot("notebook", Msg::GoWorkspace),
            foot("wrench", Msg::GoTools),
            space::horizontal(),
            foot("refresh-cw", Msg::RefreshGit),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .padding(Padding { top: 4.0, right: 10.0, bottom: 10.0, left: 10.0 });

        let col = column![top, search, container(smooth(t, cards, 7, false)).height(Length::Fill), bottom, footer].spacing(10);
        // The column is the base layer so it sets the size; the glow sits under it.
        stack![container(column![backdrop]).width(Length::Fill).height(Length::Fill), col].into()
    }

    fn active_project_id(&self) -> Option<String> {
        self.active_thread
            .as_deref()
            .and_then(|id| self.thread(id))
            .map(|t| t.project_id.clone())
            .or_else(|| self.store.state.projects.iter().find(|p| !p.hidden).map(|p| p.id.clone()))
    }

    fn thread_card<'a>(&'a self, t: Tokens, th: &'a Thread, n: usize) -> El<'a> {
        let project = self.project(&th.project_id);
        let pname = project.map(|p| p.name.as_str()).unwrap_or("?");
        let active = self.active_thread.as_deref().and_then(|a| self.thread(a)).is_some_and(|a| a.project_id == th.project_id) && (n > 1 || self.active_thread.as_deref() == Some(th.id.as_str()));
        let busy = self.running.contains_key(&th.id);
        let mut branch = self.git.get(&th.project_id).and_then(|g| g.branch.clone()).unwrap_or_default();
        if n > 1 {
            branch = if branch.is_empty() { format!("{n} threads") } else { format!("{branch} · {n} threads") };
        }
        let card = column![
            row![
                project_bot(t, pname, t.s(18.0), mood_for(busy, th.updated_at), busy && !self.settings().calm),
                text(pname).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                text(if busy { "●".to_owned() } else { ago(th.updated_at) }).size(t.s(11.0)).color(if busy { t.primary_text } else { t.muted_foreground }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(ellipsize(&th.title, 34)).size(t.s(13.0)).color(t.foreground).wrapping(Wrapping::None),
            row![
                text(branch).size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                provider_glyph(t, th.provider),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(6);
        let btn = button(card)
            .on_press(Msg::SelectThread(th.id.clone()))
            .width(Length::Fill)
            .padding(Padding { top: 10.0, right: 12.0, bottom: 9.0, left: 12.0 })
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Pressed).then_some(Background::Color(Color { a: t.row_hover.a * 0.7, ..t.row_hover })),
                text_color: t.foreground,
                border: Border { radius: 12.0.into(), ..Default::default() },
                snap: false,
                ..button::Style::default()
            });
        // Selection and hover both fade (`anim::Hover`).
        mouse_area(
            crate::anim::hover(btn, t.row_hover, 12.0).selected(active, t.accent, None),
        )
        .on_right_press(Msg::OpenMenu(th.project_id.clone()))
        .into()
    }

    // ------------------------------------------------------------ context menu

    fn menu_overlay<'a>(&'a self, t: Tokens, menu: &'a ProjectMenu) -> El<'a> {
        let Some(p) = self.project(&menu.project_id) else { return space().into() };
        let id = p.id.clone();
        let item = |label: String, msg: Msg, danger: bool| -> El<'a> {
            let fg = if danger { t.error } else { t.foreground };
            button(text(label).size(t.s(13.0)).color(fg))
                .on_press(msg)
                .width(Length::Fill)
                .padding([6, 10])
                .flat(None, if danger { t.error_surface } else { t.accent }, fg, 6.0)
                .into()
        };
        let sep = || -> El<'a> {
            container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)).into()
        };
        let delete_msg = if self.settings().confirm_delete { Msg::MenuMode(Menu::ConfirmDelete) } else { Msg::DeleteProject(id.clone()) };

        let content: Column<'a, Msg> = match &menu.mode {
            Menu::Main => column![
                item("New thread".into(), Msg::NewThread(id.clone()), false),
                item("Rename…".into(), Msg::MenuMode(Menu::Rename(p.name.clone())), false),
                sep(),
                item("Isolation (coming soon)".into(), Msg::ComingSoon("Isolated runs".into()), false),
                item("Copy path".into(), Msg::CopyPath(id.clone()), false),
                item("Open folder".into(), Msg::OpenFolder(id.clone()), false),
                sep(),
                item(if p.hidden { "Show".into() } else { "Hide".into() }, Msg::SetHidden(id.clone(), !p.hidden), false),
                item("Delete…".into(), delete_msg, true),
            ],
            Menu::ConfirmDelete => column![
                text(format!("Delete “{}”?", p.name)).size(t.s(13.0)),
                text("Removes the project and its threads from Polaris. Files on disk are not touched.")
                    .size(t.s(11.0))
                    .color(t.muted_foreground),
                item("Delete project".into(), Msg::DeleteProject(id.clone()), true),
                item("Cancel".into(), Msg::CloseMenu, false),
            ]
            .spacing(6)
            .padding([4, 8]),
            Menu::Rename(name) => column![
                text_input("Project name", name).font(crate::uifont::current())
                    .on_input(Msg::RenameInput)
                    .on_submit(Msg::RenameSubmit)
                    .size(t.s(13.0))
                    .padding(6)
                    .style(move |_, s| input_style(t, s)),
                item("Save".into(), Msg::RenameSubmit, false),
            ]
            .spacing(6)
            .padding([4, 4]),
        };

        let veil = if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE };
        let popup = container(content.spacing(1).width(Length::Fixed(230.0))).padding(4).style(move |_| container::Style {
            background: Some(Background::Color(if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE })),
            border: Border { color: crate::theme::edge(popup_bg(t), if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.1) } else { t.border }), width: 1.0, radius: 12.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.25), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
            ..Default::default()
        });
        let placed = container(crate::anim::reveal(popup, veil, 10.0)).padding(Padding {
            top: menu.at.y.min((self.window.height - 330.0).max(0.0)),
            left: menu.at.x.min((self.window.width - 250.0).max(0.0)),
            right: 0.0,
            bottom: 0.0,
        });
        stack![
            mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::CloseMenu).on_right_press(Msg::CloseMenu),
            placed
        ]
        .into()
    }

    // --------------------------------------------------------------- chat pane

    fn chat_pane(&self, t: Tokens) -> El<'_> {
        let Some(thread) = self.active_thread.as_deref().and_then(|id| self.thread(id)) else {
            let empty = column![
                row![icon("sparkle", t.s(20.0), t.primary_text), text("Polaris").size(t.s(24.0))].spacing(8).align_y(Alignment::Center),
                text("Choose a folder or pick a thread to start.").size(t.s(14.0)).color(t.muted_foreground),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            return container(empty).center(Length::Fill).into();
        };
        let project = self.project(&thread.project_id);
        let running = self.running.contains_key(&thread.id);
        let pname = project.map(|p| p.name.as_str()).unwrap_or("?");

        let calm = self.settings().calm;
        let mood = mood_for(running, thread.updated_at);
        let left: El<'_> = row![
            // The header bot is the live one, as in the Electron app.
            tinted_bot(t, pname, t.s(26.0), mood, !calm, effort_tone(t, thread.effort.as_deref())),
            project_bot(t, pname, t.s(16.0), mood, false),
            text(pname).size(t.s(13.0)).color(t.muted_foreground),
            text("/").size(t.s(13.0)).color(t.muted_foreground),
            text(&thread.title).size(t.s(13.0)).wrapping(Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into();
        let right: El<'_> = row![
            button(
                row![icon("refresh-cw", t.s(13.0), t.muted_foreground), text("New chat").size(t.s(12.0)).color(t.muted_foreground)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .on_press_maybe((!running).then_some(Msg::FreshOpen))
            .padding([6, 10])
            .flat(None, t.accent, t.muted_foreground, 8.0),
            button(icon("trash", t.s(15.0), t.muted_foreground))
                .on_press(Msg::DeleteThread(thread.id.clone()))
                .padding(6)
                .flat(None, t.error_surface, t.muted_foreground, 8.0),
            button(icon("panel-right", t.s(15.0), t.muted_foreground))
                .on_press(Msg::Toggle(Flag::RightPanel))
                .padding(6)
                .flat(None, t.accent, t.muted_foreground, 8.0),
        ]
        .spacing(2)
        .into();
        let top = self.bar(t, left, right);

        let mut msgs = Column::new().spacing(16).width(Length::Fill);
        // The timeline only rebuilds when it changes, not on every animation frame.
        let last_len = thread
            .messages
            .last()
            .map(|m| match m {
                Message::User { text, .. } | Message::Assistant { text } | Message::Thinking { text } | Message::Error { text } => text.len(),
                Message::Tool { output, .. } => output.as_ref().map_or(1, |o| o.len() + 2),
                Message::Changes { files } => files.len(),
                Message::Worked { secs } => *secs as usize,
            })
            .unwrap_or(0);
        let _ = last_len;
        msgs = self.timeline(t, thread, msgs);
        if running && !self.settings().calm {
            let thinking = matches!(thread.messages.last(), Some(Message::Thinking { .. }));
            let tier = fx::tier_for(Some(thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL)));
            let ink = fx::look(tier, t.dark)
                .and_then(|l| if l.rainbow { Some(fx::hsl(300.0, 0.95, 0.62)) } else { l.palette.first().copied() })
                .unwrap_or(t.primary_text);
            msgs = msgs.push(crate::anim::reveal(
                row![
                    canvas(Orb { color: ink, thinking, dark: t.dark }).width(t.s(20.0)).height(t.s(20.0)),
                    crate::anim::shimmer(text(if thinking { "Thinking" } else { "Working" }).size(t.s(13.0)).color(t.muted_foreground), t.background),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                t.background,
                0.0,
            ));
        }
        if thread.messages.is_empty() {
            // A new thread: the question and the composer sit together in the middle.
            let heading = column![
                row![
                    text("What should we build in ").size(t.s(26.0)),
                    text(pname).size(t.s(26.0)),
                    text("?").size(t.s(26.0)),
                ],
                text(if thread.seed.is_some() { "A summary of the earlier chat goes with your first message" } else { "or start without a project" })
                    .size(t.s(13.0))
                    .color(t.muted_foreground),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            let center = column![
                crate::anim::reveal(heading, t.background, 0.0).rise(10.0).duration(0.3),
                container(self.composer(t, thread, project, running)).width(Length::Fill),
            ]
            .spacing(22)
            .align_x(Alignment::Center);
            let body = column![top, container(center).center(Length::Fill).padding(Padding { bottom: 60.0, ..Padding::ZERO })];
            let mut layers = stack![container(body).width(Length::Fill).height(Length::Fill)];
            if self.settings().show_right_panel {
                if let Some(p) = project {
                    layers = layers.push(
                        container(crate::anim::reveal(self.project_panel(t, p), t.card, 16.0).rise(6.0))
                            .align_right(Length::Fill)
                            .padding(Padding { top: 52.0, right: 16.0, bottom: 0.0, left: 0.0 }),
                    );
                }
            }
            return layers.into();
        }
        let feed = container(smooth(
            t,
            container(container(msgs.padding([20, 20])).max_width(CONTENT_WIDTH)).center_x(Length::Fill),
            key_of(&thread.id),
            true,
        ))
        .height(Length::Fill);

        let body = column![top, feed, self.composer(t, thread, project, running)];
        let mut layers = stack![container(body).width(Length::Fill).height(Length::Fill)];
        if self.settings().show_right_panel {
            if let Some(p) = project {
                layers = layers.push(
                    container(crate::anim::reveal(self.project_panel(t, p), t.card, 16.0).rise(6.0))
                        .align_right(Length::Fill)
                        .padding(Padding { top: 52.0, right: 16.0, bottom: 0.0, left: 0.0 }),
                );
            }
        }
        layers.into()
    }

    /// The floating card at the top right: project, branch and changes, laid
    /// out like the Electron app's (rows with a split chevron, a divider).
    fn project_panel<'a>(&'a self, t: Tokens, p: &'a Project) -> El<'a> {
        let chevron = move || -> El<'a> {
            row![
                container(space().width(1).height(16)).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)),
                icon("chevron-down", t.s(13.0), t.muted_foreground),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };
        let rowi = |ic: &'static str, label: String, strong: bool, msg: Option<Msg>, extra: Option<El<'a>>| -> El<'a> {
            let mut r = row![
                icon(ic, t.s(15.0), t.muted_foreground),
                text(label).size(t.s(13.0)).color(if strong { t.foreground } else { t.muted_foreground }).width(Length::Fill).wrapping(Wrapping::None),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(e) = extra {
                r = r.push(e);
            }
            button(r).on_press_maybe(msg).width(Length::Fill).padding([7, 10]).flat(None, t.accent, t.foreground, 10.0)
        };
        let sep = || -> El<'a> {
            container(container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)))
                .padding([4, 0])
                .into()
        };
        let mut col = column![
            rowi("folder", ellipsize(&p.name, 22), true, Some(Msg::OpenFolder(p.id.clone())), Some(chevron())),
            rowi("code", "Open folder".into(), true, Some(Msg::OpenFolder(p.id.clone())), Some(chevron())),
            rowi("plus", "Copy path".into(), true, Some(Msg::CopyPath(p.id.clone())), None),
        ]
        .spacing(1);
        col = col.push(sep());
        let g = self.git.get(&p.id);
        col = col.push(rowi("git-branch", g.and_then(|g| g.branch.clone()).unwrap_or_else(|| "Select ref".into()), true, None, Some(chevron())));
        col = col.push(rowi("git-commit", "Commit".into(), false, None, Some(chevron())));
        let (added, removed) = g.map(|g| (g.added, g.removed)).unwrap_or((0, 0));
        let diff: El<'a> = row![
            text(format!("+{added}")).size(t.s(11.0)).font(Font::MONOSPACE).color(t.success),
            text(format!("-{removed}")).size(t.s(11.0)).font(Font::MONOSPACE).color(t.error)
        ]
        .spacing(5)
        .into();
        col = col.push(rowi("file-plus-minus", "Changes".into(), false, None, Some(diff)));
        container(col.width(Length::Fixed(222.0)))
            .padding(6)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.card)),
                border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 16.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.28), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
                ..Default::default()
            })
            .into()
    }

    /// The message list: older turns' tool calls fold under "Worked for …", file changes get a card.
    fn timeline<'a>(&'a self, t: Tokens, thread: &'a Thread, mut msgs: Column<'a, Msg>) -> Column<'a, Msg> {
        let cache = self.md.get(&thread.id);
        let n = thread.messages.len();
        let limit = self.limits.get(&thread.id).copied().unwrap_or(60);
        let start = n.saturating_sub(limit);
        if start > 0 {
            msgs = msgs.push(
                button(text(format!("Show {} earlier messages", start.min(60))).size(t.s(12.0)).color(t.muted_foreground))
                    .on_press(Msg::ShowEarlier(thread.id.clone()))
                    .padding([6, 12])
                    .flat(Some(t.accent), t.border, t.muted_foreground, 8.0),
            );
        }
        let is_work = |m: &Message| matches!(m, Message::Tool { .. } | Message::Thinking { .. });
        let mut i = start;
        while i < n {
            let m = &thread.messages[i];
            if is_work(m) {
                let mut j = i;
                while j < n && is_work(&thread.messages[j]) {
                    j += 1;
                }
                // The turn's "Worked for" marker, if the turn has finished.
                let secs = thread.messages[j..]
                    .iter()
                    .take_while(|m| !matches!(m, Message::User { .. }))
                    .find_map(|m| if let Message::Worked { secs } = m { Some(*secs) } else { None });
                let open = self.expanded.contains(&(thread.id.clone(), i));
                let items = &thread.messages[i..j];
                let toggle = Msg::ToggleWork(thread.id.clone(), i);
                if let Some(secs) = secs {
                    // Only the turn's first group carries the "Worked for" header.
                    let first_in_turn = !thread.messages[..i].iter().rev().take_while(|m| !matches!(m, Message::User { .. })).any(is_work);
                    let mut block = Column::new().spacing(8);
                    if first_in_turn {
                        let label = if secs >= 60 { format!("Worked for {}m {}s", secs / 60, secs % 60) } else { format!("Worked for {secs}s") };
                        block = block.push(
                            button(
                                row![text(label).size(t.s(12.0)).color(t.muted_foreground), icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground)]
                                    .spacing(4)
                                    .align_y(Alignment::Center),
                            )
                            .on_press(toggle.clone())
                            .padding([3, 8])
                            .flat(None, t.accent, t.muted_foreground, 8.0),
                        );
                        block = block.push(container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)));
                    }
                    block = block.push(self.work_summary(t, items, open, toggle));
                    if open {
                        block = block.push(crate::anim::grow(self.work_list(t, &thread.id, i, items)));
                    }
                    msgs = msgs.push(block);
                } else {
                    // Still running: one small, dim line with what it is doing now; a click lists every step.
                    let mut block = Column::new().spacing(4).push(self.work_now(t, items, open, toggle));
                    if open {
                        block = block.push(self.work_list(t, &thread.id, i, items));
                    }
                    msgs = msgs.push(block);
                }
                i = j;
                continue;
            }
            if !matches!(m, Message::Worked { .. }) {
                let el = self.message(t, &thread.id, m, cache.and_then(|c| c.get(i)).and_then(|c| c.as_ref()));
                msgs = msgs.push(crate::anim::reveal(el, t.background, 14.0).rise(10.0).duration(0.26));
            }
            i += 1;
        }
        msgs
    }

    /// "Ran 5 commands and read 1 file" in a bordered row, like the Electron app's.
    fn work_summary<'a>(&'a self, t: Tokens, items: &'a [Message], open: bool, toggle: Msg) -> El<'a> {
        let (ic, label) = work_sentence(items);
        let edge = if open { Color { a: 0.55, ..t.primary } } else { t.border };
        button(
            container(
                row![
                    icon(ic, t.s(14.0), t.muted_foreground),
                    text(label).size(t.s(13.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                    text(format!("{} step{}", items.len(), if items.len() == 1 { "" } else { "s" })).size(t.s(11.0)).color(Color { a: 0.7, ..t.muted_foreground }),
                    icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .width(Length::Fill)
            .style(move |_| container::Style {
                border: Border { color: crate::theme::edge(t.background, edge), width: 1.0, radius: 8.0.into() },
                ..Default::default()
            }),
        )
        .on_press(toggle)
        .padding(0)
        .width(Length::Fill)
        .flat(None, t.accent, t.muted_foreground, 8.0)
    }

    /// The running turn's single line: what the agent is doing right now.
    fn work_now<'a>(&'a self, t: Tokens, items: &'a [Message], open: bool, toggle: Msg) -> El<'a> {
        let dim = Color { a: t.muted_foreground.a * 0.62, ..t.muted_foreground };
        let (ic, what, detail) = match items.last() {
            Some(Message::Tool { name, summary, .. }) => (tool_kind(name).0, name.clone(), summary.clone()),
            Some(Message::Thinking { text: s }) => ("brain", "Thinking".to_owned(), s.split_whitespace().collect::<Vec<_>>().join(" ")),
            _ => ("wrench", "Working".to_owned(), String::new()),
        };
        let more = items.len().saturating_sub(1);
        button(
            row![
                icon(ic, t.s(11.0), dim),
                text(what).size(t.s(11.0)).color(dim),
                text(detail).size(t.s(11.0)).font(Font::MONOSPACE).color(Color { a: dim.a * 0.85, ..dim }).width(Length::Fill).wrapping(Wrapping::None),
                text(if more > 0 { format!("+{more}") } else { String::new() }).size(t.s(10.0)).color(dim),
                icon(if open { "chevron-down" } else { "chevron-right" }, t.s(10.0), dim),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press(toggle)
        .padding([2, 8])
        .width(Length::Fill)
        .flat(None, t.accent, dim, 6.0)
    }

    /// Every step of a group: compact rows, thinking folded to one line.
    fn work_list<'a>(&'a self, t: Tokens, thread_id: &str, start: usize, items: &'a [Message]) -> El<'a> {
        let mut list = Column::new().spacing(2).padding(Padding { top: 0.0, right: 0.0, bottom: 0.0, left: 10.0 });
        for (k, m) in items.iter().enumerate() {
            let el: El<'a> = match m {
                Message::Thinking { text: s } => self.thinking_line(t, thread_id, start + k, s),
                Message::Tool { name, summary, output, is_error, .. } => {
                    let status: El<'a> = match (output, is_error) {
                        (None, _) => text("…").size(t.s(11.0)).color(t.muted_foreground).into(),
                        (Some(_), true) => text("failed").size(t.s(11.0)).color(t.error).into(),
                        (Some(_), false) => text("✓").size(t.s(11.0)).color(t.primary_text).into(),
                    };
                    row![
                        icon(tool_kind(name).0, t.s(12.0), t.muted_foreground),
                        text(name.as_str()).size(t.s(12.0)).color(t.foreground),
                        text(summary.as_str()).size(t.s(12.0)).font(Font::MONOSPACE).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                        status,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .padding([3, 8])
                    .into()
                }
                other => self.message(t, thread_id, other, None),
            };
            list = list.push(crate::anim::reveal(el, t.background, 6.0).rise(4.0));
        }
        list.into()
    }

    /// The model's thinking, folded to one line; a click opens the full text.
    fn thinking_line<'a>(&'a self, t: Tokens, thread_id: &str, idx: usize, s: &'a str) -> El<'a> {
        let key = (thread_id.to_owned(), THINK_KEY + idx);
        let open = self.expanded.contains(&key);
        let preview: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let head = button(
            row![
                icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground),
                text("Thinking").size(t.s(12.0)).color(t.muted_foreground),
                text(if open { String::new() } else { preview }).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press(Msg::ToggleWork(thread_id.to_owned(), THINK_KEY + idx))
        .padding([3, 8])
        .width(Length::Fill)
        .flat(None, t.accent, t.muted_foreground, 8.0);
        if open {
            column![head, container(text(s.trim()).size(t.s(12.0)).color(t.muted_foreground)).padding([0, 8])].spacing(2).into()
        } else {
            head.into()
        }
    }

    fn message<'a>(&'a self, t: Tokens, thread_id: &str, m: &'a Message, md: Option<&'a markdown::Content>) -> El<'a> {
        match m {
            Message::Changes { files } => {
                let (a, r) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
                let head = row![
                    text(format!("{} changed file{}", files.len(), if files.len() == 1 { "" } else { "s" })).size(t.s(12.0)),
                    text(format!("+{a}")).size(t.s(12.0)).color(t.success),
                    text(format!("−{r}")).size(t.s(12.0)).color(t.error),
                    space::horizontal(),
                    button(row![icon("file-diff", t.s(12.0), t.muted_foreground), text("Open diff").size(t.s(12.0)).color(t.muted_foreground)].spacing(6).align_y(Alignment::Center))
                        .on_press(Msg::ShowDiff(thread_id.to_owned(), files.clone()))
                        .padding([3, 8])
                        .flat(None, t.accent, t.muted_foreground, 6.0),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                let mut list = Column::new().spacing(2);
                for f in files.iter().take(10) {
                    list = list.push(
                        row![
                            icon("file-diff", t.s(12.0), t.muted_foreground),
                            text(f.path.clone()).size(t.s(12.0)).font(Font::MONOSPACE).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                            text(format!("+{}", f.added)).size(t.s(11.0)).color(t.success),
                            text(format!("−{}", f.removed)).size(t.s(11.0)).color(t.error),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                }
                if files.len() > 10 {
                    list = list.push(text(format!("+{} more", files.len() - 10)).size(t.s(11.0)).color(t.muted_foreground));
                }
                return container(column![head, list].spacing(10))
                    .padding([12, 14])
                    .width(Length::Fill)
                    .style(move |_| surface(t.muted, t.border, 12.0))
                    .into();
            }
            Message::User { text: s, attachments } => row![
                space::horizontal(),
                container({
                    let mut col = column![].spacing(8).align_x(Alignment::End);
                    if !s.is_empty() {
                        col = col.push(text(s.as_str()).size(t.s(14.0)));
                    }
                    if !attachments.is_empty() {
                        col = col.push(row(attachments.iter().map(|a| attachment_chip(t, a, None))).spacing(6).wrap());
                    }
                    col
                })
                    .padding([10, 14])
                    .max_width(520)
                    .style(move |_| surface(if t.dark { Color::from_rgb8(0x16, 0x16, 0x16) } else { t.accent }, t.border, 14.0)),
            ]
            .into(),
            Message::Assistant { text: s } => {
                let working = false;
                let body: El<'a> = match md {
                    Some(c) => markdown::view_with(
                        c.items(),
                        {
                            let mut style = markdown::Style::from(&t.iced_theme());
                            style.font = crate::uifont::current();
                            markdown::Settings::with_text_size(t.s(14.0), style)
                        },
                        &CopyViewer { t, copied: self.copied.as_deref() },
                    ),
                    None => text(s.as_str()).size(t.s(14.0)).into(),
                };
                let body: El<'a> = column![body, row![copy_button(t, s, self.copied.as_deref(), "Copy")]].spacing(4).into();
                column![
                    row![
                        match self.thread(thread_id).and_then(|th| self.project(&th.project_id)) {
                            Some(p) => project_bot(t, &p.name, t.s(20.0), Mood::Idle, working),
                            None => orbie(t, t.s(20.0), Mood::Idle, working),
                        },
                        text("Orbie").size(t.s(12.0)).color(t.muted_foreground)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    body
                ]
                .spacing(6)
                .into()
            }
            Message::Thinking { .. } => text("Thinking").size(t.s(12.0)).color(t.muted_foreground).into(),
            Message::Tool { name, summary, output, is_error, .. } => {
                let status = match (output, is_error) {
                    (None, _) => text("…").size(t.s(12.0)).color(t.muted_foreground),
                    (Some(_), true) => text("failed").size(t.s(11.0)).color(t.error),
                    (Some(_), false) => text("✓").size(t.s(12.0)).color(t.primary_text),
                };
                container(
                    row![
                        text(name.as_str()).size(t.s(12.0)).font(Font::MONOSPACE),
                        text(summary.as_str()).size(t.s(12.0)).font(Font::MONOSPACE).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                        status
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([7, 12])
                .width(Length::Fill)
                .style(move |_| surface(t.muted, t.border, 10.0))
                .into()
            }
            Message::Error { text: s } => container(text(s.as_str()).size(t.s(13.0)).color(t.error))
                .padding([10, 14])
                .width(Length::Fill)
                .style(move |_| surface(t.error_surface, Color::TRANSPARENT, 12.0))
                .into(),
            Message::Worked { secs } => {
                let label = if *secs >= 60 { format!("Worked for {}m {}s", secs / 60, secs % 60) } else { format!("Worked for {secs}s") };
                column![
                    container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)),
                    row![text(label).size(t.s(12.0)).color(t.muted_foreground), icon("chevron-right", t.s(12.0), t.muted_foreground)]
                        .spacing(4)
                        .align_y(Alignment::Center),
                ]
                .spacing(8)
                .into()
            }
        }
    }

    fn composer<'a>(&'a self, t: Tokens, thread: &'a Thread, project: Option<&'a Project>, running: bool) -> El<'a> {
        let editor = text_editor(&self.editor)
            .id(crate::app::COMPOSER_ID)
            .font(crate::uifont::current())
            .placeholder("Ask for changes, send follow-ups, or attach images")
            .on_action(Msg::Editor)
            .height(iced::Length::Shrink)
            .min_height(48)
            .max_height(220)
            .size(t.s(14.0))
            .padding(2)
            .key_binding(|kp| {
                use iced::keyboard::{Key, key::Named};
                if let Key::Character(c) = &kp.key {
                    if c.as_str().eq_ignore_ascii_case("v") && kp.modifiers.command() && !kp.modifiers.shift() && matches!(kp.status, text_editor::Status::Focused { .. }) {
                        return Some(text_editor::Binding::Custom(Msg::Paste));
                    }
                }
                if matches!(kp.key, Key::Named(Named::Enter)) && !kp.modifiers.shift() && matches!(kp.status, text_editor::Status::Focused { .. }) {
                    return Some(text_editor::Binding::Custom(Msg::Send));
                }
                if matches!(kp.key, Key::Named(Named::Enter)) && kp.modifiers.shift() && matches!(kp.status, text_editor::Status::Focused { .. }) {
                    return Some(text_editor::Binding::Custom(Msg::NewLine));
                }
                text_editor::Binding::from_key_press(kp)
            })
            .style(move |_, _| text_editor::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                placeholder: t.muted_foreground,
                value: t.foreground,
                selection: t.primary_subtle,
            });

        let model_pill = crate::popups::pill(
            t,
            crate::popups::provider_mark(t, thread.provider),
            polaris_core::catalog::model_name(thread.provider, thread.model.as_deref()),
            PopupKind::Model,
            false,
        );
        let level = thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL);
        let effort_pill = crate::popups::pill(
            t,
            icon("brain", t.s(14.0), t.muted_foreground).into(),
            polaris_core::catalog::level_label(level).to_owned(),
            PopupKind::Effort,
            false,
        );
        let access_pill = crate::popups::pill(
            t,
            icon(crate::popups::access_icon_name(thread.access), t.s(14.0), t.muted_foreground).into(),
            thread.access.label().to_owned(),
            PopupKind::Access,
            false,
        );
        // Isolation is not ready: always gray, and a click explains that.
        let dim = Color { a: 0.6, ..t.muted_foreground };
        let isolation: El<'a> = button(
            row![icon("shield", t.s(14.0), dim), text("Isolated").size(t.s(13.0)).color(dim)].spacing(6).align_y(Alignment::Center),
        )
        .on_press(Msg::ComingSoon("Isolated runs".into()))
        .padding([6, 10])
        .flat(None, t.accent, dim, 10.0);

        let ready = !self.editor.text().trim().is_empty() || !self.attachments.is_empty();
        let send: El<'a> = if running {
            button(container(icon("square", t.s(13.0), t.foreground)).center_x(t.s(14.0)).center_y(t.s(14.0)))
                .on_press(Msg::Stop)
                .padding(8)
                .flat(Some(t.accent), t.border, t.foreground, 99.0)
        } else {
            let b = button(container(icon("arrow-up", t.s(15.0), t.primary_foreground)).center_x(t.s(14.0)).center_y(t.s(14.0)))
                .on_press_maybe(ready.then_some(Msg::Send))
                .padding(8)
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(match status {
                        button::Status::Disabled => Color { a: 0.55, ..t.primary },
                        button::Status::Pressed => t.primary_hover,
                        _ => t.primary,
                    })),
                    text_color: t.primary_foreground,
                    border: Border { radius: 99.0.into(), ..Default::default() },
                    snap: false,
                    ..Default::default()
                });
            crate::anim::hover(b, Color { a: 0.14, ..Color::WHITE }, 99.0).into()
        };
        let sep = || -> El<'a> {
            container(container(space().width(1).height(16)).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0))).padding([0, 4]).into()
        };
        let tool = |name: &'static str, msg: Msg| -> El<'a> {
            button(icon(name, t.s(16.0), t.muted_foreground)).on_press(msg).padding(7).flat(None, t.accent, t.muted_foreground, 99.0)
        };
        // The usage button. Under 20 % left (or always, if the setting says so) it shows the
        // percent left in place of the bare gauge; amber under 20 %, red under 5 %.
        let left = self.usage_left();
        let show_left = left.filter(|l| *l < 20.0 || self.settings().usage_always_show);
        let usage_ink = show_left.map(|l| crate::popups::usage_color(t, 100.0 - l)).unwrap_or(t.muted_foreground);
        let usage_face: El<'a> = match show_left {
            Some(l) => row![icon("gauge", t.s(14.0), usage_ink), text(format!("{l:.0}% left")).size(t.s(12.0)).color(usage_ink)]
                .spacing(5)
                .align_y(Alignment::Center)
                .into(),
            None => icon("gauge", t.s(16.0), usage_ink).into(),
        };
        let usage_btn: El<'a> = crate::anim::probe(
            button(usage_face).on_press(Msg::OpenPopup(PopupKind::Usage)).padding(if show_left.is_some() { [7, 10] } else { [7, 7] }).flat(None, t.accent, usage_ink, 99.0),
            |r| Msg::PillAt(PopupKind::Usage, r),
        );

        let controls = row![
            model_pill,
            sep(),
            effort_pill,
            sep(),
            access_pill,
            isolation,
            space::horizontal(),
            tool("paperclip", Msg::PickAttachments),
            usage_btn,
            // Send is the main action: keep it clear of the quiet icon buttons.
            space().width(6),
            send,
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let mut card: El<'a> = container({
            let mut body = column![].spacing(14);
            if !self.attachments.is_empty() {
                let chips = row(self.attachments.iter().enumerate().map(|(i, a)| attachment_chip(t, a, Some(i)))).spacing(6).wrap();
                body = body.push(container(chips).padding([0, 4]));
            }
            body.push(container(editor).padding([2, 4])).push(controls)
        })
            .padding(Padding { top: 14.0, right: 12.0, bottom: 12.0, left: 12.0 })
            .style(move |_| container::Style {
                background: Some(Background::Color(t.card)),
                border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 20.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.35 } else { 0.08 }), offset: Vector::new(0.0, 6.0), blur_radius: 22.0 },
                ..Default::default()
            })
            .into();
        let tier = fx::tier_for(Some(thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL)));
        let st = self.settings();
        // A turn is "heavy" at a high reasoning level or after a dozen tool calls.
        let heavy = fx::heavy_tier(tier) || self.tool_calls.get(&thread.id).copied().unwrap_or(0) >= 12;
        let quota_low = self.usage_left().is_some_and(|l| l < 20.0);
        let glow = if st.calm || !st.composer_beam { None } else { fx::pick_glow(ready, running, heavy, quota_low) };
        let glow = crate::shot::forced_glow().or(glow);
        let look = match glow {
            Some(g) => Some(fx::glow_look(g, t.dark)),
            None if st.idle_beam && !st.calm => Some(fx::idle_look(t.dark)),
            None => None,
        };
        // Always mounted, so the glow can fade in and out instead of popping.
        let beam = canvas(Beam { look, radius: 20.0 }).width(Length::Fill).height(Length::Fill);
        card = stack![card, beam].into();
        // The strip under the composer: checkout and ref, like the Electron app's.
        let branch = project.and_then(|p| self.git.get(&p.id)).and_then(|g| g.branch.clone());
        let small = |ic: &'static str, label: String| -> El<'a> {
            row![icon(ic, t.s(12.0), t.muted_foreground), text(label).size(t.s(11.0)).color(t.muted_foreground), icon("chevron-down", t.s(10.0), t.muted_foreground)]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
        };
        let strip_bg = if t.dark { crate::theme::mix_pub(t.card, Color::WHITE, 0.012) } else { t.muted };
        let strip = container(
            row![small("folder", "Current checkout".into()), space::horizontal(), small("git-branch", branch.unwrap_or_else(|| "Select ref".into()))]
                .align_y(Alignment::Center),
        )
        .padding(Padding { top: 6.0, right: 12.0, bottom: 7.0, left: 12.0 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(strip_bg)),
            border: Border { color: crate::theme::edge(strip_bg, t.border), width: 1.0, radius: iced::border::bottom(14.0) },
            ..Default::default()
        });
        let with_strip = column![card, container(strip).padding([0, 16])];
        container(container(with_strip).max_width(CONTENT_WIDTH))
            .center_x(Length::Fill)
            .padding(Padding { top: 8.0, right: 20.0, bottom: 16.0, left: 20.0 })
            .into()
    }
}

/// A small pill for an attached file. With an index it has a remove button (the composer).
fn attachment_chip<'a>(t: Tokens, a: &'a polaris_core::attachment::Attachment, remove: Option<usize>) -> El<'a> {
    let mut r = row![
        icon(if a.is_image() { "image" } else { "file-text" }, t.s(13.0), t.muted_foreground),
        text(a.name.as_str()).size(t.s(12.0)).wrapping(Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if let Some(i) = remove {
        r = r.push(
            button(icon("x", t.s(11.0), t.muted_foreground)).on_press(Msg::RemoveAttachment(i)).padding(2).flat(None, t.accent, t.muted_foreground, 99.0),
        );
    }
    container(r).padding([4, 10]).max_width(240).style(move |_| surface(t.muted, t.border, 99.0)).into()
}

/// Icon and summary words for a tool: (icon, verb, one, many).
fn tool_kind(name: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "bash" | "shell" | "exec" | "command" | "commandexecution" | "local_shell" | "bashoutput" => ("terminal", "Ran", "command", "commands"),
        "read" | "notebookread" | "view" => ("file-text", "Read", "file", "files"),
        "edit" | "multiedit" | "write" | "notebookedit" | "apply_patch" | "filechange" | "str_replace_based_edit_tool" => ("pencil", "Edited", "file", "files"),
        "grep" | "glob" | "ls" | "search" | "toolsearch" => ("search", "Ran", "search", "searches"),
        "webfetch" | "websearch" | "web_search" => ("globe", "Looked up", "page", "pages"),
        "task" | "agent" => ("sparkles", "Ran", "agent", "agents"),
        "todowrite" => ("square-pen", "Updated", "plan", "plans"),
        _ => ("wrench", "Used", "tool", "tools"),
    }
}

/// "Ran 5 commands and read 1 file" for a group of steps, with the icon of its first kind.
fn work_sentence(items: &[Message]) -> (&'static str, String) {
    let mut groups: Vec<((&'static str, &'static str, &'static str, &'static str), usize)> = vec![];
    let mut thoughts = 0;
    for m in items {
        match m {
            Message::Tool { name, .. } => {
                let k = tool_kind(name);
                // Group by phrase, not icon: "Ran 2 commands" and "Ran 1 search" stay apart.
                match groups.iter_mut().find(|(g, _)| g.1 == k.1 && g.2 == k.2) {
                    Some((_, c)) => *c += 1,
                    None => groups.push((k, 1)),
                }
            }
            Message::Thinking { .. } => thoughts += 1,
            _ => {}
        }
    }
    if groups.is_empty() {
        return ("brain", if thoughts > 1 { format!("Thought {thoughts} times") } else { "Thought".to_owned() });
    }
    let parts: Vec<String> = groups
        .iter()
        .enumerate()
        .map(|(idx, ((_, verb, one, many), c))| {
            let verb = if idx == 0 { verb.to_string() } else { verb.to_lowercase() };
            format!("{verb} {c} {}", if *c == 1 { one } else { many })
        })
        .collect();
    let sentence = match parts.len() {
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    };
    (groups[0].0.0, sentence)
}

#[cfg(test)]
mod work_tests {
    use super::*;

    fn tool(name: &str) -> Message {
        Message::Tool { id: String::new(), name: name.into(), summary: String::new(), output: None, is_error: false }
    }

    #[test]
    fn sentence_groups_kinds_in_order() {
        let items = vec![tool("Bash"), tool("Read"), tool("Bash"), Message::Thinking { text: "x".into() }];
        assert_eq!(work_sentence(&items), ("terminal", "Ran 2 commands and read 1 file".to_owned()));
        let items = vec![tool("Edit"), tool("Grep"), tool("Write")];
        assert_eq!(work_sentence(&items).1, "Edited 2 files and ran 1 search");
        assert_eq!(work_sentence(&[Message::Thinking { text: "x".into() }]).1, "Thought");
    }
}

/// A small Copy button; shows "Copied" while `text` is the last thing copied.
fn copy_button<'a>(t: Tokens, text_to_copy: &str, copied: Option<&str>, label: &'static str) -> El<'a> {
    let done = copied == Some(text_to_copy);
    let (ic, word) = if done { ("check", "Copied") } else { ("copy", label) };
    button(row![icon(ic, t.s(12.0), t.muted_foreground), text(word).size(t.s(11.0)).color(t.muted_foreground)].spacing(4).align_y(Alignment::Center))
        .on_press(Msg::CopyText(text_to_copy.to_owned()))
        .padding([3, 7])
        .flat(None, t.accent, t.muted_foreground, 6.0)
        .into()
}

/// Markdown in replies: links open, and every code block gets its own Copy button.
struct CopyViewer<'b> {
    t: Tokens,
    copied: Option<&'b str>,
}

impl<'a, 'b: 'a> markdown::Viewer<'a, Msg> for CopyViewer<'b> {
    fn on_link_click(url: markdown::Uri) -> Msg {
        Msg::LinkClicked(url)
    }

    fn code_block(&self, settings: markdown::Settings, language: Option<&'a str>, code: &'a str, lines: &'a [markdown::Text]) -> El<'a> {
        let t = self.t;
        let head = row![
            text(language.unwrap_or("").to_owned()).size(t.s(11.0)).color(t.muted_foreground).font(Font::MONOSPACE),
            space::horizontal(),
            copy_button(t, code.trim_end_matches('\n'), self.copied, "Copy"),
        ]
        .align_y(Alignment::Center);
        column![head, markdown::code_block(settings, lines, Self::on_link_click)].spacing(2).into()
    }
}
