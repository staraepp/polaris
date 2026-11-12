//! The animated composer border and the small canvas animations (the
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
        // Short butt-capped segments: round caps on overlapping translucent
        // strokes drew beads along the border, worst in the rounded corners.
        let perimeter = 2.0 * (w + h);
        let n_seg = ((perimeter / 3.5) as usize).clamp(120, 900);
        let pt = |i: usize| {
            let p = outline(w, h, self.radius - 1.0, i as f32 / n_seg as f32);
            Point::new(p.x + 1.0, p.y + 1.0)
        };
        for i in 0..n_seg {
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
                    Stroke::default().with_width(width).with_color(Color { a: k * alpha, ..base }).with_line_cap(canvas::LineCap::Butt),
                );
            }
        }
        vec![frame.into_geometry()]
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

/// The faint blueprint drawn over the sidebar header's glow (the Electron
/// app's sidebar artwork): a target ring, a dashed rule and a few crosses.
#[derive(Default)]
pub struct HeaderArt {
    pub ink: Color,
}

impl canvas::Program<Msg> for HeaderArt {
    type State = canvas::Cache;

    fn draw(&self, cache: &canvas::Cache, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        vec![cache.draw(renderer, bounds.size(), |f| {
            let w = bounds.width;
            let line = |a: f32| Stroke::default().with_width(1.0).with_color(Color { a, ..self.ink });
            let c = Point::new(w * 0.62, 34.0);
            f.stroke(&Path::circle(c, 15.0), line(0.13));
            f.stroke(&Path::circle(c, 5.0), line(0.1));
            f.stroke(&Path::line(Point::new(c.x - 24.0, c.y), Point::new(c.x + 24.0, c.y)), line(0.1));
            f.stroke(&Path::line(Point::new(c.x, c.y - 24.0), Point::new(c.x, c.y + 24.0)), line(0.1));
            // A dashed vertical rule near the right edge.
            let x = w * 0.87;
            let mut y = 6.0;
            while y < bounds.height - 6.0 {
                f.stroke(&Path::line(Point::new(x, y), Point::new(x, (y + 4.0).min(bounds.height))), line(0.14));
                y += 8.0;
            }
            for (px, py) in [(w * 0.28, 40.0), (w * 0.47, 18.0), (w * 0.8, 50.0), (w * 0.12, 54.0)] {
                f.stroke(&Path::line(Point::new(px - 3.0, py), Point::new(px + 3.0, py)), line(0.16));
                f.stroke(&Path::line(Point::new(px, py - 3.0), Point::new(px, py + 3.0)), line(0.16));
            }
        })]
    }
}
