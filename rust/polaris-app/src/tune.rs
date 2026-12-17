//! The composer model popover and its animated reasoning slider.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::widget::{button, column, row, tooltip};
use iced::{Alignment, Color, Length, Point, Rectangle, Renderer, Theme, mouse};
use polaris_core::{catalog::{self, Level}, model::Thread};
use std::cell::RefCell;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

fn thread_levels(thread: &Thread) -> Vec<Level> {
    catalog::levels_for(thread.provider, thread.model.as_deref())
}

fn stop_index(levels: &[Level], current: &str) -> usize {
    levels.iter().position(|level| level.id == current).unwrap_or_default()
}

// ---------------------------------------------------------------- the web component's constants

const VIOLET_TEXT: Color = Color::from_rgb(124.0 / 255.0, 58.0 / 255.0, 237.0 / 255.0); // #7C3AED
const KNOB: f32 = 34.0;
const TRACK_H: f32 = 28.0;
const SLIDER_H: f32 = 38.0;
const PAD_X: f32 = 4.0;
const SNAP_MS: f32 = 380.0;
const BEADS: [Color; 4] = [
    Color::from_rgb(201.0 / 255.0, 176.0 / 255.0, 240.0 / 255.0), // #C9B0F0
    Color::from_rgb(191.0 / 255.0, 165.0 / 255.0, 242.0 / 255.0), // #BFA5F2
    Color::from_rgb(212.0 / 255.0, 195.0 / 255.0, 247.0 / 255.0), // #D4C3F7
    Color::from_rgb(183.0 / 255.0, 158.0 / 255.0, 245.0 / 255.0), // #B79EF5
];

/// The CSS `--spring` easing (`linear(...)`): a gentle ~5 % overshoot that settles. Points are
/// (progress, value) in the stylesheet's own numbers.
const SPRING: [(f32, f32); 15] = [
    (0.0, 0.0),
    (0.034, 0.062),
    (0.075, 0.24),
    (0.125, 0.51),
    (0.179, 0.76),
    (0.224, 0.905),
    (0.272, 0.997),
    (0.324, 1.038),
    (0.374, 1.05),
    (0.427, 1.044),
    (0.492, 1.028),
    (0.569, 1.012),
    (0.657, 1.003),
    (0.76, 0.999),
    (1.0, 1.0),
];

pub fn spring(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    SPRING
        .windows(2)
        .find(|w| x <= w[1].0)
        .map(|w| {
            let f = (x - w[0].0) / (w[1].0 - w[0].0);
            w[0].1 + (w[1].1 - w[0].1) * f
        })
        .unwrap_or(1.0)
}

/// `cubic-bezier(0.32, 0.72, 0, 1)` (`--ease-out`), by bisection on x.
fn ease_out(t: f32) -> f32 {
    bezier(0.32, 0.72, 0.0, 1.0, t)
}

/// `cubic-bezier(0.2, 0, 0, 1)` (`--ease-swap`).
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let at = |a: f32, b: f32, t: f32| 3.0 * a * (1.0 - t).powi(2) * t + 3.0 * b * (1.0 - t) * t * t + t.powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

/// Where the knob's centre is for a position 0..1 in a track `w` wide.
fn knob_x(w: f32, pos: f32) -> f32 {
    KNOB / 2.0 + pos * (w - KNOB)
}

/// A position 0..1 from a pointer's x inside the track.
pub fn pos_at(x: f32, w: f32) -> f32 {
    if w <= KNOB { 0.0 } else { ((x - KNOB / 2.0) / (w - KNOB)).clamp(0.0, 1.0) }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn alpha(c: Color, a: f32) -> Color {
    Color { a: c.a * a.clamp(0.0, 1.0), ..c }
}

/// A cheap hash for the sparkle field: the same field every time the view opens.
fn noise(n: u32) -> f32 {
    let x = (n as f32 * 127.1).sin() * 43758.547;
    x - x.floor()
}

// ---------------------------------------------------------------- the canvas

pub struct Slider {
    pub t: Tokens,
    index: usize,
    intervals: usize,
    highlight_last: bool,
}

struct Sparkle {
    x: f32,
    y: f32,
    r: f32,
    phase: f32,
    twinkle: f32,
    flow: f32,
}

struct Bead {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    size: f32,
    life: f32,
    ttl: f32,
    color: Color,
}

/// Everything that moves, behind a `RefCell` because drawing steps it by the time since the last frame.
struct Motion {
    /// Committed stop last seen (to tell a change from outside).
    seen: Option<usize>,
    /// Where the pointer holds the knob, 0..1, while dragging.
    drag: Option<f32>,
    finger: Option<u64>,
    burst_this_gesture: bool,
    /// A spring from `from` to `to` that began at `start`.
    snap: Option<(f32, f32, Instant)>,
    /// A burst waiting for the knob to land.
    burst_when_landed: bool,
    last_burst: Option<Instant>,
    ultra: (f32, f32, Instant),
    sparkles: Vec<Sparkle>,
    sparkle_w: f32,
    beads: Vec<Bead>,
    last: Instant,
}

impl Motion {
    fn new() -> Self {
        let now = Instant::now();
        let long_ago = now - Duration::from_secs(5);
        Self {
            seen: None,
            drag: None,
            finger: None,
            burst_this_gesture: false,
            snap: None,
            burst_when_landed: false,
            last_burst: None,
            ultra: (0.0, 0.0, long_ago),
            sparkles: vec![],
            sparkle_w: 0.0,
            beads: vec![],
            last: now,
        }
    }

    /// The position to draw now.
    fn position(&self, selected: f32) -> f32 {
        if let Some(d) = self.drag {
            return d;
        }
        if let Some((from, to, start)) = self.snap {
            let p = start.elapsed().as_secs_f32() * 1000.0 / SNAP_MS;
            if p < 1.0 {
                return lerp(from, to, spring(p));
            }
        }
        selected
    }

    fn snapping(&self) -> bool {
        self.snap.is_some_and(|(_, _, s)| s.elapsed().as_secs_f32() * 1000.0 < SNAP_MS)
    }

    /// Eased 0..1 of a (from, to, start) fade of `ms`.
    fn fade((from, to, start): (f32, f32, Instant), ms: f32, ease: fn(f32) -> f32) -> f32 {
        lerp(from, to, ease(start.elapsed().as_secs_f32() * 1000.0 / ms))
    }

    fn set_fade(slot: &mut (f32, f32, Instant), to: f32, ms: f32, ease: fn(f32) -> f32) {
        if (slot.1 - to).abs() > f32::EPSILON {
            *slot = (Self::fade(*slot, ms, ease), to, Instant::now());
        }
    }

    fn seed(&mut self, w: f32, h: f32) {
        if (self.sparkle_w - w).abs() < 0.5 {
            return;
        }
        self.sparkle_w = w;
        let count = ((w / 24.0).round() as usize).max(6);
        self.sparkles = (0..count as u32)
            .map(|i| Sparkle {
                x: noise(i * 5 + 1) * w,
                y: 4.0 + noise(i * 5 + 2) * (h - 8.0),
                r: 0.8 + noise(i * 5 + 3) * 0.9,
                phase: noise(i * 5 + 4) * TAU,
                twinkle: 2.5 + noise(i * 5 + 5) * 4.5,
                flow: 85.0 + noise(i * 7 + 9) * 50.0,
            })
            .collect();
    }

    /// Pops the ring of beads from the knob's rim (the web component's `#fireConfetti`).
    fn burst(&mut self, cx: f32, cy: f32) {
        let now = Instant::now();
        if self.last_burst.is_some_and(|b| now.duration_since(b) < Duration::from_millis(350)) {
            return;
        }
        self.last_burst = Some(now);
        const N: u32 = 14;
        // Jitter that differs each time: the steady clock's fraction.
        let seed = (clock().fract() * 1000.0) as u32;
        for i in 0..N {
            let jitter = (noise(seed + i * 3 + 1) - 0.5) * 0.35;
            let ang = i as f32 / N as f32 * TAU + jitter;
            let sp = 105.0 + noise(seed + i * 3 + 2) * 45.0;
            self.beads.push(Bead {
                x: cx + ang.cos() * (KNOB / 2.0),
                y: cy + ang.sin() * (KNOB / 2.0),
                vx: ang.cos() * sp,
                vy: ang.sin() * sp - 25.0,
                size: 4.5 + noise(seed + i * 3 + 3),
                life: 0.0,
                ttl: 0.2 + noise(seed + i * 3 + 4) * 0.08,
                color: BEADS[i as usize % BEADS.len()],
            });
        }
    }

    /// Moves sparkles and beads by the time since the last frame (capped, so a stall never jumps).
    fn step(&mut self, track_w: f32) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32().clamp(0.0, 0.032);
        self.last = now;
        for s in &mut self.sparkles {
            s.x -= s.flow * dt;
            if s.x < -3.0 {
                s.x += track_w + 6.0;
            }
        }
        let damp = (-6.0 * dt).exp();
        for b in &mut self.beads {
            b.life += dt;
            b.vx *= damp;
            b.vy = b.vy * damp - 20.0 * dt;
            b.x += b.vx * dt;
            b.y += b.vy * dt;
        }
        self.beads.retain(|b| b.life < b.ttl);
    }

}

pub struct SliderState(RefCell<Motion>);

impl Default for SliderState {
    fn default() -> Self {
        Self(RefCell::new(Motion::new()))
    }
}

impl Slider {
    fn track(&self, bounds: Rectangle) -> Rectangle {
        Rectangle { x: PAD_X, y: (SLIDER_H - TRACK_H) / 2.0, width: bounds.width - 2.0 * PAD_X, height: TRACK_H }
    }

    fn slider_box(&self, bounds: Rectangle) -> Rectangle {
        Rectangle { x: PAD_X, y: 0.0, width: bounds.width - 2.0 * PAD_X, height: SLIDER_H }
    }

    fn position(&self, index: usize) -> f32 {
        index as f32 / self.intervals as f32
    }

    fn highlighted(&self, index: usize) -> bool {
        self.highlight_last && index == self.intervals
    }

}

fn pointer(event: &iced::Event) -> Option<(Option<u64>, Point, Phase)> {
    use iced::touch::Event as T;
    match event {
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => Some((None, Point::ORIGIN, Phase::Down)),
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some((None, *position, Phase::Move)),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some((None, Point::ORIGIN, Phase::Up)),
        iced::Event::Touch(T::FingerPressed { id, position }) => Some((Some(id.0), *position, Phase::Down)),
        iced::Event::Touch(T::FingerMoved { id, position }) => Some((Some(id.0), *position, Phase::Move)),
        iced::Event::Touch(T::FingerLifted { id, position }) | iced::Event::Touch(T::FingerLost { id, position }) => Some((Some(id.0), *position, Phase::Up)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Down,
    Move,
    Up,
}

impl canvas::Program<Msg> for Slider {
    type State = SliderState;

    fn update(&self, state: &mut SliderState, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        let mut m = state.0.borrow_mut();
        // A change from outside (a key, another control) moves the knob without a spring and may celebrate.
        if m.seen != Some(self.index) {
            let first = m.seen.is_none();
            m.seen = Some(self.index);
            if !first && m.drag.is_none() && !m.snapping() {
                m.snap = None;
                if self.highlighted(self.index) {
                    let w = self.track(bounds).width;
                    let (cx, cy) = (PAD_X + knob_x(w, 1.0), self.slider_box(bounds).y + SLIDER_H / 2.0);
                    m.burst(cx, cy);
                }
            }
        }
        let track = self.track(bounds);
        let slider = self.slider_box(bounds);
        let at = |p: Point| pos_at(p.x - track.x, track.width);

        let mut action: Option<canvas::Action<Msg>> = None;
        if let Some((finger, position, phase)) = pointer(event) {
            let here = match (finger, phase) {
                (None, Phase::Move) | (None, Phase::Down) => cursor.position_in(bounds),
                (Some(_), _) => Some(position - iced::Vector::new(bounds.x, bounds.y)),
                _ => cursor.position_in(bounds),
            };
            match phase {
                Phase::Down => {
                    if let Some(p) = here {
                        let padded = Rectangle { x: slider.x - 6.0, y: slider.y, width: slider.width + 12.0, height: slider.height };
                        if m.drag.is_none() && padded.contains(p) {
                            m.drag = Some(at(p));
                            m.finger = finger;
                            m.burst_this_gesture = false;
                            m.snap = None;
                            let near = (at(p) * self.intervals as f32).round() as usize;
                            action = Some(if near != self.index { canvas::Action::publish(Msg::TuneTier(near)).and_capture() } else { canvas::Action::capture() });
                        }
                    }
                }
                Phase::Move => {
                    if m.drag.is_some() && m.finger == finger {
                        let p = here.unwrap_or(Point::ORIGIN);
                        // Past the track's ends still counts (the pointer is captured while dragging).
                        let x = match finger {
                            None => cursor.position().map_or(p.x, |c| c.x - bounds.x),
                            Some(_) => p.x,
                        };
                        let pos = pos_at(x - track.x, track.width);
                        m.drag = Some(pos);
                        let near = (pos * self.intervals as f32).round() as usize;
                        action = Some(if near != self.index { canvas::Action::publish(Msg::TuneTier(near)).and_capture() } else { canvas::Action::capture() });
                    }
                }
                Phase::Up => {
                    if let (Some(pos), true) = (m.drag, m.finger == finger) {
                        m.drag = None;
                        m.finger = None;
                        let target = (pos * self.intervals as f32).round() as usize;
                        let celebrate = self.highlighted(target) && !m.burst_this_gesture;
                        if celebrate {
                            m.burst_this_gesture = true;
                        }
                        let far = (pos - self.position(target)).abs() * (track.width - KNOB) > 2.0;
                        m.snap = Some((pos, self.position(target), Instant::now()));
                        if celebrate && far {
                            m.burst_when_landed = true;
                        } else if celebrate {
                            let (cx, cy) = (PAD_X + knob_x(track.width, 1.0), slider.y + SLIDER_H / 2.0);
                            m.burst(cx, cy);
                        }
                        action = Some(if target != self.index { canvas::Action::publish(Msg::TuneTier(target)).and_capture() } else { canvas::Action::capture() });
                    }
                }
            }
        }
        // The spring has landed: celebrate once.
        if m.burst_when_landed && !m.snapping() {
            m.burst_when_landed = false;
            if self.highlighted(self.index) {
                let (cx, cy) = (PAD_X + knob_x(track.width, 1.0), slider.y + SLIDER_H / 2.0);
                m.burst(cx, cy);
            }
        }
        if matches!(event, iced::Event::Window(iced::window::Event::RedrawRequested(_))) {
            return action.or(Some(canvas::Action::request_redraw()));
        }
        action
    }

    fn mouse_interaction(&self, state: &SliderState, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let m = state.0.borrow();
        if m.drag.is_some() {
            return mouse::Interaction::Grabbing;
        }
        match cursor.position_in(bounds) {
            Some(p) if self.slider_box(bounds).contains(p) => mouse::Interaction::Grab,
            _ => mouse::Interaction::None,
        }
    }

    fn draw(&self, state: &SliderState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut m = state.0.borrow_mut();
        let t = self.t;
        let track = self.track(bounds);
        let slider = self.slider_box(bounds);
        m.seed(track.width, TRACK_H);
        m.step(track.width);

        let ultra = self.highlighted(self.index);
        Motion::set_fade(&mut m.ultra, ultra as u8 as f32, 300.0, ease_out);

        let pos = m.position(self.position(self.index));
        let mut f = Frame::new(renderer, bounds.size());

        // --- track
        let track_bg = t.muted;
        let tick = alpha(t.muted_foreground, 0.7);
        f.fill(&Path::rounded_rectangle(Point::new(track.x, track.y), track.size(), 999.0.into()), track_bg);
        let cx = track.x + knob_x(track.width, pos);
        let cy = slider.y + SLIDER_H / 2.0;
        let fill_w = (cx - track.x + KNOB / 2.0).min(track.width);
        let mix = Motion::fade(m.ultra, 300.0, ease_out);
        // Fill: solid blue, with the Ultra gradient crossfaded over it. Clipped to the pill by its radius.
        let fill = Rectangle { x: track.x, y: track.y, width: fill_w, height: TRACK_H };
        f.fill(&Path::rounded_rectangle(fill.position(), fill.size(), 999.0.into()), t.primary);
        if mix > 0.001 {
            let grad = canvas::gradient::Linear::new(Point::new(fill.x, 0.0), Point::new(fill.x + fill.width, 0.0))
                .add_stop(0.0, alpha(Color::from_rgb(46.0 / 255.0, 97.0 / 255.0, 212.0 / 255.0), mix))
                .add_stop(0.65, alpha(Color::from_rgb(165.0 / 255.0, 123.0 / 255.0, 253.0 / 255.0), mix))
                .add_stop(1.0, alpha(Color::from_rgb(139.0 / 255.0, 115.0 / 255.0, 243.0 / 255.0), mix));
            f.fill(&Path::rounded_rectangle(fill.position(), fill.size(), 999.0.into()), canvas::Fill::from(grad));
        }
        // Sparkles flow left inside the fill (clipped to it).
        let secs = clock();
        f.with_clip(fill, |c| {
            for s in &m.sparkles {
                let sx = s.x;
                if sx > fill.width + 3.0 {
                    continue;
                }
                let k = 0.5 + 0.5 * (secs * s.twinkle + s.phase).sin();
                c.fill(&Path::circle(Point::new(sx, s.y), s.r), Color { a: 0.06 + 0.74 * k * k, ..Color::WHITE });
            }
        });
        // Ticks sit on the track; the fill (drawn first) covers those it has passed, as in the web.
        for i in 0..=self.intervals {
            let x = track.x + knob_x(track.width, self.position(i));
            let covered = x <= track.x + fill_w;
            f.fill(&Path::circle(Point::new(x, cy), 2.5), if covered { Color { a: 0.0, ..tick } } else { tick });
        }

        // --- knob: shadow (deeper while dragging), white disc, a touch bigger when held
        let held = m.drag.is_some();
        let scale = if held { 1.04 } else { 1.0 };
        let r = KNOB / 2.0 * scale;
        for (dy, grow, a) in if held { [(4.0, 5.0, 0.07), (2.0, 2.5, 0.10), (1.0, 0.5, 0.06)] } else { [(2.0, 3.0, 0.07), (1.0, 1.0, 0.10), (0.0, 0.5, 0.04)] } {
            f.fill(&Path::circle(Point::new(cx, cy + dy), r + grow), Color::from_rgba(0.1, 0.11, 0.13, a));
        }
        f.fill(&Path::circle(Point::new(cx, cy), r), Color::WHITE);

        // --- beads
        for b in &m.beads {
            let k = b.life / b.ttl;
            f.fill(&Path::circle(Point::new(b.x, b.y), b.size / 2.0), alpha(b.color, (1.0 - k).powf(1.5)));
        }
        vec![f.into_geometry()]
    }
}

/// Seconds on a steady clock, for the sparkles' twinkle.
fn clock() -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

fn pill_background(t: Tokens, open: bool) -> Color {
    if !open {
        return t.accent;
    }
    // Resolve translucent accents against the composer before mixing opaque RGB.
    let base = crate::theme::edge(t.card, t.accent);
    crate::theme::mix_pub(base, t.foreground, 0.06)
}

impl App {
    /// The composer's model pill: a bolt, the model and the tier. Opens [`PopupKind::Tune`].
    pub fn tune_pill<'a>(&'a self, t: Tokens, thread: &'a Thread, compact: bool) -> El<'a> {
        let ultra = matches!(thread.level(), "max" | "ultra");
        let open = self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune);
        let tier = thread.reasoning_label();
        let mut label = row![text(polaris_core::catalog::model_name(thread.provider, thread.model.as_deref())).size(t.s(13.0)).wrapping(crate::uifont::Wrapping::None)].spacing(5).align_y(Alignment::Center);
        if !compact && (thread.level() != "default" || thread.fast && thread.fast_tier().is_some()) {
            label = label.push(text(tier).size(t.s(13.0)).color(if ultra { VIOLET_TEXT } else { t.muted_foreground }).wrapping(crate::uifont::Wrapping::None));
        }
        let b = button(
            row![crate::popups::model_mark(t, thread.provider, thread.model.as_deref()), label, icon(if open { "chevron-up" } else { "chevron-down" }, t.s(12.0), t.muted_foreground)]
                .spacing(7)
                .align_y(Alignment::Center),
        )
        .on_press(Msg::OpenPopup(PopupKind::Tune))
        .padding([8, 14])
        .flat(Some(pill_background(t, open)), t.accent, t.foreground, 999.0);
        crate::anim::probe(b, move |r| Msg::PillAt(PopupKind::Tune, r))
    }

    /// The model row and the sole reasoning control share a popover.
    pub fn tune_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let model = button(row![
            text(catalog::model_name(thread.provider, thread.model.as_deref())).size(t.s(13.0)).width(Length::Fill),
            icon("chevron-right", t.s(12.0), t.muted_foreground),
        ].spacing(8).align_y(Alignment::Center))
            .on_press(Msg::OpenPopup(PopupKind::Model)).width(Length::Fill).padding([8, 10])
            .flat(Some(t.accent), t.row_hover, t.foreground, 8.0);

        let mut header = row![text("Reasoning effort").size(t.s(13.0)).width(Length::Fill)]
            .align_y(Alignment::Center);
        if let Some(tier) = thread.fast_tier() {
            let ink = if thread.fast { t.primary } else { t.muted_foreground };
            let bolt = if thread.fast {
                crate::icons::icon_filled("zap", t.s(15.0), ink)
            } else {
                icon("zap", t.s(15.0), ink)
            };
            let toggle = button(bolt).on_press(Msg::ToggleFast).padding(6)
                .flat(thread.fast.then_some(t.accent), t.row_hover, ink, 7.0);
            let tip = column![
                text(tier.speed).size(t.s(12.0)).color(t.foreground),
                text("More usage").size(t.s(11.0)).color(t.muted_foreground),
            ].spacing(2);
            header = header.push(tooltip(toggle, tip, tooltip::Position::Top).gap(5).padding(7)
                .style(move |_| surface(t.card, t.border, 8.0)));
        }

        let levels = thread_levels(thread);
        let mut effort = column![header].spacing(4);
        if levels.len() > 1 {
            effort = effort.push(canvas::Canvas::new(Slider {
                t,
                index: stop_index(&levels, thread.level()),
                intervals: levels.len() - 1,
                highlight_last: levels.last().is_some_and(|l| matches!(l.id, "max" | "ultra")),
            }).width(Length::Fill).height(SLIDER_H));
        }
        let value = if levels.is_empty() && !(thread.fast && thread.fast_tier().is_some()) {
            "Model default".to_owned()
        } else {
            thread.reasoning_label()
        };
        effort = effort.push(text(value).size(t.s(12.0)).color(t.muted_foreground));
        if let Some(level) = levels.iter().find(|l| l.id == thread.level()) && !level.hint.is_empty() {
            effort = effort.push(text(level.hint).size(t.s(11.0)).color(t.muted_foreground));
        }
        column![model, effort.padding([4, 10])].spacing(7).into()
    }

    pub fn tune_update(&mut self, msg: &Msg) -> bool {
        if !self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune) {
            return false;
        }
        let Some(id) = self.active_thread.clone() else { return false };
        let Some(thread) = self.store.thread_mut(&id) else { return false };
        if matches!(msg, Msg::ToggleFast) {
            if thread.fast_tier().is_some() {
                thread.fast = !thread.fast;
                self.persist();
            }
            return true;
        }
        let levels = thread_levels(thread);
        let last = levels.len().saturating_sub(1);
        let index = match msg {
            Msg::TuneTier(index) => *index,
            Msg::TuneStep(delta) => (stop_index(&levels, thread.level()) as i32 + delta).clamp(0, last as i32) as usize,
            Msg::TuneEnd(top) => if *top { last } else { 0 },
            _ => return false,
        };
        if let Some(level) = levels.get(index) && level.id != thread.level() {
            thread.effort = (level.id != "default").then(|| level.id.to_owned());
            self.persist();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_the_picker_keeps_the_pill_close_to_its_composer_color() {
        for t in [Tokens::dark(), Tokens::light()] {
            let closed = crate::theme::edge(t.card, pill_background(t, false));
            let open = pill_background(t, true);
            assert_eq!(open.a, 1.0);
            for (a, b) in [(closed.r, open.r), (closed.g, open.g), (closed.b, open.b)] {
                assert!((a - b).abs() <= 0.061);
            }
            assert!((open.r - t.foreground.r).abs() > 0.6);
        }
    }

    #[test]
    fn slider_indexes_only_the_options_it_renders() {
        let levels = catalog::levels_for(polaris_core::model::ProviderKind::Claude, Some("claude-haiku-5-5"));
        assert_eq!(levels.len(), 3);
        assert_eq!(stop_index(&levels, "high"), 2);
    }

    #[test]
    fn the_spring_overshoots_then_lands_on_one() {
        assert_eq!(spring(0.0), 0.0);
        assert_eq!(spring(1.0), 1.0);
        let peak = (0..=100).map(|i| spring(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!((1.045..1.055).contains(&peak), "about 5 % past: {peak}");
        assert!((spring(0.374) - 1.05).abs() < 1e-4, "a listed point is exact");
    }

    #[test]
    fn easings_run_from_zero_to_one() {
        assert!(ease_out(0.0).abs() < 1e-3 && (ease_out(1.0) - 1.0).abs() < 1e-3);
        assert!(ease_out(0.5) > 0.5, "fast start");
    }

    #[test]
    fn the_pointer_maps_to_a_position_the_knob_can_reach() {
        let w = 200.0;
        assert_eq!(pos_at(0.0, w), 0.0);
        assert_eq!(pos_at(w, w), 1.0);
        assert!((pos_at(w / 2.0, w) - 0.5).abs() < 1e-6);
        assert_eq!(knob_x(w, 0.0), KNOB / 2.0, "the knob never leaves the track");
        assert_eq!(knob_x(w, 1.0), w - KNOB / 2.0);
        assert_eq!((pos_at(KNOB / 2.0, w), pos_at(w - KNOB / 2.0, w)), (0.0, 1.0));
    }

    #[test]
    fn a_burst_is_a_ring_of_fourteen_that_fades_out() {
        let mut m = Motion::new();
        m.burst(100.0, 20.0);
        assert_eq!(m.beads.len(), 14);
        assert!(m.beads.iter().all(|b| ((b.x - 100.0).hypot(b.y - 20.0) - KNOB / 2.0).abs() < 0.01), "on the knob's rim");
        m.burst(100.0, 20.0);
        assert_eq!(m.beads.len(), 14, "a second burst within 350 ms is dropped");
        for _ in 0..20 {
            m.last -= Duration::from_millis(16);
            m.step(200.0);
        }
        assert!(m.beads.is_empty(), "gone within about a third of a second");
    }

    #[test]
    fn sparkles_flow_left_and_wrap() {
        let mut m = Motion::new();
        m.seed(240.0, TRACK_H);
        assert_eq!(m.sparkles.len(), 10);
        let before: Vec<f32> = m.sparkles.iter().map(|s| s.x).collect();
        m.last -= Duration::from_millis(30);
        m.step(240.0);
        assert!(m.sparkles.iter().zip(&before).all(|(s, b)| s.x < *b || s.x > *b + 100.0), "each moved left or wrapped to the right");
    }
}
