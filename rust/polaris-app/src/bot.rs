//! Orbie and the project bots, drawn like the Electron app's `bot-avatars`
//! (MIT): the library's 18 outlines (`bot_shapes.rs`), a lit body, capsule
//! eyes, and its three states. Idle bots look around, breathe, blink and now
//! and then jump with a full turn; working bots hop (every third hop a spin);
//! sleeping bots breathe slowly with their lids shut. Only `live` bots move:
//! the others draw one cached still pose, so a sidebar full of bots costs
//! nothing per frame.

use crate::app::Msg;
use crate::bot_shapes::SHAPES;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use std::time::Instant;

/// Orbie itself is the library's ball.
pub const ORBIE_SHAPE: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Working,
    Sleeping,
}

pub struct Bot {
    pub shape: usize,
    pub mood: Mood,
    pub body: Color,
    /// Animate this one (header, dashboard, working rows). Others hold still.
    pub live: bool,
    /// Desynchronises bots that are on screen together.
    pub seed: u32,
}

pub struct BotState {
    start: Instant,
    cache: canvas::Cache,
    key: Cell<Option<(usize, u32, u32, u8)>>,
}

impl Default for BotState {
    fn default() -> Self {
        Self { start: Instant::now(), cache: canvas::Cache::new(), key: Cell::new(None) }
    }
}

// ------------------------------------------------------------------ SVG paths

fn paths() -> &'static Vec<(Path, Option<Path>)> {
    static P: OnceLock<Vec<(Path, Option<Path>)>> = OnceLock::new();
    P.get_or_init(|| {
        SHAPES
            .iter()
            .map(|s| (svg_path(s.path), (!s.extra.is_empty()).then(|| svg_path(s.extra))))
            .collect()
    })
}

/// A small parser for the absolute commands the library uses (M L H V C Q A Z).
pub fn svg_path(d: &str) -> Path {
    let mut toks: Vec<Tok> = vec![];
    let b = d.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() {
            toks.push(Tok::Cmd(c));
            i += 1;
        } else if c == '-' || c == '.' || c.is_ascii_digit() {
            let s = i;
            i += 1;
            let mut dot = c == '.';
            while i < b.len() {
                let ch = b[i] as char;
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !dot {
                    dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            toks.push(Tok::Num(d[s..i].parse().unwrap_or(0.0)));
        } else {
            i += 1;
        }
    }
    Path::new(|p| {
        let mut cur = Point::ORIGIN;
        let mut start = Point::ORIGIN;
        let mut cmd = 'M';
        let mut k = 0;
        let num = |k: &mut usize| -> f32 {
            match toks.get(*k) {
                Some(Tok::Num(v)) => {
                    *k += 1;
                    *v
                }
                _ => 0.0,
            }
        };
        while k < toks.len() {
            if let Tok::Cmd(c) = toks[k] {
                cmd = c;
                k += 1;
                if c == 'Z' || c == 'z' {
                    p.close();
                    cur = start;
                    continue;
                }
            }
            match cmd {
                'M' => {
                    cur = Point::new(num(&mut k), num(&mut k));
                    start = cur;
                    p.move_to(cur);
                    cmd = 'L';
                }
                'L' => {
                    cur = Point::new(num(&mut k), num(&mut k));
                    p.line_to(cur);
                }
                'H' => {
                    cur.x = num(&mut k);
                    p.line_to(cur);
                }
                'V' => {
                    cur.y = num(&mut k);
                    p.line_to(cur);
                }
                'C' => {
                    let c1 = Point::new(num(&mut k), num(&mut k));
                    let c2 = Point::new(num(&mut k), num(&mut k));
                    cur = Point::new(num(&mut k), num(&mut k));
                    p.bezier_curve_to(c1, c2, cur);
                }
                'Q' => {
                    let c1 = Point::new(num(&mut k), num(&mut k));
                    cur = Point::new(num(&mut k), num(&mut k));
                    p.quadratic_curve_to(c1, cur);
                }
                'A' => {
                    let (rx, ry, rot) = (num(&mut k), num(&mut k), num(&mut k));
                    let (large, sweep) = (num(&mut k) != 0.0, num(&mut k) != 0.0);
                    let to = Point::new(num(&mut k), num(&mut k));
                    for (c1, c2, end) in arc_to_cubics(cur, to, rx, ry, rot, large, sweep) {
                        p.bezier_curve_to(c1, c2, end);
                    }
                    cur = to;
                }
                _ => {
                    k += 1; // unknown command: skip a token so the loop ends
                }
            }
        }
    })
}

enum Tok {
    Cmd(char),
    Num(f32),
}

/// SVG endpoint arc to cubic Béziers (at most 90° each).
fn arc_to_cubics(from: Point, to: Point, rx: f32, ry: f32, rot_deg: f32, large: bool, sweep: bool) -> Vec<(Point, Point, Point)> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || (from.x == to.x && from.y == to.y) {
        return vec![(from, to, to)];
    }
    let phi = rot_deg.to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let dx = (from.x - to.x) / 2.0;
    let dy = (from.y - to.y) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        rx *= lam.sqrt();
        ry *= lam.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let cx1 = co * rx * y1 / ry;
    let cy1 = -co * ry * x1 / rx;
    let cx = cp * cx1 - sp * cy1 + (from.x + to.x) / 2.0;
    let cy = sp * cx1 + cp * cy1 + (from.y + to.y) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        a
    };
    let th1 = ang(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dth = ang((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && dth > 0.0 {
        dth -= TAU;
    } else if sweep && dth < 0.0 {
        dth += TAU;
    }
    let n = (dth.abs() / (PI / 2.0)).ceil().max(1.0) as usize;
    let step = dth / n as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let pt = |t: f32| {
        let (c, s) = (t.cos(), t.sin());
        Point::new(cx + rx * c * cp - ry * s * sp, cy + rx * c * sp + ry * s * cp)
    };
    let der = |t: f32| {
        let (c, s) = (t.cos(), t.sin());
        Vector::new(-rx * s * cp - ry * c * sp, -rx * s * sp + ry * c * cp)
    };
    let mut out = vec![];
    let mut t = th1;
    for i in 0..n {
        let t2 = t + step;
        let (p0, p3) = (pt(t), if i + 1 == n { to } else { pt(t2) });
        let (d0, d3) = (der(t), der(t2));
        out.push((Point::new(p0.x + k * d0.x, p0.y + k * d0.y), Point::new(p3.x - k * d3.x, p3.y - k * d3.y), p3));
        t = t2;
    }
    out
}

// ------------------------------------------------------------------ motion

/// Cheap deterministic randomness: 0..1 from a seed and an index.
fn rand(seed: u32, i: u32, salt: u32) -> f32 {
    let mut h = seed ^ i.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h & 0xffffff) as f32 / 0xffffff as f32
}

/// Smooth wandering in -1..1.
fn wander(t: f32, seed: u32, salt: u32) -> f32 {
    let p = |n: u32| rand(seed, n, salt) * TAU;
    0.55 * (t + p(1)).sin() + 0.3 * (t * 1.73 + p(2)).sin() + 0.15 * (t * 3.1 + p(3)).sin()
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[derive(Default, Clone, Copy)]
struct Pose {
    lift: f32,
    sx: f32,
    sy: f32,
    roll: f32,
    look_x: f32,
    look_y: f32,
    /// 0 open, 1 shut.
    lids: f32,
    /// Full-turn spin, radians (shown as a squeeze, the face hidden at the back).
    spin: f32,
}

/// One jump with a full turn: crouch, rise, turn in the air, land with a squash.
fn jump(p: f32, height: f32) -> (f32, f32, f32, f32) {
    // returns (lift, sx, sy, spin)
    if p < 0.16 {
        let k = (p / 0.16 * PI).sin();
        (0.0, 1.0 + 0.07 * k, 1.0 - 0.1 * k, 0.0)
    } else if p < 0.8 {
        let q = (p - 0.16) / 0.64;
        let lift = (q * PI).sin() * height;
        (lift, 1.0 - 0.03 * (q * PI).sin(), 1.0 + 0.05 * (q * PI).sin(), smooth(q) * TAU)
    } else {
        let k = ((p - 0.8) / 0.2 * PI).sin();
        (0.0, 1.0 + 0.08 * k, 1.0 - 0.11 * k, TAU)
    }
}

impl Bot {
    fn pose(&self, t: f32) -> Pose {
        let seed = self.seed;
        let mut p = Pose { sx: 1.0, sy: 1.0, ..Default::default() };
        match self.mood {
            Mood::Idle => {
                let breath = (t * TAU / 3.6).sin();
                p.sy = 1.0 + 0.02 * breath;
                p.sx = 1.0 - 0.012 * breath;
                p.roll = 0.07 * wander(t * 0.35, seed, 11);
                p.look_x = 3.6 * wander(t * 0.45, seed, 12);
                p.look_y = 2.2 * wander(t * 0.4, seed, 13);
                // Quick glances now and then.
                let slot = (t / 2.6).floor();
                let f = t / 2.6 - slot;
                let dart = (f / 0.25).min(1.0) * (1.0 - ((f - 0.6) / 0.25).clamp(0.0, 1.0));
                if rand(seed, slot as u32, 21) < 0.45 {
                    p.look_x += (rand(seed, slot as u32, 22) * 2.0 - 1.0) * 3.0 * smooth(dart);
                }
                // Blinks: one per slot, sometimes a double.
                let slot = (t / 3.4).floor();
                let at = 0.4 + rand(seed, slot as u32, 31) * 2.5;
                let local = t - slot * 3.4 - at;
                let mut lids = if (0.0..0.17).contains(&local) { (local / 0.17 * PI).sin() } else { 0.0 };
                if rand(seed, slot as u32, 32) < 0.22 {
                    let l2 = local - 0.28;
                    if (0.0..0.17).contains(&l2) {
                        lids = (l2 / 0.17 * PI).sin();
                    }
                }
                p.lids = lids;
                // A jump with a full turn every so often.
                let slot = (t / 12.0).floor();
                if rand(seed, slot as u32, 41) < 0.55 {
                    let at = 2.0 + rand(seed, slot as u32, 42) * 8.0;
                    let q = (t - slot * 12.0 - at) / 1.1;
                    if (0.0..1.0).contains(&q) {
                        let (lift, sx, sy, spin) = jump(q, 16.0);
                        p.lift = lift;
                        p.sx *= sx;
                        p.sy *= sy;
                        p.spin = spin;
                        p.roll *= 0.3;
                    }
                }
            }
            Mood::Working => {
                const HOP: f32 = 0.5;
                let n = (t / HOP).floor();
                let q = t / HOP - n;
                let air = (q * PI).sin();
                p.lift = air * 13.0;
                let contact = (1.0 - air).powi(3);
                p.sy = 1.0 - 0.1 * contact + 0.05 * air;
                p.sx = 1.0 + 0.08 * contact - 0.03 * air;
                p.look_y = -1.2;
                p.look_x = 2.0 * wander(t * 0.8, seed, 51);
                if (n as i64).rem_euclid(3) == 2 {
                    p.spin = smooth(q) * TAU;
                }
                let blink = (t * 0.7).fract();
                p.lids = if blink < 0.06 { (blink / 0.06 * PI).sin() } else { 0.0 };
            }
            Mood::Sleeping => {
                let breath = (t * TAU / 4.6).sin();
                p.sy = 1.0 + 0.03 * breath;
                p.sx = 1.0 - 0.018 * breath;
                p.roll = 0.1;
                p.look_y = 2.0;
                p.lids = 1.0;
            }
        }
        p
    }

    fn paint(&self, frame: &mut Frame, size: Size, t: f32) {
        let shape = self.shape % SHAPES.len();
        let pose = if self.live { self.pose(t) } else { Pose { sx: 1.0, sy: 1.0, lids: if self.mood == Mood::Sleeping { 1.0 } else { 0.0 }, ..Default::default() } };
        let s = size.width.min(size.height);
        // The box leaves room for the hop above the body.
        let k = s / 112.0;
        let (body, extra) = &paths()[shape];
        let ground = size.height / 2.0 + 47.0 * k;
        let spin_c = pose.spin.cos();
        let front = spin_c.max(0.0);

        // Contact shadow, smaller while in the air.
        let air = (pose.lift / 16.0).clamp(0.0, 1.0);
        let shadow = Path::new(|b| {
            b.ellipse(canvas::path::arc::Elliptical {
                center: Point::new(size.width / 2.0, ground),
                radii: Vector::new(30.0 * k * (1.0 - 0.35 * air), 4.5 * k * (1.0 - 0.35 * air)),
                rotation: iced::Radians(0.0),
                start_angle: iced::Radians(0.0),
                end_angle: iced::Radians(TAU),
            })
        });
        frame.fill(&shadow, Color { a: 0.22 * (1.0 - 0.5 * air), ..Color::BLACK });

        let squeeze = 0.12 + 0.88 * spin_c.abs();
        frame.with_save(|f| {
            // Anchor at the bottom so squash and stretch feel grounded.
            f.translate(Vector::new(size.width / 2.0, ground - 2.0 * k - pose.lift * k));
            f.rotate(pose.roll);
            f.scale_nonuniform(Vector::new(pose.sx * squeeze * k, pose.sy * k));
            f.translate(Vector::new(-50.0, -92.0));
            let deep = darken(self.body, 0.3);
            let (fx, fy, fs) = SHAPES[shape].face;
            if let Some(e) = extra {
                f.fill(e, deep);
            }
            // Lit like an inflated body: the shaded rim first, then the same
            // outline a little smaller and higher in the body color, then a
            // lighter core near the top.
            f.fill(body, deep);
            f.with_save(|f| {
                f.translate(Vector::new(fx, fy - 3.0));
                f.scale(0.93_f32);
                f.translate(Vector::new(-fx, -fy));
                f.fill(body, self.body);
            });
            f.with_save(|f| {
                f.translate(Vector::new(fx - 4.0, fy - 10.0));
                f.scale(0.62_f32);
                f.translate(Vector::new(-fx, -fy));
                f.fill(body, Color { a: 0.35, ..lighten(self.body, 0.3) });
            });
            // Sheen above the face.
            let sheen = Path::new(|b| {
                b.ellipse(canvas::path::arc::Elliptical {
                    center: Point::new(fx - 13.0 * fs - pose.look_x * 0.6, fy - 21.0 * fs),
                    radii: Vector::new(10.0 * fs, 6.0 * fs),
                    rotation: iced::Radians(-0.35),
                    start_angle: iced::Radians(0.0),
                    end_angle: iced::Radians(TAU),
                })
            });
            f.fill(&sheen, Color { a: 0.2, ..Color::WHITE });

            if front > 0.05 {
                // The face slides with the head turn (lookX) and the spin.
                let turn = pose.spin.sin() * -18.0;
                let ink = Color { a: front.min(1.0) * 0.95 + 0.05, ..mix(self.body, Color::from_rgb8(0x14, 0x12, 0x1c), 0.88) };
                for side in [-1.0f32, 1.0] {
                    let x = fx + side * 12.5 * fs + pose.look_x + turn;
                    let y = fy + pose.look_y;
                    let open = 1.0 - pose.lids;
                    if open > 0.3 {
                        // Small upright capsules, as the library draws them.
                        let h = 3.6 * fs * open;
                        let eye = Path::line(Point::new(x, y - 2.6 * fs * open), Point::new(x, y - 2.6 * fs * open + h));
                        f.stroke(&eye, Stroke::default().with_width(8.6 * fs * (0.8 + 0.2 * open)).with_color(ink).with_line_cap(canvas::LineCap::Round));
                        if s >= 22.0 {
                            // A catch-light, only where it is big enough to read.
                            f.fill(&Path::circle(Point::new(x - 1.6 * fs, y - 3.4 * fs * open), 1.3 * fs), Color { a: 0.5 * front, ..Color::WHITE });
                        }
                    } else {
                        let lid = Path::new(|b| {
                            b.move_to(Point::new(x - 5.4 * fs, y));
                            b.quadratic_curve_to(Point::new(x, y + 3.4 * fs), Point::new(x + 5.4 * fs, y));
                        });
                        f.stroke(&lid, Stroke::default().with_width(2.8 * fs).with_color(ink).with_line_cap(canvas::LineCap::Round));
                    }
                }
            }
        });
    }
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    Color::from_rgba(a.r + (b.r - a.r) * k, a.g + (b.g - a.g) * k, a.b + (b.b - a.b) * k, a.a)
}
fn lighten(c: Color, k: f32) -> Color {
    // (also used for the highlight core)
    mix(c, Color::WHITE, k)
}
fn darken(c: Color, k: f32) -> Color {
    mix(c, Color::BLACK, k)
}

impl canvas::Program<Msg> for Bot {
    type State = BotState;

    fn update(&self, _: &mut BotState, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        if self.live && matches!(event, iced::Event::Window(iced::window::Event::RedrawRequested(_))) {
            // Bots move slowly: 40 fps is plenty and halves the idle cost.
            Some(canvas::Action::request_redraw_at(Instant::now() + std::time::Duration::from_millis(25)))
        } else {
            None
        }
    }

    fn draw(&self, state: &BotState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        if self.live {
            let mut frame = Frame::new(renderer, bounds.size());
            let t = state.start.elapsed().as_secs_f32() + rand(self.seed, 0, 1) * 40.0;
            self.paint(&mut frame, bounds.size(), t);
            return vec![frame.into_geometry()];
        }
        let c = self.body;
        let key = (self.shape, ((c.r * 255.0) as u32) << 16 | ((c.g * 255.0) as u32) << 8 | (c.b * 255.0) as u32, (bounds.width * 4.0) as u32, self.mood as u8);
        if state.key.get() != Some(key) {
            state.cache.clear();
            state.key.set(Some(key));
        }
        vec![state.cache.draw(renderer, bounds.size(), |frame| self.paint(frame, bounds.size(), 0.0))]
    }
}

/// Tailwind's 400 (dark) and 600 (light) shades of the project icon colors, in
/// `PROJECT_ICON_COLORS` order: gray red orange amber yellow lime green emerald
/// teal cyan sky blue indigo violet purple fuchsia pink rose.
const ICON_400: [u32; 18] = [
    0x9ca3af, 0xf87171, 0xfb923c, 0xfbbf24, 0xfacc15, 0xa3e635, 0x4ade80, 0x34d399, 0x2dd4bf, 0x22d3ee, 0x38bdf8, 0x60a5fa, 0x818cf8,
    0xa78bfa, 0xc084fc, 0xe879f9, 0xf472b6, 0xfb7185,
];
const ICON_600: [u32; 18] = [
    0x4b5563, 0xdc2626, 0xea580c, 0xd97706, 0xca8a04, 0x65a30d, 0x16a34a, 0x059669, 0x0d9488, 0x0891b2, 0x0284c7, 0x2563eb, 0x4f46e5,
    0x7c3aed, 0x9333ea, 0xc026d3, 0xdb2777, 0xe11d48,
];

/// The project's generated color (`projectIdentity.ts`: base-31 hash over the name).
pub fn project_color(name: &str, dark: bool) -> Color {
    let seed = name.trim().to_lowercase();
    let seed = if seed.is_empty() { "project".to_owned() } else { seed };
    let mut i: u32 = 0;
    // JS iterates code points, as `chars()` does.
    for ch in seed.chars() {
        i = (i * 31 + ch as u32) % 18;
    }
    let h = if dark { ICON_400[i as usize] } else { ICON_600[i as usize] };
    Color::from_rgb8((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

pub fn seed_of(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outline_parses() {
        for s in SHAPES.iter() {
            let _ = svg_path(s.path);
        }
        assert_eq!(paths().len(), 18);
    }

    #[test]
    fn project_colors_follow_the_web_hash() {
        // "a" = 97 → 97 % 18 = 7 → emerald.
        assert_eq!(project_color("a", true), Color::from_rgb8(0x34, 0xd3, 0x99));
    }

    #[test]
    fn poses_stay_sane() {
        for mood in [Mood::Idle, Mood::Working, Mood::Sleeping] {
            let b = Bot { shape: 0, mood, body: Color::WHITE, live: true, seed: 7 };
            for i in 0..2000 {
                let p = b.pose(i as f32 * 0.05);
                assert!(p.lift >= 0.0 && p.lift <= 17.0);
                assert!(p.sx > 0.8 && p.sy > 0.8 && p.lids >= 0.0 && p.lids <= 1.0);
            }
        }
    }
}
