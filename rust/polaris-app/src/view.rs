//! Drawing. Colors come from `Tokens` (copied from the web UI's CSS tokens).
//! Layout follows the Electron app: gradient sidebar header, thread cards,
//! centered chat column, floating composer card, floating project panel.

use crate::app::*;
use crate::beam::Beam;
use crate::bot::{Mood, Tone};
use crate::orb::Orb;
use crate::fx;
use crate::icons::icon;
use crate::theme::{Tokens, oklch};
use iced::widget::{
    Column, button, canvas, column, container, markdown, mouse_area, pick_list, row, space, stack,
    text_editor, text_input,
};
use crate::uifont::{Wrapping, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Vector};
use polaris_core::model::*;

pub const SIDEBAR_WIDTH: f32 = 270.0;
const CONTENT_WIDTH: f32 = 730.0;

/// Electron marks the inline project menu with a dotted underline.
struct ProjectUnderline(Color, bool);

impl canvas::Program<Msg> for ProjectUnderline {
    type State = ();

    fn draw(&self, _: &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: iced::Rectangle, cursor: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let y = bounds.height - 2.0;
        if self.1 || cursor.is_over(bounds) {
            frame.fill_rectangle(iced::Point::new(0.0, y), iced::Size::new(bounds.width, 1.0), self.0);
        } else {
            let ink = Color { a: 0.4, ..self.0 };
            for x in (1..bounds.width as usize).step_by(4) {
                frame.fill(&canvas::Path::circle(iced::Point::new(x as f32, y), 1.0), ink);
            }
        }
        vec![frame.into_geometry()]
    }
}

pub type El<'a> = Element<'a, Msg>;

/// Markdown in the theme's colors (the default paints inline code black).
pub fn md_style(t: Tokens) -> markdown::Style {
    let mut style = markdown::Style::from(&t.iced_theme());
    style.font = crate::uifont::current();
    style.inline_code_highlight.background = Background::Color(Color { a: 0.08, ..t.foreground });
    style.inline_code_color = t.foreground;
    style.link_color = t.primary_text;
    style
}

/// A dialog or menu card over a backdrop that closes it: clicks on the card's
/// own blank parts stop here instead of falling through to the backdrop.
pub fn solid<'a>(card: impl Into<El<'a>>) -> El<'a> {
    iced::widget::mouse_area(card).on_press(Msg::Nothing).on_right_press(Msg::Nothing).into()
}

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
    crate::mascot::face(crate::bot::ORBIE_SHAPE, Tone::orbie(t.dark), size, mood, live, 0x0b1e)
}

/// A project's own bot: shape (`botLook.ts`) and color (`projectIdentity.ts`) from its name.
pub fn project_bot<'a>(t: Tokens, name: &str, size: f32, mood: Mood, live: bool) -> El<'a> {
    tinted_bot(t, name, size, mood, live, None)
}

/// A project's bot that takes the running turn's effort colour while it works.
pub fn tinted_bot<'a>(t: Tokens, name: &str, size: f32, mood: Mood, live: bool, tier: Option<Tone>) -> El<'a> {
    let tone = tier.filter(|_| mood == Mood::Working).unwrap_or_else(|| Tone::project(name, t.dark));
    crate::mascot::face(crate::beam::shape_for(name) as usize, tone, size, mood, live, crate::bot::seed_of(name))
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

pub fn provider_glyph<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    crate::icons::provider_logo(crate::pages::logo_id(p), t.s(13.0), t)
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
/// Offset for a whole turn's fold toggle in `expanded` (2_000_000 is the panel's steps).
const TURN_KEY: usize = 3_000_000;

fn is_work(m: &Message) -> bool {
    matches!(m, Message::Tool { .. } | Message::Thinking { .. })
}

/// The parts of a turn (`lo..hi`, after its prompt) a folded turn hides: everything but its latest
/// step or message (its last answer once finished), file changes and errors.
fn folded_away(msgs: &[Message], lo: usize, hi: usize, finished: bool) -> Vec<std::ops::Range<usize>> {
    let mut units = Vec::new();
    let mut i = lo;
    while i < hi {
        let mut j = i + 1;
        if is_work(&msgs[i]) {
            while j < hi && is_work(&msgs[j]) {
                j += 1;
            }
        }
        if !matches!(msgs[i], Message::Worked { .. }) {
            units.push(i..j);
        }
        i = j;
    }
    let answer = finished.then(|| units.iter().rposition(|u| matches!(msgs[u.start], Message::Assistant { .. }))).flatten();
    let Some(keep) = answer.or(units.len().checked_sub(1)) else { return units };
    units
        .into_iter()
        .enumerate()
        .filter(|(k, u)| *k != keep && !matches!(msgs[u.start], Message::Changes { .. } | Message::Error { .. }))
        .map(|(_, u)| u)
        .collect()
}

/// Whether a folded group of steps (`..hi`) already shows the thread's latest thought: an open one
/// lists it, and a running one's single line shows its last step.
fn shows_thought(latest: usize, hi: usize, open: bool, running: bool) -> bool {
    open || (running && latest + 1 == hi)
}

impl App {
    /// The window: the page, with every text field's Ctrl+V reading the system clipboard.
    pub fn window_view(&self) -> El<'_> {
        crate::fields::root(self.view())
    }

    pub fn view(&self) -> El<'_> {
        let t = self.tokens();
        crate::mascot::set(self.settings().mascot);
        if self.companion.studio { return self.star_view(t); }
        // Transparent mode: the page and the sidebar let the desktop through; what opens over them stays solid.
        let glass = self.glass();
        let page_t = glass.map_or(t, |solid| t.glass(solid));
        let side = match self.page {
            Page::Chat | Page::Dashboard | Page::Workspace | Page::Tools | Page::Skills | Page::Usage | Page::Import | Page::PullRequests => self.sidebar(page_t),
            Page::Settings(s) => self.settings_sidebar(page_t, s),
        };
        let main = match self.page {
            Page::Dashboard => self.with_bar(page_t, "Home", self.dashboard_page(page_t)),
            Page::Workspace => self.with_bar(page_t, "Workspace", self.workspace_page(page_t)),
            Page::Tools => self.with_bar(page_t, "Tools", self.tools_page(page_t)),
            Page::Skills => self.with_bar(page_t, "Tools / Skills", self.skills_page(page_t)),
            Page::Usage => self.with_bar(page_t, "Tools / Usage", self.usage_page(page_t)),
            Page::Import => self.with_bar(page_t, "Tools / Import", self.import_page(page_t)),
            Page::PullRequests => self.with_bar(page_t, "Tools / Pull requests", self.pulls_page(page_t)),
            Page::Chat => self.chat_pane(page_t),
            Page::Settings(s) => self.with_bar(page_t, &format!("Settings / {}", s.label()), self.settings_page(page_t, s)),
        };
        let frame_bg = if t.dark { Color::from_rgb8(0x07, 0x07, 0x0a) } else { Color::from_rgb8(0xe9, 0xe9, 0xec) };
        // With a picture behind the window the sidebar turns to glass and the
        // page lets it through.
        let backdrop = self.backdrop();
        crate::anim::set_veils(backdrop.is_none() && glass.is_none());
        // Pages fade and rise in when you switch (`key` changes).
        let page_key = key_of(&(format!("{:?}", self.page), if self.page == Page::Chat { self.active_thread.clone() } else { None }));
        let inner = crate::cover::WINDOW_RADIUS - 1.0;
        let main: El<'_> = crate::anim::reveal(main, t.background, inner).rise(6.0).duration(0.22).key(page_key).into();
        let side_key = key_of(&matches!(self.page, Page::Settings(_)));
        let side: El<'_> = crate::anim::reveal(side, t.sidebar, inner).rise(4.0).duration(0.2).key(side_key).into();
        let page_bg = if backdrop.is_some() { Color::TRANSPARENT } else { Color { a: glass.unwrap_or(1.0), ..t.background } };
        // One rounded window, the sidebar and the main area side by side with a
        // hairline between them, as in the Electron app.
        let side_bg = self.sidebar_bg(t);
        // A bar along the window's left edge: its outer corners follow the window's, 1 px inside the
        // border; its inner edge is straight with a hairline, as in the Electron app. (No shadow: iced
        // cannot clip one, and it haloed the window's left corners.)
        let side_panel = container(side).width(SIDEBAR_WIDTH).height(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(side_bg)),
            border: Border { radius: iced::border::Radius { top_left: inner, bottom_left: inner, top_right: 0.0, bottom_right: 0.0 }, ..Default::default() },
            text_color: Some(t.foreground),
            ..Default::default()
        });
        let divider = container(space().width(1)).height(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0));
        let main_panel = container(main).width(Length::Fill).height(Length::Fill);
        let _ = frame_bg;
        let base = container(row![side_panel, divider, main_panel])
            .padding(1)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(page_bg)),
                border: Border { color: crate::theme::edge(t.background, t.input), width: 1.0, radius: crate::cover::WINDOW_RADIUS.into() },
                text_color: Some(t.foreground),
                ..Default::default()
            });
        let mut layers = match backdrop {
            Some(picture) => {
                let picture = iced::widget::image(picture.clone()).width(Length::Fill).height(Length::Fill).content_fit(iced::ContentFit::Cover).border_radius(crate::cover::WINDOW_RADIUS);
                let veil = Color { a: self.settings().background_dim as f32 / 100.0, ..t.background };
                let scrim = container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(veil, Color::TRANSPARENT, crate::cover::WINDOW_RADIUS));
                stack![picture, scrim, base]
            }
            None => stack![base],
        };
        if let Some(menu) = &self.menu {
            layers = layers.push(self.menu_overlay(t, menu));
        }
        if let Some(menu) = &self.thread_menu {
            layers = layers.push(self.thread_menu_overlay(t, menu));
        }
        // Dialogs: hidden for the one frame the window is captured, then over a blurred copy of it.
        let capturing = matches!(self.frost, Frost::Capturing);
        if let Frost::Open { since, picture } = &self.frost {
            let dim = Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.38 } else { 0.22 });
            // Over a see-through window the blurred copy would show the sharp page through it: dim only.
            layers = layers.push(crate::anim::scrim(dim, picture.clone().filter(|_| glass.is_none()), *since));
        }
        if let Some(a) = self.add.as_ref().filter(|_| !capturing) {
            layers = layers.push(self.add_project_overlay(t, a));
        }
        if let Some(np) = self.new_pull.as_ref().filter(|_| !capturing) {
            layers = layers.push(self.new_pull_overlay(t, np));
        }
        if let Some(pop) = &self.popup {
            layers = layers.push(self.popup_overlay(t, pop));
        }
        if let Some(d) = self.diff.as_ref().filter(|_| !capturing) {
            layers = layers.push(self.diff_overlay(t, d));
        }
        if self.fresh_open && !capturing {
            layers = layers.push(self.fresh_overlay(t));
        }
        if self.drop_hover && self.page == Page::Chat && self.active_thread.is_some() {
            layers = layers.push(self.drop_overlay(t));
        }
        if let Some(p) = self.palette.as_ref().filter(|_| !capturing) {
            layers = layers.push(self.palette_overlay(t, p));
        }
        if let Some((note, n)) = &self.toast {
            let pill = container(row![icon("check", t.s(13.0), t.success), text(note.clone()).size(t.s(12.0)).wrapping(Wrapping::None)].spacing(8).align_y(Alignment::Center))
                .padding([8, 14])
                .style(move |_| container::Style {
                    background: Some(Background::Color(popup_bg(t))),
                    border: Border { color: crate::theme::edge(popup_bg(t), t.border), width: 1.0, radius: 99.0.into() },
                    shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.3), offset: Vector::new(0.0, 6.0), blur_radius: 18.0 },
                    ..Default::default()
                });
            let pill = crate::anim::reveal(pill, popup_bg(t), 99.0).rise(10.0).key(*n);
            layers = layers.push(container(pill).align_bottom(Length::Fill).center_x(Length::Fill).padding(Padding { bottom: 28.0, ..Padding::ZERO }));
        }
        layers.push(resize_edges()).into()
    }

    /// The sidebar's color (see-through over a background picture and in transparent mode, where
    /// it lies over the page color and only deepens it).
    pub fn sidebar_bg(&self, t: Tokens) -> Color {
        if let Some(solid) = self.glass() {
            return Color { a: solid * 0.5, ..t.sidebar };
        }
        if self.backdrop().is_some() { Color { a: 0.72, ..t.sidebar } } else { t.sidebar }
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
        // "Tools / Usage": a breadcrumb, as in the web app's header.
        let parts: Vec<&str> = title.split(" / ").collect();
        let mut left = iced::widget::Row::new().spacing(10).align_y(Alignment::Center);
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let label = text((*part).to_owned()).size(t.s(13.0)).color(if last { t.foreground } else { t.muted_foreground });
            if i > 0 {
                left = left.push(text("/").size(t.s(13.0)).color(t.muted_foreground));
            }
            left = match *part {
                "Tools" if !last => left.push(button(label).on_press(Msg::GoTools).padding([2, 4]).flat(None, t.accent, t.muted_foreground, 6.0)),
                _ => left.push(container(label).padding([2, 4])),
            };
        }
        let left = left.into();
        column![self.bar(t, left, space().into()), body].into()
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
                option("scroll-text", "Start with /init", "The agent studies the project and writes it into CLAUDE.md first.", Fresh::Init),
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
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill)).on_press(Msg::FreshClose),
            container(crate::anim::reveal(solid(card), popup_bg(t), 16.0).pop()).center(Length::Fill)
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
            lines = lines.push(text(l.to_owned()).size(t.s(12.0)).font(crate::uifont::code_font()).color(color));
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
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill)).on_press(Msg::CloseDiff),
            container(crate::anim::reveal(solid(card), t.card, 14.0).pop()).center(Length::Fill).padding(40)
        ]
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
                item(if p.isolated { "Turn isolation off".into() } else { "Isolate this project".into() }, Msg::Isolate(id.clone(), !p.isolated), false),
                item("Copy path".into(), Msg::CopyPath(id.clone()), false),
                item("Open folder".into(), Msg::OpenFolder(id.clone()), false),
                item("Terminal".into(), Msg::OpenTerminal(id.clone()), false),
                item("Create pull request…".into(), Msg::NewPull(crate::new_pull::NewPullMsg::Open(Some(id.clone()))), false),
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
                crate::fields::input("Project name", name, Msg::RenameInput, |i| {
                    i.font(crate::uifont::current()).on_submit(Msg::RenameSubmit).size(t.s(13.0)).padding(6).style(move |_, s| input_style(t, s))
                }),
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
        let placed = container(crate::anim::reveal(solid(popup), veil, 10.0)).padding(Padding {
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
                row![crate::icons::logo(t.s(28.0), false), text("Polaris").size(t.s(24.0))].spacing(8).align_y(Alignment::Center),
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
            tinted_bot(t, pname, t.s(26.0), mood, !calm, effort_tone(t, Some(thread.level()))),
            text(ellipsize(pname, 20)).size(t.s(14.0)).color(t.muted_foreground),
            text("/").size(t.s(13.0)).color(t.muted_foreground),
            // An added agent shows its thread's title.
            text(self.thread(self.store.state.lead_of(&thread.id)).map_or(thread.title.as_str(), |l| l.title.as_str())).size(t.s(14.0)).wrapping(Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into();
        let right: El<'_> = row![
            button(
                row![icon("bot", t.s(14.0), t.muted_foreground), text("Add agent").size(t.s(12.0)).color(t.muted_foreground)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            )
            .on_press(Msg::ToggleAddAgent)
            .padding([6, 10])
            .flat(self.adding_agent.then_some(t.accent), t.accent, t.muted_foreground, 8.0),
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
        if self.settings().mascot == polaris_core::model::Mascot::Orbie && running && !self.settings().calm {
            let thinking = matches!(thread.messages.last(), Some(Message::Thinking { .. }));
            let (look, word) = self.thread_orb(thread, thinking);
            let tier = fx::tier_for(Some(thread.level()));
            let ink = fx::look(tier, t.dark)
                .and_then(|l| if l.rainbow { Some(fx::hsl(300.0, 0.95, 0.62)) } else { l.palette.first().copied() })
                .unwrap_or(t.primary_text);
            msgs = msgs.push(crate::anim::reveal(
                row![
                    canvas(Orb { look, color: ink, speed: 1.0 }).width(t.s(20.0)).height(t.s(20.0)),
                    crate::anim::shimmer(text(word).size(t.s(13.0)), t.muted_foreground),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                t.background,
                0.0,
            ));
        }
        if thread.messages.is_empty() {
            // A new thread: the question and the composer sit together in the middle.
            let computer = project.is_some_and(|p| p.computer);
            let movable = self.store.state.movable_draft(&thread.id) && !running;
            let size = t.s(if self.chat_width() < t.s(620.0) { 24.0 } else { 30.0 });
            let picker = |label: String, font_size: f32| -> El<'_> {
                let open = self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::DraftProject);
                let underline = canvas(ProjectUnderline(t.foreground, open)).width(Length::Fill).height(Length::Fill);
                let title = text(label).size(font_size).wrapping(Wrapping::None);
                let trigger = button(stack![title, underline])
                    .padding(0).on_press(Msg::OpenPopup(PopupKind::DraftProject))
                    .flat(None, Color::TRANSPARENT, t.foreground, 4.0);
                crate::anim::probe(trigger, |r| Msg::PillAt(PopupKind::DraftProject, r))
            };
            let question: El<'_> = if computer {
                text("What should we work on?").size(size).into()
            } else {
                let prefix = if calm { "What’s next in" } else { "What should we build in" };
                let name = ellipsize(pname, 16);
                let project_name: El<'_> = if movable { picker(name, size) } else { text(name).size(size).into() };
                let end = row![project_name, text("?").size(size)].spacing(0).align_y(Alignment::Center);
                let required = (prefix.chars().count() + pname.chars().count().min(16)) as f32 * size * 0.56 + 100.0;
                if self.chat_width() < required {
                    column![text(prefix).size(size), end].spacing(4).align_x(Alignment::Center).into()
                } else {
                    row![text(prefix).size(size), end].spacing(7).align_y(Alignment::Center).into()
                }
            };
            let below: El<'_> = if thread.seed.is_some() {
                text("A summary of the earlier chat goes with your first message").size(t.s(13.0)).color(t.muted_foreground).into()
            } else if !movable {
                space().height(0).into()
            } else if computer {
                picker("Choose a project".into(), t.s(14.0))
            } else {
                button(text("or start without a project").size(t.s(14.0)))
                    .on_press(Msg::ComputerThread(true)).padding([3, 8])
                    .flat(None, t.accent, t.muted_foreground, 7.0).into()
            };
            let heading = column![question, below]
            .spacing(8)
            .align_x(Alignment::Center);
            let center = column![self.hero_pet(t, thread)].spacing(22).align_x(Alignment::Center);
            let center = center.push(crate::anim::reveal(heading, t.background, 0.0).rise(10.0).duration(0.3));
            let center = column![
                center,
                container(self.composer(t, thread, project, running)).width(Length::Fill),
            ]
            .spacing(22)
            .align_x(Alignment::Center);
            let main: El<'_> = container(center).center(Length::Fill).padding(Padding { bottom: 60.0, ..Padding::ZERO }).into();
            let main: El<'_> = match self.crew_strip(t, thread) {
                Some(strip) => column![strip, main].into(),
                None => main,
            };
            return column![top, self.beside_panel(t, thread, project, main)].into();
        }
        let feed = container(smooth(
            t,
            container(container(msgs.padding([20, 20])).max_width(CONTENT_WIDTH)).center_x(Length::Fill),
            key_of(&thread.id),
            true,
        ))
        .height(Length::Fill);

        let mut main = Column::new();
        if let Some(strip) = self.crew_strip(t, thread) {
            main = main.push(strip);
        }
        let main: El<'_> = main.push(feed).push(self.perched(t, thread, running, self.composer(t, thread, project, running))).into();
        column![top, self.beside_panel(t, thread, project, main)].into()
    }

    /// Roughly how wide the chat column is, beside the sidebar and the project panel.
    fn chat_width(&self) -> f32 {
        let panel = if self.settings().show_right_panel { crate::panel::WIDTH + 14.0 } else { 0.0 };
        self.window.width - SIDEBAR_WIDTH - panel
    }

    /// The chat with the project panel docked on its right, when the panel is on.
    fn beside_panel<'a>(&'a self, t: Tokens, thread: &'a Thread, project: Option<&'a Project>, main: El<'a>) -> El<'a> {
        let main = container(main).width(Length::Fill).height(Length::Fill);
        match project.filter(|_| self.settings().show_right_panel) {
            Some(p) => row![
                main,
                container(crate::anim::reveal(self.project_panel(t, p, thread), t.card, 16.0).rise(6.0))
                    .height(Length::Fill)
                    .padding(Padding { top: 4.0, right: 14.0, bottom: 14.0, left: 0.0 }),
            ]
            .into(),
            None => main.into(),
        }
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
        let mut i = start;
        // The latest thought stays in sight, however much is folded, until there is a newer one.
        let latest = thread.messages.iter().rposition(|m| matches!(m, Message::Thinking { .. }));
        // Ranges of the current turn folded out of sight.
        let mut hide: Vec<std::ops::Range<usize>> = Vec::new();
        while i < n {
            let m = &thread.messages[i];
            // A turn starts after its prompt: fold it to its latest step or message (its answer once done).
            if !matches!(m, Message::User { .. }) && (i == start || matches!(thread.messages[i - 1], Message::User { .. })) {
                let hi = thread.messages[i..].iter().position(|m| matches!(m, Message::User { .. })).map_or(n, |p| i + p);
                let turn = &thread.messages[i..hi];
                let secs = turn.iter().find_map(|m| if let Message::Worked { secs } = m { Some(*secs) } else { None });
                let folded = folded_away(&thread.messages, i, hi, secs.is_some());
                let open = self.expanded.contains(&(thread.id.clone(), TURN_KEY + i));
                let toggle = Msg::ToggleWork(thread.id.clone(), TURN_KEY + i);
                let chevron = icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground);
                if let Some(secs) = secs.filter(|_| !folded.is_empty() || turn.iter().any(is_work)) {
                    let label = if secs >= 60 { format!("Worked for {}m {}s", secs / 60, secs % 60) } else { format!("Worked for {secs}s") };
                    msgs = msgs.push(
                        column![
                            button(row![text(label).size(t.s(12.0)).color(t.muted_foreground), chevron].spacing(4).align_y(Alignment::Center))
                                .on_press(toggle)
                                .padding([3, 8])
                                .flat(None, t.accent, t.muted_foreground, 8.0),
                            container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)),
                        ]
                        .spacing(8),
                    );
                } else if secs.is_none() && !folded.is_empty() {
                    let k = folded.len();
                    let label = if open { "Hide earlier steps".to_owned() } else { format!("{k} earlier step{}", if k == 1 { "" } else { "s" }) };
                    msgs = msgs.push(
                        button(row![text(label).size(t.s(11.0)).color(t.muted_foreground), chevron].spacing(4).align_y(Alignment::Center))
                            .on_press(toggle)
                            .padding([2, 8])
                            .flat(None, t.accent, t.muted_foreground, 8.0),
                    );
                }
                hide = if open { Vec::new() } else { folded };
            }
            if hide.iter().any(|r| r.contains(&i)) {
                if latest == Some(i) {
                    msgs = msgs.push(self.thought(t, thread, i));
                }
                i += 1;
                continue;
            }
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
                if let Some(k) = latest.filter(|k| (i..j).contains(k) && !shows_thought(*k, j, open, secs.is_none())) {
                    msgs = msgs.push(self.thought(t, thread, k));
                }
                if secs.is_some() {
                    let mut block = Column::new().spacing(8);
                    block = block.push(self.work_summary(t, items, open, toggle));
                    if open {
                        block = block.push(crate::anim::grow(self.work_list(t, thread, i, items)));
                    }
                    msgs = msgs.push(block);
                } else {
                    // Still running: one small, dim line with what it is doing now; a click lists every step.
                    let mut block = Column::new().spacing(4).push(self.work_now(t, items, open, toggle));
                    if open {
                        block = block.push(self.work_list(t, thread, i, items));
                    }
                    msgs = msgs.push(block);
                }
                i = j;
                continue;
            }
            if !matches!(m, Message::Worked { .. }) {
                let mut el = self.message(t, &thread.id, m, cache.and_then(|c| c.get(i)).and_then(|c| c.as_ref()));
                // A prompt that got no answer can be copied to send again.
                if let Message::User { text: s, .. } = m {
                    if !s.is_empty() && send_failed(&thread.messages, i) {
                        el = column![el, row![space::horizontal(), copy_button(t, s, self.copied.as_deref(), "Copy")]].spacing(4).into();
                    }
                }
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
                    text(label).size(t.s(13.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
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
        // Long commands and thoughts go on to the next lines instead of running under the counter.
        let detail = clip_chars(&detail, 600);
        button(
            row![
                icon(ic, t.s(11.0), dim),
                text(what).size(t.s(11.0)).color(dim),
                text(detail).size(t.s(11.0)).font(crate::uifont::code_font()).color(Color { a: dim.a * 0.85, ..dim }).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                text(if more > 0 { format!("+{more}") } else { String::new() }).size(t.s(10.0)).color(dim),
                icon(if open { "chevron-down" } else { "chevron-right" }, t.s(10.0), dim),
            ]
            .spacing(6)
            .align_y(Alignment::Start),
        )
        .on_press(toggle)
        .padding([2, 8])
        .width(Length::Fill)
        .flat(None, t.accent, dim, 6.0)
    }

    /// Every step of a group: compact rows, thinking folded to one line.
    fn work_list<'a>(&'a self, t: Tokens, thread: &'a Thread, start: usize, items: &'a [Message]) -> El<'a> {
        let mut list = Column::new().spacing(2).padding(Padding { top: 0.0, right: 0.0, bottom: 0.0, left: 10.0 });
        for (k, m) in items.iter().enumerate() {
            let el: El<'a> = match m {
                // Only the turn's latest thought shows; the older ones open under it.
                Message::Thinking { .. } => {
                    if turn_thoughts(&thread.messages, start + k).last() != Some(&(start + k)) {
                        continue;
                    }
                    self.thought(t, thread, start + k)
                }
                Message::Tool { name, summary, output, is_error, .. } => {
                    let status: El<'a> = match (output, is_error) {
                        (None, _) => text("…").size(t.s(11.0)).color(t.muted_foreground).into(),
                        (Some(_), true) => text("failed").size(t.s(11.0)).color(t.error).into(),
                        (Some(_), false) => text("✓").size(t.s(11.0)).color(t.primary_text).into(),
                    };
                    row![
                        icon(tool_kind(name).0, t.s(12.0), t.muted_foreground),
                        text(name.as_str()).size(t.s(12.0)).color(t.foreground),
                        text(summary.as_str()).size(t.s(12.0)).font(crate::uifont::code_font()).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                        status,
                    ]
                    .spacing(8)
                    .align_y(Alignment::Start)
                    .padding([3, 8])
                    .into()
                }
                other => self.message(t, &thread.id, other, None),
            };
            list = list.push(crate::anim::reveal(el, t.background, 6.0).rise(4.0));
        }
        list.into()
    }

    /// The thinking line for the message at `idx`, with the turn's earlier thoughts under it.
    fn thought<'a>(&'a self, t: Tokens, thread: &'a Thread, idx: usize) -> El<'a> {
        let words = |k: usize| if let Message::Thinking { text } = &thread.messages[k] { text.as_str() } else { "" };
        let older = turn_thoughts(&thread.messages, idx).into_iter().filter(|k| *k < idx).map(words).collect();
        self.thinking_line(t, &thread.id, idx, words(idx), older)
    }

    /// The model's latest thinking, folded to one line; a click opens its full text and the turn's older thoughts.
    fn thinking_line<'a>(&'a self, t: Tokens, thread_id: &str, idx: usize, s: &'a str, older: Vec<&'a str>) -> El<'a> {
        let key = (thread_id.to_owned(), THINK_KEY + idx);
        let open = self.expanded.contains(&key);
        let preview: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
        let head = button(
            row![
                icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground),
                text("Thinking").size(t.s(12.0)).color(t.muted_foreground),
                text(if open { String::new() } else { clip_chars(&preview, 240) }).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::WordOrGlyph),
                text(if older.is_empty() || open { String::new() } else { format!("+{} earlier", older.len()) }).size(t.s(10.0)).color(Color { a: 0.7, ..t.muted_foreground }),
            ]
            .spacing(6)
            .align_y(Alignment::Start),
        )
        .on_press(Msg::ToggleWork(thread_id.to_owned(), THINK_KEY + idx))
        .padding([3, 8])
        .width(Length::Fill)
        .flat(None, t.accent, t.muted_foreground, 8.0);
        if open {
            let dim = Color { a: t.muted_foreground.a * 0.7, ..t.muted_foreground };
            let mut col = column![head].spacing(6);
            for o in older {
                col = col.push(container(text(o.trim()).size(t.s(12.0)).color(dim)).padding([0, 8]));
                col = col.push(container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)));
            }
            col.push(container(text(s.trim()).size(t.s(12.0)).color(t.muted_foreground)).padding([0, 8])).into()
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
                            text(f.path.clone()).size(t.s(12.0)).font(crate::uifont::code_font()).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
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
                            markdown::Settings::with_text_size(t.s(14.0), md_style(t))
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
                        text(name.as_str()).size(t.s(12.0)).font(crate::uifont::code_font()),
                        text(summary.as_str()).size(t.s(12.0)).font(crate::uifont::code_font()).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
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
            .placeholder(self.composer_hint(thread))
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
        let editor = crate::fields::editor(editor, &format!("composer:{}", thread.id), &self.editor, Msg::Editor);

        // A narrow chat (the project panel is open) keeps the icons and drops labels, so Send stays in view.
        let width = self.chat_width();
        let model_pill = self.tune_pill(t, thread, width < 640.0);
        let access_pill = crate::popups::pill(
            t,
            icon(crate::popups::access_icon_name(thread.access), t.s(14.0), t.muted_foreground).into(),
            if width < 780.0 { String::new() } else { thread.access.label().to_owned() },
            PopupKind::Access,
            false,
        );
        let isolated = project.is_some_and(|p| p.isolated);
        let elsewhere = project.filter(|p| p.remote.is_some()).map(|p| self.location(p));
        let ink = if isolated { t.primary_text } else { t.muted_foreground };
        let mut isolation = button(
            // With the project panel open the chat gets narrow: then only the shield shows.
            row![icon("shield", t.s(14.0), ink)]
                .push((width >= 900.0).then(|| text(if isolated { "Isolated" } else { "Not isolated" }).size(t.s(13.0)).color(ink).wrapping(Wrapping::None)))
                .spacing(6)
                .align_y(Alignment::Center),
        )
        .padding([6, 10]);
        if let Some(p) = project {
            isolation = isolation.on_press(Msg::Isolate(p.id.clone(), !isolated));
        }
        let isolation: El<'a> = isolation.flat(None, t.accent, ink, 10.0);
        // A remote project shows where it runs in that place.
        let isolation: El<'a> = match elsewhere {
            Some(at) => row![icon("link", t.s(14.0), t.primary_text), text(crate::view::ellipsize(&at, 34)).size(t.s(12.0)).color(t.primary_text).wrapping(Wrapping::None)]
                .spacing(6)
                .align_y(Alignment::Center)
                .padding([0, 8])
                .into(),
            None => isolation,
        };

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
            access_pill,
            isolation,
            space::horizontal(),
            if self.settings().snapshots { tool("camera", Msg::Snap(crate::snapshots::SnapMsg::Take(polaris_core::snapshot::Mode::Region))) } else { space().width(0).into() },
            tool("paperclip", Msg::PickAttachments),
            usage_btn,
            // Send is the main action: keep it clear of the quiet icon buttons.
            space().width(6),
            send,
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        const COMPOSER_RADIUS: f32 = 24.0;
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
                border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: COMPOSER_RADIUS.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, if t.dark { 0.35 } else { 0.08 }), offset: Vector::new(0.0, 6.0), blur_radius: 22.0 },
                ..Default::default()
            })
            .into();
        let tier = fx::tier_for(Some(thread.level()));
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
        let beam = canvas(Beam { look, radius: COMPOSER_RADIUS }).width(Length::Fill).height(Length::Fill);
        card = stack![card, beam].into();
        // The strip under the composer: checkout and ref, like the Electron app's.
        let branch = project.and_then(|p| self.git.get(&p.id)).and_then(|g| g.branch.clone());
        let small = |ic: &'static str, label: String| -> El<'a> {
            row![icon(ic, t.s(12.0), t.muted_foreground), text(label).size(t.s(12.0)).color(t.muted_foreground)]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
        };
        let strip_bg = if t.dark { Color { a: t.card.a, ..crate::theme::mix_pub(t.card, Color::WHITE, 0.012) } } else { t.muted };
        let strip = container(
            row![small("folder", if thread.worktree.is_some() { "Worktree" } else { "Current checkout" }.into()), space::horizontal(), small("git-branch", ellipsize(&branch.unwrap_or_else(|| "No branch".into()), 35))]
                .align_y(Alignment::Center),
        )
        .padding(Padding { top: 6.0, right: 12.0, bottom: 7.0, left: 12.0 })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(strip_bg)),
            border: Border { color: crate::theme::edge(strip_bg, t.border), width: 1.0, radius: iced::border::bottom(14.0) },
            ..Default::default()
        });
        let mut with_strip = column![card, container(strip).padding([0, 16])];
        if !running && self.out_of_usage() {
            with_strip = column![self.limit_bar(t, thread), space().height(8), with_strip];
        }
        container(container(with_strip).max_width(CONTENT_WIDTH))
            .center_x(Length::Fill)
            .padding(Padding { top: 8.0, right: 20.0, bottom: 16.0, left: 20.0 })
            .into()
    }
}

impl App {
    /// Over the composer once the thread's usage ran out: when it resets, and Continue.
    fn limit_bar<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let reset = self
            .limits_for(thread.provider, thread.model.as_deref())
            .into_iter()
            .filter(|w| w.used >= 100.0)
            .filter_map(|w| w.resets_at)
            .max()
            .filter(|at| *at > now_secs());
        let line = match reset {
            Some(at) => format!("Usage limit reached · resets in {}", crate::popups::ago_long(at - now_secs())),
            None => "Usage limit reached. Continue once it has reset.".to_owned(),
        };
        let go = button(row![icon("play", t.s(13.0), t.primary_foreground), text("Continue").size(t.s(12.0)).color(t.primary_foreground)].spacing(6).align_y(Alignment::Center))
            .on_press(Msg::ContinueAfterLimit)
            .padding([5, 12])
            .flat(Some(t.primary), t.primary, t.primary_foreground, 99.0);
        container(row![icon("gauge", t.s(14.0), t.warning), text(line).size(t.s(12.0)).width(Length::Fill), go].spacing(10).align_y(Alignment::Center))
            .padding([8, 12])
            .width(Length::Fill)
            .style(move |_| surface(t.card, t.border, 14.0))
            .into()
    }
}

/// A small pill for an attached file. With an index it has a remove button (the composer).
fn attachment_chip<'a>(t: Tokens, a: &'a polaris_core::attachment::Attachment, remove: Option<usize>) -> El<'a> {
    if a.is_image() && a.path.is_file() {
        // The picture itself: large in the conversation, small while composing.
        let side = if remove.is_some() { 64.0 } else { 220.0 };
        let mut picture = iced::widget::image(iced::widget::image::Handle::from_path(&a.path)).border_radius(10.0);
        picture = if remove.is_some() { picture.width(side).height(side).content_fit(iced::ContentFit::Cover) } else { picture.width(iced::Length::Shrink).height(iced::Length::Fixed(side)).content_fit(iced::ContentFit::Contain) };
        let Some(i) = remove else { return picture.into() };
        let close = button(icon("x", t.s(11.0), Color::WHITE)).on_press(Msg::RemoveAttachment(i)).padding(3).flat(Some(Color::from_rgba(0.0, 0.0, 0.0, 0.6)), Color::BLACK, Color::WHITE, 99.0);
        return stack![picture, container(close).padding(3).align_right(side)].width(side).height(side).into();
    }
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
/// Gives every inline code span (it has a highlight) a link that copies its text, and keeps its own colour.
fn copyable_spans(spans: &[iced::advanced::text::Span<'static, markdown::Uri>], code_ink: Color) -> Vec<iced::advanced::text::Span<'static, markdown::Uri>> {
    spans
        .iter()
        .cloned()
        .map(|mut s| {
            if s.highlight.is_some() && s.link.is_none() {
                s.link = Some(format!("{COPY_LINK}{}", s.text));
                s.color = Some(code_ink);
            }
            s
        })
        .collect()
}

/// The icon for a tool call (terminal for commands, pencil for edits, ...).
pub fn tool_icon(name: &str) -> &'static str {
    tool_kind(name).0
}

/// At most `max` characters, with "…" when cut.
pub fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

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

    #[test]
    fn only_the_turns_latest_thought_leads() {
        let think = || Message::Thinking { text: "x".into() };
        let user = || Message::User { text: "go".into(), attachments: vec![] };
        let msgs = vec![user(), think(), tool("Bash"), think(), user(), think()];
        assert_eq!(turn_thoughts(&msgs, 1), vec![1, 3]);
        assert_eq!(turn_thoughts(&msgs, 3), vec![1, 3]);
        assert_eq!(turn_thoughts(&msgs, 5), vec![5]);
    }

    #[test]
    fn turns_fold_to_their_latest_part() {
        let say = |s: &str| Message::Assistant { text: s.into() };
        let err = Message::Error { text: "boom".into() };
        // Running: only the last part shows; errors always do.
        let msgs = vec![tool("Bash"), say("a"), err.clone(), tool("Read"), tool("Bash")];
        assert_eq!(folded_away(&msgs, 0, 5, false), vec![0..1, 1..2]);
        // Finished: the last answer shows, the steps after it fold away too.
        let msgs = vec![tool("Bash"), say("a"), tool("Read"), say("done"), tool("Bash"), Message::Worked { secs: 3 }];
        assert_eq!(folded_away(&msgs, 0, 6, true), vec![0..1, 1..2, 2..3, 4..5]);
        // Finished with no answer: the last steps show.
        let msgs = vec![tool("Bash"), Message::Worked { secs: 3 }];
        assert!(folded_away(&msgs, 0, 2, true).is_empty());
    }

    #[test]
    fn the_latest_thought_is_shown_once() {
        // Thought, tool: the running line shows the tool, so the thought needs its own line.
        assert!(!shows_thought(0, 2, false, true));
        // The thought is the running step, or the group is open: it shows already.
        assert!(shows_thought(1, 2, false, true));
        assert!(shows_thought(0, 2, true, true) && shows_thought(0, 2, true, false));
        // A finished turn's summary never shows it.
        assert!(!shows_thought(1, 2, false, false));
    }

    #[test]
    fn failed_sends_are_spotted() {
        let user = || Message::User { text: "go".into(), attachments: vec![] };
        let err = || Message::Error { text: "boom".into() };
        let reply = || Message::Assistant { text: "ok".into() };
        assert!(send_failed(&[user(), err()], 0));
        assert!(!send_failed(&[user(), reply(), err()], 0));
        assert!(!send_failed(&[user()], 0), "still running is not failed");
        assert!(!send_failed(&[user(), user(), err()], 0));
    }
}

/// A small Copy button; shows "Copied" while `text` is the last thing copied.
/// Indexes of the thinking messages in the turn that holds `idx` (a turn runs from one user message to the next).
fn turn_thoughts(msgs: &[Message], idx: usize) -> Vec<usize> {
    let is_user = |m: &Message| matches!(m, Message::User { .. });
    let lo = msgs[..idx].iter().rposition(is_user).map_or(0, |p| p + 1);
    let hi = msgs[idx..].iter().position(is_user).map_or(msgs.len(), |p| idx + p);
    (lo..hi).filter(|&k| matches!(msgs[k], Message::Thinking { .. })).collect()
}

/// Whether the user message at `idx` failed: its turn ended in an error before any answer.
fn send_failed(msgs: &[Message], idx: usize) -> bool {
    let mut error = false;
    for m in msgs[idx + 1..].iter().take_while(|m| !matches!(m, Message::User { .. })) {
        match m {
            Message::Assistant { .. } => return false,
            Message::Error { .. } => error = true,
            _ => {}
        }
    }
    error
}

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
pub(crate) struct CopyViewer<'b> {
    pub t: Tokens,
    pub copied: Option<&'b str>,
}

/// Links with this prefix copy the rest instead of opening anything.
const COPY_LINK: &str = "polaris-copy:";

impl<'a, 'b: 'a> markdown::Viewer<'a, Msg> for CopyViewer<'b> {
    fn on_link_click(url: markdown::Uri) -> Msg {
        match url.strip_prefix(COPY_LINK) {
            Some(code) => Msg::CopyText(code.to_owned()),
            None => Msg::LinkClicked(url),
        }
    }

    /// Inline `code` copies itself when clicked (just that text, nothing around it).
    fn paragraph(&self, settings: markdown::Settings, text: &markdown::Text) -> El<'a> {
        iced::widget::rich_text(copyable_spans(&text.spans(settings.style), self.t.foreground))
            .size(settings.text_size)
            .on_link_click(Self::on_link_click)
            .into()
    }

    /// Pictures on this machine are shown; anything remote stays a link, so
    /// reading a reply never fetches from the network.
    fn image(&self, settings: markdown::Settings, url: &'a markdown::Uri, _title: &'a str, alt: &markdown::Text) -> El<'a> {
        let path = std::path::Path::new(url.strip_prefix("file://").unwrap_or(url));
        let picture = path.extension().and_then(|x| x.to_str()).is_some_and(|x| ["png", "jpg", "jpeg", "gif", "webp"].contains(&x.to_ascii_lowercase().as_str()));
        if path.is_absolute() && picture && path.is_file() {
            return container(iced::widget::image(iced::widget::image::Handle::from_path(path)).border_radius(10.0)).max_height(420).max_width(640).into();
        }
        let link = url.clone();
        let words = iced::widget::rich_text(alt.spans(settings.style)).on_link_click(Self::on_link_click);
        iced::widget::mouse_area(container(words).padding(8)).on_press(Msg::LinkClicked(link)).into()
    }

    fn code_block(&self, settings: markdown::Settings, language: Option<&'a str>, code: &'a str, lines: &'a [markdown::Text]) -> El<'a> {
        let t = self.t;
        let head = row![
            text(language.unwrap_or("").to_owned()).size(t.s(11.0)).color(t.muted_foreground).font(crate::uifont::code_font()),
            space::horizontal(),
            copy_button(t, code.trim_end_matches('\n'), self.copied, "Copy"),
        ]
        .align_y(Alignment::Center);
        column![head, markdown::code_block(settings, lines, Self::on_link_click)].spacing(2).into()
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    #[test]
    fn inline_code_copies_itself() {
        let mut code = iced::advanced::text::Span::<'static, markdown::Uri>::new("cargo test");
        code.highlight = Some(iced::advanced::text::Highlight { background: Background::Color(Color::BLACK), border: Border::default() });
        let plain = iced::advanced::text::Span::<'static, markdown::Uri>::new("run ");
        let out = copyable_spans(&[plain, code], Color::WHITE);
        assert_eq!(out[0].link, None);
        assert_eq!(out[1].link.as_deref(), Some("polaris-copy:cargo test"));
        assert!(matches!(<CopyViewer as markdown::Viewer<'_, Msg>>::on_link_click(out[1].link.clone().unwrap()), Msg::CopyText(c) if c == "cargo test"));
    }
}
