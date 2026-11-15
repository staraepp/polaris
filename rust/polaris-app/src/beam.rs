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

/// One clock for every composer beam, so switching looks (idle → typing →
/// working) or rebuilding the composer never restarts the lap: the light keeps
/// gliding from where it was instead of jumping back to the corner.
fn beam_secs() -> f32 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// How far outside the card the glow may spill (the frame is grown by this).
const SPILL: f32 = 10.0;

/// The composer beam: a soft comet of light gliding around the border.
///
/// Everything is placed by distance along the outline (`s` in 0..1), and both
/// the light and its colours advance by `1 / duration` laps per second, so the
/// whole glow turns like one rigid ring at one constant, slow speed: no
/// speeding up on the long sides or in the corners, and the colours never run
/// against the light.
///
/// `look: None` draws nothing, but keep the canvas mounted: a glow that starts
/// fades in (the comet grows out of its head), one that stops fades out, and a
/// change of look cross-fades, all from the canvas state.
pub struct Beam {
    pub look: Option<Look>,
    pub radius: f32,
}

/// Seconds for a glow to fade in and to fade out.
const FADE_IN: f32 = 0.9;
const FADE_OUT: f32 = 0.7;

/// One look on screen: when it started, and when (and how bright) it began to fade out.
struct Layer {
    look: Look,
    start: Instant,
    end: Option<(Instant, f32)>,
}

impl Layer {
    fn level(&self, now: Instant) -> f32 {
        let fade_in = smooth(now.duration_since(self.start).as_secs_f32() / FADE_IN);
        match self.end {
            None => fade_in,
            Some((end, from)) => from * (1.0 - smooth(now.duration_since(end).as_secs_f32() / FADE_OUT)),
        }
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Default)]
pub struct Fades {
    layers: Vec<Layer>,
}

/// Brings the layers in line with the wanted look: ends the current one if it changed, starts the new one.
fn retarget(layers: &mut Vec<Layer>, want: Option<&Look>, now: Instant) {
    let live = layers.iter().position(|l| l.end.is_none());
    let same = live.is_some_and(|i| Some(&layers[i].look) == want);
    if !same {
        if let Some(i) = live {
            let level = layers[i].level(now);
            layers[i].end = Some((now, level));
        }
        if let Some(look) = want {
            layers.push(Layer { look: look.clone(), start: now, end: None });
        }
    }
    layers.retain(|l| l.end.is_none() || l.level(now) > 0.001);
}

impl canvas::Program<Msg> for Beam {
    type State = Fades;

    fn update(&self, st: &mut Fades, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        retarget(&mut st.layers, self.look.as_ref(), Instant::now());
        if st.layers.is_empty() {
            return None;
        }
        redraw_on_frame(event)
    }

    fn draw(&self, st: &Fades, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        // Grow the clip so the outer halo is not cut off at the card's edge.
        let mut frame = Frame::with_bounds(
            renderer,
            Rectangle { x: -SPILL, y: -SPILL, width: bounds.width + 2.0 * SPILL, height: bounds.height + 2.0 * SPILL },
        );
        let now = Instant::now();
        for layer in &st.layers {
            let level = layer.level(now);
            if level > 0.001 {
                // Growing in: the tail lengthens from the head. Fading out: it only dims.
                let grow = if layer.end.is_none() { level } else { 1.0 };
                draw_look(&mut frame, &layer.look, self.radius, bounds, level, grow);
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Draws one look at `level` (0..1) of its brightness; `grow` (0..1) scales the comet's tail.
fn draw_look(frame: &mut Frame, look: &Look, radius: f32, bounds: Rectangle, level: f32, grow: f32) {
    {
        let (w, h) = (bounds.width - 1.0, bounds.height - 1.0);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let tail = 0.30 * (0.12 + 0.88 * grow);
        let phase = (beam_secs() / look.duration).rem_euclid(1.0);
        let breathe = 0.5 + 0.5 * (phase * TAU).sin();
        let n_seg = ((2.0 * (w + h) / 4.0) as usize).clamp(120, 700);
        let color_at = |s: f32| {
            // `s - phase`: the colours ride along with the light.
            if look.rainbow { hsl((s - phase) * 360.0, 0.85, 0.66) } else { lerp_palette(&look.palette, s - phase) }
        };
        // Light at `s` along the border, 0..1.
        let light = |s: f32| -> f32 {
            if look.flash {
                breathe * breathe
            } else if look.pulse {
                0.25 + 0.75 * breathe
            } else {
                // Signed distance behind the head: a long soft tail, a short soft front, no hard edge.
                let mut d = (phase - s).rem_euclid(1.0);
                if d > 0.75 {
                    d -= 1.0;
                }
                if d >= 0.0 { (-(d / tail).powi(2)).exp() } else { (-(d / 0.045).powi(2)).exp() }
            }
        };
        let gain = (look.strength * look.brightness).min(1.6) * level;
        // Thin concentric rings instead of a few wide strokes: wide strokes made
        // of short pieces left wedges and bright seams in the corners.
        // (offset from the border, line width, opacity, faint floor along the whole border)
        const RINGS: [(f32, f32, f32, f32); 8] = [
            (-1.5, 1.6, 0.22, 0.0),
            (0.0, 1.4, 0.95, 0.16),
            (1.5, 1.6, 0.42, 0.05),
            (3.0, 1.6, 0.26, 0.0),
            (4.5, 1.6, 0.16, 0.0),
            (6.0, 1.6, 0.09, 0.0),
            (7.5, 1.6, 0.05, 0.0),
            (9.0, 1.6, 0.025, 0.0),
        ];
        let lights: Vec<f32> = (0..n_seg).map(|i| light((i as f32 + 0.5) / n_seg as f32)).collect();
        let colors: Vec<Color> = (0..n_seg).map(|i| color_at((i as f32 + 0.5) / n_seg as f32)).collect();
        for (off, width, alpha, floor) in RINGS {
            let (rw, rh, rr) = (w + 2.0 * off, h + 2.0 * off, (radius - 0.5 + off).max(0.5));
            let pt = |i: usize| {
                let p = outline(rw, rh, rr, i as f32 / n_seg as f32);
                Point::new(p.x + 0.5 - off, p.y + 0.5 - off)
            };
            let mut prev = pt(0);
            for i in 0..n_seg {
                let next = pt(i + 1);
                let k = ((lights[i] * 0.9 + floor / alpha.max(0.01)).min(1.0) * alpha * gain).min(1.0);
                if k >= 0.008 {
                    frame.stroke(
                        &Path::line(prev, next),
                        Stroke::default().with_width(width).with_color(Color { a: k, ..colors[i] }).with_line_cap(canvas::LineCap::Butt),
                    );
                }
                prev = next;
            }
        }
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
