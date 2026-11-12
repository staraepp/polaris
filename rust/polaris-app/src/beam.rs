//! The animated composer border and the small canvas animations (Orbie, the
//! activity orb). Drawn with Iced's canvas from the current time `t` (seconds).

use crate::app::Msg;
use crate::fx::{Look, hsl};
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use std::f32::consts::{PI, TAU};
use std::time::Instant;

/// Animations drive themselves: each canvas asks for its own next frame, so the
/// rest of the UI is not rebuilt 60 times a second.
pub struct Clock(Instant);

impl Default for Clock {
    fn default() -> Self {
        Clock(Instant::now())
    }
}

impl Clock {
    fn secs(&self) -> f32 {
        self.0.elapsed().as_secs_f32()
    }
}

fn redraw_on_frame(event: &iced::Event) -> Option<canvas::Action<Msg>> {
    matches!(event, iced::Event::Window(iced::window::Event::RedrawRequested(_))).then(canvas::Action::request_redraw)
}

/// A point on a rounded rectangle's outline, `s` in 0..1 clockwise from the top-left corner end.
fn outline(w: f32, h: f32, r: f32, s: f32) -> Point {
    let r = r.min(w / 2.0).min(h / 2.0);
    let (sw, sh, arc) = (w - 2.0 * r, h - 2.0 * r, PI * r / 2.0);
    let total = 2.0 * (sw + sh) + 4.0 * arc;
    let mut d = s.rem_euclid(1.0) * total;
    // top edge, tr arc, right edge, br arc, bottom edge, bl arc, left edge, tl arc
    let segs = [(sw, 0), (arc, 1), (sh, 2), (arc, 3), (sw, 4), (arc, 5), (sh, 6), (arc, 7)];
    for (len, kind) in segs {
        if d <= len {
            let f = if len > 0.0 { d / len } else { 0.0 };
            return match kind {
                0 => Point::new(r + sw * f, 0.0),
                1 => arc_pt(w - r, r, r, -PI / 2.0 + f * PI / 2.0),
                2 => Point::new(w, r + sh * f),
                3 => arc_pt(w - r, h - r, r, f * PI / 2.0),
                4 => Point::new(w - r - sw * f, h),
                5 => arc_pt(r, h - r, r, PI / 2.0 + f * PI / 2.0),
                6 => Point::new(0.0, h - r - sh * f),
                _ => arc_pt(r, r, r, PI + f * PI / 2.0),
            };
        }
        d -= len;
    }
    Point::new(r, 0.0)
}

fn arc_pt(cx: f32, cy: f32, r: f32, a: f32) -> Point {
    Point::new(cx + r * a.cos(), cy + r * a.sin())
}

fn lerp_palette(p: &[Color], x: f32) -> Color {
    if p.len() == 1 {
        return p[0];
    }
    let x = x.rem_euclid(1.0) * p.len() as f32;
    let i = x.floor() as usize % p.len();
    let (a, b, f) = (p[i], p[(i + 1) % p.len()], x.fract());
    Color::from_rgb(a.r + (b.r - a.r) * f, a.g + (b.g - a.g) * f, a.b + (b.b - a.b) * f)
}

/// The effort beam: a bright head circling the border with a soft glow.
pub struct Beam {
    pub look: Look,
    pub radius: f32,
}

impl canvas::Program<Msg> for Beam {
    type State = Clock;

    fn update(&self, _: &mut Clock, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        redraw_on_frame(event)
    }

    fn draw(&self, clock: &Clock, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width - 2.0, bounds.height - 2.0);
        if w <= 0.0 || h <= 0.0 {
            return vec![frame.into_geometry()];
        }
        let (cx, cy) = (w / 2.0 + 1.0, h / 2.0 + 1.0);
        let now = clock.secs();
        let head = (now / self.look.duration).fract() * TAU;
        let breathe = 0.5 + 0.5 * (now / self.look.duration * TAU).sin();
        const N: usize = 140;
        let pt = |i: usize| {
            let p = outline(w, h, self.radius - 1.0, i as f32 / N as f32);
            Point::new(p.x + 1.0, p.y + 1.0)
        };
        for i in 0..N {
            let (a, b) = (pt(i), pt(i + 1));
            let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            let ang = (mid.y - cy).atan2(mid.x - cx).rem_euclid(TAU);
            let intensity = if self.look.pulse {
                0.25 + 0.75 * breathe
            } else {
                // Distance behind the head, wrapped: a bright head with a long tail.
                let behind = (head - ang).rem_euclid(TAU);
                (-(behind / 1.1).powi(2)).exp().max(0.0) * 0.95 + 0.05
            };
            let base = if self.look.rainbow {
                hsl(ang.to_degrees() + now * 120.0, 0.95, 0.62)
            } else {
                lerp_palette(&self.look.palette, ang / TAU + now / self.look.duration)
            };
            let k = (intensity * self.look.strength * self.look.brightness).min(1.0);
            // The dim tail adds nothing visible: skip it.
            if k < 0.04 {
                continue;
            }
            let path = Path::line(a, b);
            for (width, alpha) in [(9.0, 0.12), (4.0, 0.3), (2.0, 1.0)] {
                frame.stroke(
                    &path,
                    Stroke::default().with_width(width).with_color(Color { a: k * alpha, ..base }).with_line_cap(canvas::LineCap::Round),
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Orbie: a ball that hops while the agent works and sleeps when idle for long.
pub struct Orbie {
    /// 0..18, from the project's name (`shape_for`); 0 is Orbie's own ball.
    pub shape: u8,
    pub working: bool,
    pub asleep: bool,
    pub body: Color,
}

#[derive(Default)]
pub struct BotState {
    clock: Clock,
    cache: canvas::Cache,
    color: std::cell::Cell<Option<Color>>,
}

impl Orbie {
    fn paint(&self, t: f32, frame: &mut Frame, size: iced::Size) {
        let s = size.width.min(size.height);
        let hop = if self.working { ((t * 7.0).sin().abs()) * s * 0.18 } else { 0.0 };
        let squash = if self.working { 1.0 - 0.08 * (1.0 - (t * 7.0).sin().abs()) } else { 1.0 };
        let c = Point::new(size.width / 2.0, size.height / 2.0 + s * 0.08 - hop);
        let (rx, ry) = (s * 0.42, s * 0.38 * squash);
        let shadow = Path::circle(Point::new(c.x, size.height / 2.0 + s * 0.42), s * 0.22 * (1.0 - hop / (s * 0.4)));
        frame.fill(&shadow, Color { a: 0.18, ..Color::BLACK });
        let body = body_path(self.shape, c, rx, ry);
        frame.fill(&body, self.body);
        let sheen = Path::circle(Point::new(c.x - rx * 0.25, c.y - ry * 0.4), s * 0.14);
        frame.fill(&sheen, Color { a: 0.28, ..Color::WHITE });
        let eye = Color::from_rgb8(0x2a, 0x10, 0x18);
        let blink = self.working && (t % 3.6) > 3.45;
        for dx in [-0.17, 0.17] {
            let p = Point::new(c.x + s * dx, c.y + s * 0.02);
            if self.asleep || blink {
                let line = Path::line(Point::new(p.x - s * 0.07, p.y), Point::new(p.x + s * 0.07, p.y));
                frame.stroke(&line, Stroke::default().with_width((s * 0.06).max(1.0)).with_color(eye).with_line_cap(canvas::LineCap::Round));
            } else {
                frame.fill(&Path::circle(p, s * 0.07), eye);
            }
        }
    }
}

impl canvas::Program<Msg> for Orbie {
    type State = BotState;

    fn update(&self, _: &mut BotState, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        if self.working { redraw_on_frame(event) } else { None }
    }

    fn draw(&self, state: &BotState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        // Only a bot that is moving is redrawn every frame; a still one is cached.
        if self.working {
            let mut frame = Frame::new(renderer, bounds.size());
            self.paint(state.clock.secs(), &mut frame, bounds.size());
            return vec![frame.into_geometry()];
        }
        if state.color.get() != Some(self.body) {
            state.cache.clear();
            state.color.set(Some(self.body));
        }
        vec![state.cache.draw(renderer, bounds.size(), |frame| self.paint(0.0, frame, bounds.size()))]
    }
}

/// The timeline's working / thinking marker: dots on tilted orbits.
pub struct Orb {
    pub color: Color,
    /// Thinking: bands scramble and click back; shown here as dots that snap into a ring.
    pub thinking: bool,
}

impl canvas::Program<Msg> for Orb {
    type State = Clock;

    fn update(&self, _: &mut Clock, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        redraw_on_frame(event)
    }

    fn draw(&self, clock: &Clock, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let t_now = clock.secs();
        let mut frame = Frame::new(renderer, bounds.size());
        let s = bounds.width.min(bounds.height);
        let c = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let r = s * 0.42;
        const N: usize = 18;
        for i in 0..N {
            let f = i as f32 / N as f32;
            let (x, y, depth) = if self.thinking {
                // Rings that rotate against each other and settle every few seconds.
                let settle = ((t_now * 0.8).sin() * 0.5 + 0.5).powi(3);
                let ang = f * TAU + t_now * (1.0 + (i % 3) as f32 * 0.5) * (1.0 - settle);
                let rr = r * (0.45 + 0.55 * ((i % 3) as f32 / 2.0));
                (c.x + rr * ang.cos(), c.y + rr * ang.sin(), 0.7)
            } else {
                let tilt = (i % 3) as f32 * PI / 3.0;
                let ang = f * TAU * 3.0 + t_now * 2.4;
                let (px, py) = (r * ang.cos(), r * 0.45 * ang.sin());
                (c.x + px * tilt.cos() - py * tilt.sin(), c.y + px * tilt.sin() + py * tilt.cos(), 0.5 + 0.5 * ang.sin())
            };
            frame.fill(&Path::circle(Point::new(x, y), s * 0.055), Color { a: 0.35 + 0.65 * depth, ..self.color });
        }
        vec![frame.into_geometry()]
    }
}

/// FNV-1a over the lowercased name, as in the Electron app's `botLook.ts`.
pub fn shape_for(project: &str) -> u8 {
    let key = project.trim().to_lowercase();
    let key = if key.is_empty() { "project".to_owned() } else { key };
    let mut h: u32 = 0x811c9dc5;
    for ch in key.chars() {
        h ^= ch as u32;
        h = h.wrapping_mul(0x01000193);
    }
    (h % 18) as u8
}

/// Eight silhouettes cover the library's 18 shapes (two or three shape ids share one).
fn body_path(shape: u8, c: Point, rx: f32, ry: f32) -> Path {
    let poly = |n: usize, rot: f32, squash: f32| {
        Path::new(|b| {
            for i in 0..n {
                let a = rot + i as f32 / n as f32 * TAU;
                let p = Point::new(c.x + rx * a.cos(), c.y + ry * a.sin() * squash);
                if i == 0 { b.move_to(p) } else { b.line_to(p) }
            }
            b.close();
        })
    };
    match shape % 18 {
        0 | 1 => Path::new(|b| {
            b.ellipse(canvas::path::arc::Elliptical {
                center: c,
                radii: iced::Vector::new(rx, ry),
                rotation: iced::Radians(0.0),
                start_angle: iced::Radians(0.0),
                end_angle: iced::Radians(TAU),
            })
        }),
        2 | 3 | 4 => Path::rounded_rectangle(Point::new(c.x - rx, c.y - ry), iced::Size::new(rx * 2.0, ry * 2.0), (rx * 0.45).into()),
        5 | 6 => poly(3, -PI / 2.0, 1.0),
        7 | 8 => poly(6, 0.0, 1.0),
        9 | 10 => poly(4, PI / 4.0, 1.0),
        11 | 12 => poly(5, -PI / 2.0, 1.0),
        13 | 14 | 15 => Path::rounded_rectangle(Point::new(c.x - rx, c.y - ry * 0.8), iced::Size::new(rx * 2.0, ry * 1.8), (rx * 0.9).into()),
        _ => poly(8, PI / 8.0, 1.0),
    }
}
