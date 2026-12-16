//! The composer's model picker: a pill ("⚡ Model Tier ▾") that opens a popover with Model, Effort and
//! Mode rows and an Advanced view holding a five-stop intelligence slider. Translated from the
//! `chatgpt-model-selector` web component (its CSS values are kept: sizes, easings, the spring).
//!
//! The slider is one canvas: header (back button, "Faster / Smarter" labels, the Ultra warning, each
//! crossfading), track with five ticks, a fill that turns from solid blue into the Ultra gradient, a
//! stream of sparkles flowing left inside the fill, the knob, and a ring of lavender beads that pops
//! from the knob on reaching Ultra. It reads pointer and touch, snaps with the source's spring, and
//! asks for its own frames, so nothing else is redrawn while it moves.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{button, column, container, row, space};
use iced::{Alignment, Color, Length, Padding, Point, Rectangle, Renderer, Theme, mouse};
use polaris_core::model::Thread;
use std::cell::RefCell;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// One stop of the slider: the name shown, what a screen reader says, and the effort level it sets.
pub struct Tier {
    pub name: &'static str,
    pub level: &'static str,
}

pub const TIERS: [Tier; 5] = [
    Tier { name: "Light", level: "low" },
    Tier { name: "Medium", level: "medium" },
    Tier { name: "High", level: "high" },
    Tier { name: "Extra High", level: "xhigh" },
    Tier { name: "Ultra", level: "max" },
];

/// The stop a reasoning level sits at. Ultrathink and Ultracode (keywords on top of High and
/// Extra High) show the stop of the effort they run at.
pub fn index_of(level: &str) -> usize {
    match level {
        "low" => 0,
        "high" | "ultrathink" => 2,
        "xhigh" | "ultracode" => 3,
        "max" => 4,
        _ => 1,
    }
}

pub fn thread_index(thread: &Thread) -> usize {
    index_of(thread.level())
}

/// Pop-up state kept by the app: which of the two views is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Menu,
    Advanced,
}

// ---------------------------------------------------------------- the web component's constants

const BLUE: Color = Color::from_rgb(3.0 / 255.0, 113.0 / 255.0, 221.0 / 255.0); // #0371DD
const VIOLET_TEXT: Color = Color::from_rgb(124.0 / 255.0, 58.0 / 255.0, 237.0 / 255.0); // #7C3AED
const KNOB: f32 = 34.0;
const TRACK_H: f32 = 28.0;
const SLIDER_H: f32 = 38.0;
const HEADER_H: f32 = 22.0;
const PAD_TOP: f32 = 13.0;
const PAD_X: f32 = 16.0;
const PAD_BOTTOM: f32 = 15.0;
const HEADER_GAP: f32 = 13.0;
/// The canvas's height: everything of the Advanced view.
pub const ADVANCED_H: f32 = PAD_TOP + HEADER_H + HEADER_GAP + SLIDER_H + PAD_BOTTOM;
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
fn ease_swap(t: f32) -> f32 {
    bezier(0.2, 0.0, 0.0, 1.0, t)
}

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
    pub index: usize,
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
    /// The position drawn last frame.
    shown: f32,
    /// A burst waiting for the knob to land.
    burst_when_landed: bool,
    last_burst: Option<Instant>,
    hover: bool,
    ultra: (f32, f32, Instant),
    layers: [(f32, f32, Instant); 3],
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
            shown: 0.0,
            burst_when_landed: false,
            last_burst: None,
            hover: false,
            ultra: (0.0, 0.0, long_ago),
            layers: [(1.0, 1.0, long_ago), (0.0, 0.0, long_ago), (0.0, 0.0, long_ago)],
            sparkles: vec![],
            sparkle_w: 0.0,
            beads: vec![],
            last: now,
        }
    }

    /// The position to draw now.
    fn position(&self, index: usize) -> f32 {
        if let Some(d) = self.drag {
            return d;
        }
        if let Some((from, to, start)) = self.snap {
            let p = start.elapsed().as_secs_f32() * 1000.0 / SNAP_MS;
            if p < 1.0 {
                return lerp(from, to, spring(p));
            }
        }
        index as f32 / 4.0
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
        Rectangle { x: PAD_X, y: PAD_TOP + HEADER_H + HEADER_GAP + (SLIDER_H - TRACK_H) / 2.0, width: bounds.width - 2.0 * PAD_X, height: TRACK_H }
    }

    fn slider_box(&self, bounds: Rectangle) -> Rectangle {
        Rectangle { x: PAD_X, y: PAD_TOP + HEADER_H + HEADER_GAP, width: bounds.width - 2.0 * PAD_X, height: SLIDER_H }
    }

    fn back_box() -> Rectangle {
        Rectangle { x: PAD_X - 8.0, y: PAD_TOP - 5.0, width: 98.0, height: 32.0 }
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
            if first {
                m.shown = self.index as f32 / 4.0;
            } else if m.drag.is_none() && !m.snapping() {
                m.snap = None;
                if self.index == 4 {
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
                        if Self::back_box().contains(p) {
                            return Some(canvas::Action::publish(Msg::TuneView(false)).and_capture());
                        }
                        let padded = Rectangle { x: slider.x - 6.0, y: slider.y, width: slider.width + 12.0, height: slider.height };
                        if m.drag.is_none() && padded.contains(p) {
                            m.drag = Some(at(p));
                            m.finger = finger;
                            m.burst_this_gesture = false;
                            m.snap = None;
                            let near = (at(p) * 4.0).round() as usize;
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
                        let near = (pos * 4.0).round() as usize;
                        action = Some(if near != self.index { canvas::Action::publish(Msg::TuneTier(near)).and_capture() } else { canvas::Action::capture() });
                    } else if finger.is_none() {
                        let over = cursor.position_in(bounds).is_some_and(|p| slider.contains(p));
                        if over != m.hover {
                            m.hover = over;
                        }
                    }
                }
                Phase::Up => {
                    if let (Some(pos), true) = (m.drag, m.finger == finger) {
                        m.drag = None;
                        m.finger = None;
                        let target = (pos * 4.0).round() as usize;
                        let celebrate = target == 4 && !m.burst_this_gesture;
                        if celebrate {
                            m.burst_this_gesture = true;
                        }
                        let far = (pos * 4.0 - target as f32).abs() * (track.width - KNOB) / 4.0 > 2.0;
                        m.snap = Some((pos, target as f32 / 4.0, Instant::now()));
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
        if !cursor.is_over(bounds) && m.drag.is_none() {
            m.hover = false;
        }
        // The spring has landed: celebrate once.
        if m.burst_when_landed && !m.snapping() {
            m.burst_when_landed = false;
            if self.index == 4 {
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
            Some(p) if Self::back_box().contains(p) => mouse::Interaction::Pointer,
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

        let ultra = self.index == 4;
        let labels = !ultra && (m.hover || m.drag.is_some());
        let want = [(!ultra && !labels) as u8 as f32, labels as u8 as f32, ultra as u8 as f32];
        for (slot, to) in m.layers.iter_mut().zip(want) {
            Motion::set_fade(slot, to, 200.0, ease_swap);
        }
        Motion::set_fade(&mut m.ultra, ultra as u8 as f32, 300.0, ease_out);

        let pos = m.position(self.index);
        m.shown = pos;
        let mut f = Frame::new(renderer, bounds.size());

        // --- header layers
        let level = |i: usize| Motion::fade(m.layers[i], 200.0, ease_swap);
        let rise = |a: f32| (1.0 - a) * 3.0;
        let label = |content: &str, x: f32, y: f32, color: Color, bold: bool, align: iced::alignment::Horizontal| {
            let mut font = crate::uifont::current();
            if bold {
                font.weight = iced::font::Weight::Semibold;
            }
            Text { content: content.to_owned(), position: Point::new(x, y), color, size: t.s(14.0).into(), font, align_x: align.into(), align_y: iced::alignment::Vertical::Center, ..Text::default() }
        };
        let hy = PAD_TOP + HEADER_H / 2.0;
        let a = level(0);
        if a > 0.01 {
            let y = hy + rise(a);
            f.fill_text(label("Advanced", PAD_X - 8.0 + 8.0, y, alpha(t.muted_foreground, a), false, iced::alignment::Horizontal::Left));
            draw_chevron(&mut f, PAD_X + 8.0 + t.s(14.0) * 4.1 + 5.0, y, 11.0, alpha(t.muted_foreground, a * 0.6), true);
            draw_bolt(&mut f, Point::new(bounds.width - PAD_X - 15.0, y - 7.5), 15.0, alpha(BLUE, a));
        }
        let a = level(1);
        if a > 0.01 {
            let y = hy + rise(a);
            f.fill_text(label("Faster", PAD_X, y, alpha(t.muted_foreground, a), false, iced::alignment::Horizontal::Left));
            f.fill_text(label("Smarter", bounds.width - PAD_X, y, alpha(t.muted_foreground, a), false, iced::alignment::Horizontal::Right));
        }
        let a = level(2);
        if a > 0.01 {
            let y = hy + rise(a);
            // The web gradient (#7C3AED → #9333EA) on text: the middle of it, as canvas text has one colour.
            let ink = Color::from_rgb(0.54, 0.22, 0.92);
            f.fill_text(label("Consumes usage limits faster", bounds.width / 2.0, y, alpha(ink, a), true, iced::alignment::Horizontal::Center));
        }

        // --- track
        let track_bg = if t.dark { Color::from_rgb(0.22, 0.22, 0.24) } else { Color::from_rgb(225.0 / 255.0, 225.0 / 255.0, 228.0 / 255.0) };
        let tick = alpha(t.muted_foreground, 0.7);
        f.fill(&Path::rounded_rectangle(Point::new(track.x, track.y), track.size(), 999.0.into()), track_bg);
        let cx = track.x + knob_x(track.width, pos);
        let cy = slider.y + SLIDER_H / 2.0;
        let fill_w = (cx - track.x + KNOB / 2.0).min(track.width);
        let mix = Motion::fade(m.ultra, 300.0, ease_out);
        // Fill: solid blue, with the Ultra gradient crossfaded over it. Clipped to the pill by its radius.
        let fill = Rectangle { x: track.x, y: track.y, width: fill_w, height: TRACK_H };
        f.fill(&Path::rounded_rectangle(fill.position(), fill.size(), 999.0.into()), BLUE);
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
        for i in 0..5 {
            let x = track.x + knob_x(track.width, i as f32 / 4.0);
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

/// A small chevron (11 px box): pointing right, or up.
fn draw_chevron(f: &mut Frame, x: f32, y: f32, size: f32, color: Color, right: bool) {
    let s = size / 12.0;
    let path = Path::new(|b| {
        if right {
            b.move_to(Point::new(x + 4.25 * s - 6.0 * s, y - 3.5 * s));
            b.line_to(Point::new(x + 7.75 * s - 6.0 * s, y));
            b.line_to(Point::new(x + 4.25 * s - 6.0 * s, y + 3.5 * s));
        } else {
            b.move_to(Point::new(x - 3.5 * s, y + 1.75 * s));
            b.line_to(Point::new(x, y - 1.75 * s));
            b.line_to(Point::new(x + 3.5 * s, y + 1.75 * s));
        }
    });
    f.stroke(&path, Stroke { width: 1.6 * s, style: canvas::Style::Solid(color), line_cap: canvas::LineCap::Round, line_join: canvas::LineJoin::Round, ..Stroke::default() });
}

/// The bolt (a 20 × 20 box, the path of the web component's SVG), drawn into `size` px at `at`.
fn draw_bolt(f: &mut Frame, at: Point, size: f32, color: Color) {
    let k = size / 20.0;
    let p = |x: f32, y: f32| Point::new(at.x + x * k, at.y + y * k);
    // The SVG's points with its 0.75 px rounded corners.
    let path = Path::new(|b| {
        b.move_to(p(11.983, 1.907));
        b.quadratic_curve_to(p(11.2, 0.5), p(10.691, 1.25));
        b.line_to(p(2.191, 10.75));
        b.quadratic_curve_to(p(1.9, 12.0), p(2.75, 12.0));
        b.line_to(p(9.322, 12.0));
        b.line_to(p(8.017, 18.093));
        b.quadratic_curve_to(p(8.8, 19.5), p(9.309, 18.75));
        b.line_to(p(17.809, 9.25));
        b.quadratic_curve_to(p(18.1, 8.0), p(17.25, 8.0));
        b.line_to(p(10.678, 8.0));
        b.close();
    });
    f.fill(&path, color);
}

// ---------------------------------------------------------------- pill and popover views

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
        let ultra = thread_index(thread) == 4;
        let open = self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune);
        let tier = TIERS[thread_index(thread)].name;
        let mut label = row![text(polaris_core::catalog::model_name(thread.provider, thread.model.as_deref())).size(t.s(13.0)).wrapping(crate::uifont::Wrapping::None)].spacing(5).align_y(Alignment::Center);
        if !compact {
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

    /// The popover's content: the menu, or the Advanced view with the slider.
    pub fn tune_popup<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let key = self.tune_view as u64 + 1;
        let body: El<'a> = match self.tune_view {
            View::Menu => self.tune_menu(t, thread),
            View::Advanced => canvas::Canvas::new(Slider { t, index: thread_index(thread) }).width(Length::Fill).height(ADVANCED_H).into(),
        };
        crate::anim::reveal(body, crate::view::popup_bg(t), 14.0).rise(5.0).duration(0.26).key(key).into()
    }

    fn tune_menu<'a>(&'a self, t: Tokens, thread: &'a Thread) -> El<'a> {
        let hover = move |_: &iced::Theme, status: button::Status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed).then_some(iced::Background::Color(t.accent)),
            text_color: t.foreground,
            border: iced::Border { radius: 10.0.into(), ..Default::default() },
            ..Default::default()
        };
        let line = |name: &'static str, value: String, msg: Msg| -> El<'a> {
            button(
                row![
                    text(name).size(t.s(14.0)).color(t.foreground).width(Length::Fill),
                    text(value).size(t.s(14.0)).color(t.muted_foreground).wrapping(crate::uifont::Wrapping::None),
                    icon("chevron-right", t.s(12.0), crate::theme::mix_pub(t.background, t.muted_foreground, 0.6)),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .on_press(msg)
            .width(Length::Fill)
            .height(36)
            .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 12.0 })
            .style(hover)
            .into()
        };
        let mode = match Some(thread.level()) {
            Some("ultracode") => "Ultracode",
            Some("ultrathink") => "Ultrathink",
            _ => "Standard",
        };
        let advanced = button(row![text("Advanced").size(t.s(14.0)).color(t.muted_foreground), icon("chevron-up", t.s(11.0), t.muted_foreground)].spacing(5).align_y(Alignment::Center))
            .on_press(Msg::TuneView(true))
            .height(32)
            .padding([0, 12])
            .style(hover);
        column![
            line("Model", polaris_core::catalog::model_name(thread.provider, thread.model.as_deref()), Msg::OpenPopup(PopupKind::Model)),
            line("Effort", TIERS[thread_index(thread)].name.to_owned(), Msg::TuneView(true)),
            line("Mode", mode.to_owned(), Msg::OpenPopup(PopupKind::Effort)),
            container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, iced::Color::TRANSPARENT, 0.0)),
            advanced,
        ]
        .spacing(2)
        .padding(Padding { top: 2.0, right: 2.0, bottom: 0.0, left: 2.0 })
        .into()
    }

    pub fn tune_update(&mut self, msg: &Msg) -> bool {
        match msg {
            Msg::TuneView(advanced) => {
                self.tune_view = if *advanced { View::Advanced } else { View::Menu };
                true
            }
            Msg::TuneTier(i) => {
                self.set_tier((*i).min(4));
                true
            }
            Msg::TuneStep(d) => {
                if self.tune_view == View::Advanced && self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune) {
                    if let Some(i) = self.active_thread.as_deref().and_then(|id| self.thread(id)).map(thread_index) {
                        self.set_tier((i as i32 + d).clamp(0, 4) as usize);
                    }
                }
                true
            }
            Msg::TuneEnd(top) => {
                if self.tune_view == View::Advanced && self.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Tune) {
                    self.set_tier(if *top { 4 } else { 0 });
                }
                true
            }
            _ => false,
        }
    }

    fn set_tier(&mut self, index: usize) {
        if let Some(tid) = self.active_thread.clone() {
            if let Some(t) = self.store.thread_mut(&tid) {
                t.effort = Some(polaris_core::catalog::effective_level(t.provider, t.model.as_deref(), Some(TIERS[index].level)).to_owned());
            }
            self.persist();
        }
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
    fn levels_sit_at_the_five_stops() {
        assert_eq!([index_of("low"), index_of("medium"), index_of("high"), index_of("xhigh"), index_of("max")], [0, 1, 2, 3, 4]);
        assert_eq!((index_of("ultrathink"), index_of("ultracode"), index_of("anything")), (2, 3, 1));
        for (i, tier) in TIERS.iter().enumerate() {
            assert_eq!(index_of(tier.level), i, "{} maps back to its own stop", tier.name);
        }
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
        for f in [ease_out, ease_swap] {
            assert!(f(0.0).abs() < 1e-3 && (f(1.0) - 1.0).abs() < 1e-3);
            assert!(f(0.5) > 0.5, "fast start");
        }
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
