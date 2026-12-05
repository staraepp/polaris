//! The timeline's working and thinking orbs: `thinking-orbs` 0.3.2 (MIT,
//! Copyright (c) Jakub Antalik) ported from its engine, at the 20 px preset with
//! the Electron app's bolder dots (`ActivityOrb.tsx`). Working is particles on
//! tilted orbits; thinking is bands that scramble and click back.

use crate::app::Msg;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use std::f64::consts::PI;
use std::time::Instant;

const SIZE: f64 = 20.0;
/// `ORB_DOT_SIZE`.
const DOT: f64 = 1.35;

struct Dot {
    x: f64,
    y: f64,
    z: f64,
    r: f64,
    white: f64,
    a: f64,
}

fn hash(a: f64, b: f64) -> f64 {
    let h = (a * 12.9898 + b * 78.233).sin() * 43758.5453;
    h - h.floor()
}

fn project(yaw: f64, tilt: f64, scale: f64) -> impl Fn(f64, f64, f64) -> (f64, f64, f64) {
    let (st, ct, sy, cy) = (tilt.sin(), tilt.cos(), yaw.sin(), yaw.cos());
    move |x, y, z| {
        let x1 = x * cy + z * sy;
        let z1 = -x * sy + z * cy;
        let y1 = y * ct - z1 * st;
        (SIZE / 2.0 + x1 * scale, SIZE / 2.0 - y1 * scale, y * st + z1 * ct)
    }
}

fn radius_scale() -> f64 {
    (SIZE / 300.0).powf(0.6)
}

/// "working": preset `orbits` at 20 px (3 orbits, 10 ghost dots, radii × 2.4).
fn orbits(t: f64) -> Vec<Dot> {
    const ORBITS: usize = 3;
    const GHOSTS: usize = 10;
    const PARTICLES: usize = 3;
    let k = 2.4 * DOT;
    let pt = project(t * 0.12, 0.3, 1.0);
    let rs = radius_scale();
    let big = SIZE / 2.0 * 0.82;
    let mut dots = vec![];
    for orb in 0..ORBITS {
        let o = orb as f64;
        let (h1, h2, h3) = (hash(o, 1.7), hash(o, 5.2), hash(o, 8.9));
        let ro = big * (0.45 + 0.52 * h1);
        let (th, phi) = (h1 * 2.0 * PI, (2.0 * h2 - 1.0).acos());
        let (nx, ny, nz) = (phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin());
        let len = (ny * ny + nx * nx).sqrt().max(1e-6);
        let (ux, uy, uz) = (-ny / len, nx / len, 0.0);
        let (vx, vy, vz) = (ny * uz - nz * uy, nz * ux - nx * uz, nx * uy - ny * ux);
        let speed = (0.25 + 0.55 * h3) * if h3 > 0.5 { 1.0 } else { -1.0 };
        let at = |a: f64| pt((ux * a.cos() + vx * a.sin()) * ro, (uy * a.cos() + vy * a.sin()) * ro, (uz * a.cos() + vz * a.sin()) * ro);
        for i in 0..GHOSTS {
            let (x, y, z) = at(i as f64 / GHOSTS as f64 * 2.0 * PI);
            let depth = (z / ro + 1.0) / 2.0;
            dots.push(Dot { x, y, z, r: 0.9 * k * rs, white: 0.72, a: 0.5 * (0.4 + 0.6 * depth) });
        }
        for m in 0..PARTICLES {
            let (x, y, z) = at(t * speed + m as f64 / PARTICLES as f64 * 2.0 * PI + h2 * 6.0);
            let depth = (z / ro + 1.0) / 2.0;
            dots.push(Dot { x, y, z, r: (1.2 * k + 1.6 * k * depth) * rs, white: 0.3 - 0.22 * depth, a: 1.0 });
        }
    }
    dots
}

/// "solving": preset `rubik` at 20 px (4 rings of 12, radii × 1.9).
fn rubik(t: f64) -> Vec<Dot> {
    const RINGS: usize = 4;
    const LON: f64 = 12.0;
    const MOVES: usize = 14;
    const SLOT: f64 = 0.42;
    let k = 1.9 * DOT;
    // Scramble one band at a time, then undo them in reverse, then rest.
    let mut amount = [0.0f64; MOVES];
    let mut active = None;
    let tc = t % (2.0 * MOVES as f64 * SLOT + 1.2);
    if tc < 2.0 * MOVES as f64 * SLOT {
        let slot = (tc / SLOT).floor() as usize;
        let p = ((tc - slot as f64 * SLOT) / SLOT / 0.7).min(1.0);
        let ease = 1.0 - (1.0 - p).powi(3);
        let (i, v) = if slot < MOVES { (slot, ease) } else { (2 * MOVES - 1 - slot, 1.0 - ease) };
        amount[..i].fill(1.0);
        amount[i] = v;
        active = Some(i);
    }
    let pt = project(t * 0.55, 0.35 + 0.1 * (t * 0.9).sin(), SIZE / 2.0 * 0.82);
    let rs = radius_scale();
    let mut dots = vec![];
    for li in 0..=RINGS {
        let lat = -PI / 2.0 + li as f64 / RINGS as f64 * PI;
        let count = (lat.cos().abs() * LON).round().max(1.0) as usize;
        for lj in 0..count {
            let lon = lj as f64 / count as f64 * 2.0 * PI;
            let (mut x, mut y, mut z) = (lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin());
            let mut moving = false;
            for (i, amt) in amount.iter().enumerate() {
                if *amt <= 0.0 {
                    continue;
                }
                let n = i as f64;
                let axis = (hash(n, 2.3) * 3.0).floor().min(2.0) as u8;
                let lo = -1.0 + 0.5 * (hash(n, 5.9) * 4.0).floor().min(3.0);
                let dir = if hash(n, 7.7) < 0.5 { 1.0 } else { -1.0 };
                let coord = [x, y, z][axis as usize];
                if coord < lo || coord >= lo + 0.5 {
                    continue;
                }
                moving |= active == Some(i);
                let a: f64 = dir * PI / 2.0 * amt;
                let (c, s) = (a.cos(), a.sin());
                match axis {
                    0 => (y, z) = (y * c - z * s, y * s + z * c),
                    1 => (x, z) = (x * c + z * s, -x * s + z * c),
                    _ => (x, y) = (x * c - y * s, x * s + y * c),
                }
            }
            let (px, py, zr) = pt(x, y, z);
            let depth = (zr + 1.0) / 2.0;
            let lit = if moving { 1.0 } else { 0.0 };
            dots.push(Dot {
                x: px,
                y: py,
                z: zr,
                r: (0.6 * k + 1.7 * k * depth + 0.3 * k * lit) * rs,
                white: 0.62 - 0.54 * depth - 0.14 * lit,
                a: 1.0,
            });
        }
    }
    dots
}

fn dots(thinking: bool, seconds: f64) -> Vec<Dot> {
    // Preset speeds.
    let mut d = if thinking { rubik(seconds * 1.95) } else { orbits(seconds * 3.9) };
    d.retain(|d| d.a >= 0.02);
    d.sort_by(|a, b| a.z.total_cmp(&b.z));
    d
}

pub struct Orb {
    pub color: Color,
    pub thinking: bool,
    pub dark: bool,
}

pub struct Clock(Instant);

impl Default for Clock {
    fn default() -> Self {
        Clock(Instant::now())
    }
}

impl canvas::Program<Msg> for Orb {
    type State = Clock;

    fn update(&self, _: &mut Clock, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        matches!(event, iced::Event::Window(iced::window::Event::RedrawRequested(_))).then(canvas::Action::request_redraw)
    }

    fn draw(&self, clock: &Clock, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let k = bounds.width.min(bounds.height) / SIZE as f32;
        for d in dots(self.thinking, clock.0.elapsed().as_secs_f64()) {
            // `inkColor`: tinted ink fades towards the page with `white`.
            let w = d.white.clamp(0.0, 1.0) as f32;
            let ramp = |c: f32| if self.dark { c * (1.0 - w) } else { c + (1.0 - c) * w };
            let ink = Color { r: ramp(self.color.r), g: ramp(self.color.g), b: ramp(self.color.b), a: d.a as f32 };
            frame.fill(&Path::circle(Point::new(d.x as f32 * k, d.y as f32 * k), d.r.max(0.3) as f32 * k), ink);
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_the_library_dot_counts() {
        assert_eq!(dots(false, 0.0).len(), 3 * 13);
        // 5 latitudes: the poles hold one dot, then 8, 12, 8.
        assert_eq!(dots(true, 0.0).len(), 30);
        for t in 0..400 {
            assert!(dots(true, t as f64 * 0.07).iter().all(|d| (-1.0..21.0).contains(&d.x) && (-1.0..21.0).contains(&d.y)));
        }
    }
}
