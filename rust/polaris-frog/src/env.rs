//! The studio Frogurt is lit by: three.js's `RoomEnvironment`, baked once on the CPU.
//!
//! The component this is ported from calls `PMREMGenerator.fromScene(new RoomEnvironment())`. That
//! scene is a box room with six lit boxes, six glowing panels and one point light. Here the same
//! scene is ray-cast from its middle into an equirectangular HDR image, then filtered the way a
//! PMREM is: one level per roughness (a GGX lobe at each) and one for diffuse light. The shader
//! picks and blends levels by roughness, so a rough coat and a glossy eye see the same room as
//! three would show them, at different blurs.

use glam::{Mat3, Vec3};
use std::f32::consts::PI;

pub const WIDTH: u32 = 256;
pub const HEIGHT: u32 = 128;
/// Roughness levels, evenly spaced from 0 to 1.
pub const LEVELS: usize = 7;
/// The diffuse level follows the last roughness level.
pub const LAYERS: usize = LEVELS + 1;

struct Box3 {
    /// World-to-box rotation (about Y) and the box's centre.
    centre: Vec3,
    yaw: f32,
    half: Vec3,
    /// Glowing panels give out this much; lit boxes give none and take light from the lamp.
    emit: f32,
}

const DROP: f32 = -3.5;

fn lit(centre: [f32; 3], yaw: f32, scale: [f32; 3]) -> Box3 {
    Box3 { centre: Vec3::new(centre[0], centre[1] + DROP, centre[2]), yaw, half: Vec3::from(scale) / 2.0, emit: 0.0 }
}

fn panel(emit: f32, centre: [f32; 3], scale: [f32; 3]) -> Box3 {
    Box3 { centre: Vec3::new(centre[0], centre[1] + DROP, centre[2]), yaw: 0.0, half: Vec3::from(scale) / 2.0, emit }
}

/// The room's shape, as `RoomEnvironment` builds it.
pub struct Room {
    room: Box3,
    boxes: Vec<Box3>,
    lamp: Vec3,
}

impl Room {
    pub fn new() -> Room {
        let room = Box3 { centre: Vec3::new(-0.757, 13.219 + DROP, 0.717), yaw: 0.0, half: Vec3::new(31.713, 28.305, 28.591) / 2.0, emit: 0.0 };
        let boxes = vec![
            lit([-10.906, 2.009, 1.846], -0.195, [2.328, 7.905, 4.651]),
            lit([-5.607, -0.754, -0.758], 0.994, [1.970, 1.534, 3.955]),
            lit([6.167, 0.857, 7.803], 0.561, [3.927, 6.285, 3.687]),
            lit([-2.017, 0.018, 6.124], 0.333, [2.002, 4.566, 2.064]),
            lit([2.291, -0.756, -2.621], -0.286, [1.546, 1.552, 1.496]),
            lit([-2.193, -0.369, -5.547], 0.516, [3.875, 3.487, 2.986]),
            panel(50.0, [-16.116, 14.37, 8.208], [0.1, 2.428, 2.739]),
            panel(50.0, [-16.109, 18.021, -8.207], [0.1, 2.425, 2.751]),
            panel(17.0, [14.904, 12.198, -1.832], [0.15, 4.265, 6.331]),
            panel(43.0, [-0.462, 8.89, 14.520], [4.38, 5.441, 0.088]),
            panel(20.0, [3.235, 11.486, -12.541], [2.5, 2.0, 0.1]),
            panel(100.0, [0.0, 20.0, 0.0], [1.0, 0.1, 1.0]),
        ];
        Room { room, boxes, lamp: Vec3::new(0.418, 16.199 + DROP, 0.300) }
    }

    /// The light along a ray from the middle of the room: what an environment map holds.
    pub fn radiance(&self, dir: Vec3) -> Vec3 {
        let mut best = f32::MAX;
        let mut hit: Option<(Vec3, f32, bool)> = None; // (normal, emit, is_room)
        if let Some((_, t1, n)) = slab(&self.room, Vec3::ZERO, dir) {
            best = t1;
            hit = Some((-n, 0.0, true)); // the room is seen from inside: its normals face in
        }
        for b in &self.boxes {
            if let Some((t0, _, n)) = slab(b, Vec3::ZERO, dir) {
                if t0 > 1e-4 && t0 < best {
                    best = t0;
                    hit = Some((n, b.emit, false));
                }
            }
        }
        let Some((normal, emit, _)) = hit else { return Vec3::ZERO };
        if emit > 0.0 {
            return Vec3::splat(emit);
        }
        // A white matte surface under a point light, no shadows: three's `MeshStandardMaterial`.
        let p = dir * best;
        let to = self.lamp - p;
        let d = to.length();
        let l = to / d;
        let cos = normal.dot(l).max(0.0);
        let window = (1.0 - (d / 28.0).powi(4)).clamp(0.0, 1.0).powi(2);
        let atten = window / (d * d).max(0.01);
        Vec3::splat(900.0 * atten * cos / PI)
    }
}

/// A ray against an oriented box: entry and exit distances and the entry face's normal (world).
fn slab(b: &Box3, origin: Vec3, dir: Vec3) -> Option<(f32, f32, Vec3)> {
    let rot = Mat3::from_rotation_y(b.yaw);
    let inv = rot.transpose();
    let o = inv * (origin - b.centre);
    let d = inv * dir;
    let (mut t0, mut t1) = (f32::MIN, f32::MAX);
    let mut n_local = Vec3::ZERO;
    for axis in 0..3 {
        let (oa, da, ha) = (o[axis], d[axis], b.half[axis]);
        if da.abs() < 1e-9 {
            if oa.abs() > ha {
                return None;
            }
            continue;
        }
        let (mut a, mut c) = ((-ha - oa) / da, (ha - oa) / da);
        let mut sign = -da.signum();
        if a > c {
            std::mem::swap(&mut a, &mut c);
            sign = -sign;
        }
        if a > t0 {
            t0 = a;
            n_local = Vec3::ZERO;
            n_local[axis] = sign;
        }
        t1 = t1.min(c);
        if t0 > t1 {
            return None;
        }
    }
    if t1 < 0.0 {
        return None;
    }
    if t0 < 0.0 {
        // The ray starts inside: report the exit face as "entry" for rooms.
        let mut exit = Vec3::ZERO;
        let mut best = f32::MAX;
        for axis in 0..3 {
            if d[axis].abs() < 1e-9 {
                continue;
            }
            let t = ((b.half[axis] * d[axis].signum()) - o[axis]) / d[axis];
            if t < best {
                best = t;
                exit = Vec3::ZERO;
                exit[axis] = d[axis].signum();
            }
        }
        return Some((t0, t1, rot * exit));
    }
    Some((t0, t1, rot * n_local))
}

/// The direction an equirect texel looks along (x across, y down).
pub fn texel_dir(x: f32, y: f32, w: u32, h: u32) -> Vec3 {
    let phi = (x / w as f32 - 0.5) * 2.0 * PI;
    let theta = (y / h as f32) * PI;
    Vec3::new(theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin())
}

/// An equirect image of light, RGB per texel.
#[derive(Clone)]
pub struct Equirect {
    pub w: u32,
    pub h: u32,
    pub px: Vec<Vec3>,
}

impl Equirect {
    fn render(room: &Room, w: u32, h: u32, supersample: u32) -> Equirect {
        let mut px = Vec::with_capacity((w * h) as usize);
        let n = supersample.max(1);
        for y in 0..h {
            for x in 0..w {
                let mut sum = Vec3::ZERO;
                for sy in 0..n {
                    for sx in 0..n {
                        let fx = x as f32 + (sx as f32 + 0.5) / n as f32;
                        let fy = y as f32 + (sy as f32 + 0.5) / n as f32;
                        sum += room.radiance(texel_dir(fx, fy, w, h));
                    }
                }
                px.push(sum / (n * n) as f32);
            }
        }
        Equirect { w, h, px }
    }

    /// The solid angle of each row's texels.
    fn row_weight(&self, y: u32) -> f32 {
        let theta = (y as f32 + 0.5) / self.h as f32 * PI;
        theta.sin() * (PI / self.h as f32) * (2.0 * PI / self.w as f32)
    }

    fn at(&self, x: u32, y: u32) -> Vec3 {
        self.px[(y * self.w + x) as usize]
    }

    /// Bilinear sample, wrapping across the seam.
    pub fn sample(&self, dir: Vec3) -> Vec3 {
        let phi = dir.z.atan2(dir.x);
        let u = phi / (2.0 * PI) + 0.5;
        let v = dir.y.clamp(-1.0, 1.0).acos() / PI;
        let (fx, fy) = (u * self.w as f32 - 0.5, v * self.h as f32 - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let wrap = |x: i32| x.rem_euclid(self.w as i32) as u32;
        let clampy = |y: i32| y.clamp(0, self.h as i32 - 1) as u32;
        let (xa, xb, ya, yb) = (wrap(x0 as i32), wrap(x0 as i32 + 1), clampy(y0 as i32), clampy(y0 as i32 + 1));
        let top = self.at(xa, ya).lerp(self.at(xb, ya), tx);
        let bottom = self.at(xa, yb).lerp(self.at(xb, yb), tx);
        top.lerp(bottom, ty)
    }

    /// Averages down to half size, for a cheaper source to filter.
    fn halved(&self) -> Equirect {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let s = self.at(x * 2, y * 2) + self.at(x * 2 + 1, y * 2) + self.at(x * 2, y * 2 + 1) + self.at(x * 2 + 1, y * 2 + 1);
                px.push(s / 4.0);
            }
        }
        Equirect { w, h, px }
    }

    /// Filters it with a GGX lobe of `roughness` (view and normal taken as one, as PMREMs do),
    /// at `w × h`, then brings the result back up to the full size.
    fn ggx(&self, roughness: f32, w: u32, h: u32) -> Equirect {
        let a = roughness * roughness;
        let a2 = a * a;
        let d_ggx = |nh: f32| {
            let d = nh * nh * (a2 - 1.0) + 1.0;
            a2 / (PI * d * d)
        };
        let src: Vec<(Vec3, Vec3)> = (0..self.h)
            .flat_map(|y| (0..self.w).map(move |x| (x, y)))
            .map(|(x, y)| (texel_dir(x as f32 + 0.5, y as f32 + 0.5, self.w, self.h), self.at(x, y) * self.row_weight(y)))
            .collect();
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = texel_dir(x as f32 + 0.5, y as f32 + 0.5, w, h);
                let mut sum = Vec3::ZERO;
                for (l, radiance) in &src {
                    let nl = n.dot(*l);
                    if nl <= 0.0 {
                        continue;
                    }
                    let hv = (n + *l).normalize();
                    let weight = d_ggx(n.dot(hv).max(0.0)) * nl;
                    // `radiance` already carries the texel's solid angle; the weight is per steradian.
                    sum += *radiance * weight;
                }
                px.push(sum);
            }
        }
        // Normalise by the lobe's own total, found the same way over an all-ones image.
        let norm: Vec<f32> = (0..h)
            .map(|y| {
                let n = texel_dir(0.5, y as f32 + 0.5, w, h);
                let mut total = 0.0;
                for sy in 0..self.h {
                    let wgt = self.row_weight(sy);
                    for sx in 0..self.w {
                        let l = texel_dir(sx as f32 + 0.5, sy as f32 + 0.5, self.w, self.h);
                        let nl = n.dot(l);
                        if nl > 0.0 {
                            total += d_ggx(n.dot((n + l).normalize()).max(0.0)) * nl * wgt;
                        }
                    }
                }
                total.max(1e-12)
            })
            .collect();
        for (i, p) in px.iter_mut().enumerate() {
            *p /= norm[i / w as usize];
        }
        Equirect { w, h, px }
    }

    /// The light a matte surface facing each direction receives, divided by pi.
    fn diffuse(&self, w: u32, h: u32) -> Equirect {
        let src: Vec<(Vec3, Vec3)> = (0..self.h)
            .flat_map(|y| (0..self.w).map(move |x| (x, y)))
            .map(|(x, y)| (texel_dir(x as f32 + 0.5, y as f32 + 0.5, self.w, self.h), self.at(x, y) * self.row_weight(y)))
            .collect();
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = texel_dir(x as f32 + 0.5, y as f32 + 0.5, w, h);
                let mut sum = Vec3::ZERO;
                for (l, radiance) in &src {
                    let nl = n.dot(*l);
                    if nl > 0.0 {
                        sum += *radiance * nl;
                    }
                }
                px.push(sum / PI);
            }
        }
        Equirect { w, h, px }
    }

    /// Bilinear resize to the full image size.
    fn resized(&self, w: u32, h: u32) -> Equirect {
        if self.w == w && self.h == h {
            return self.clone();
        }
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                px.push(self.sample(texel_dir(x as f32 + 0.5, y as f32 + 0.5, w, h)));
            }
        }
        Equirect { w, h, px }
    }
}

/// The whole baked environment: `LAYERS` images of `WIDTH × HEIGHT`.
pub struct Baked {
    pub layers: Vec<Equirect>,
}

impl Baked {
    pub fn new() -> Baked {
        let room = Room::new();
        let sharp = Equirect::render(&room, WIDTH, HEIGHT, 2);
        let half = sharp.halved();
        let quarter = half.halved();
        let mut layers = vec![sharp.clone()];
        for k in 1..LEVELS {
            let roughness = k as f32 / (LEVELS - 1) as f32;
            // A wide lobe needs fewer pixels and fewer source texels.
            let (src, w, h) = if roughness < 0.4 { (&half, 128, 64) } else { (&quarter, 64, 32) };
            layers.push(src.ggx(roughness, w, h).resized(WIDTH, HEIGHT));
        }
        layers.push(quarter.diffuse(32, 16).resized(WIDTH, HEIGHT));
        Baked { layers }
    }

    /// Light for a direction at a roughness, as the shader reads it (for tests and sprites).
    pub fn sample(&self, dir: Vec3, roughness: f32) -> Vec3 {
        let f = roughness.clamp(0.0, 1.0) * (LEVELS - 1) as f32;
        let (i, t) = (f.floor() as usize, f.fract());
        let j = (i + 1).min(LEVELS - 1);
        self.layers[i].sample(dir).lerp(self.layers[j].sample(dir), t)
    }

    /// Half-float RGBA bytes for the texture array, layer after layer.
    pub fn texture_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.layers.len() * (WIDTH * HEIGHT * 8) as usize);
        for layer in &self.layers {
            for p in &layer.px {
                for c in [p.x, p.y, p.z, 1.0] {
                    out.extend_from_slice(&f16_bits(c).to_le_bytes());
                }
            }
        }
        out
    }
}

/// `f32` to IEEE half, rounding to nearest and clamping to the largest finite half.
pub fn f16_bits(v: f32) -> u16 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(-65504.0, 65504.0) };
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x007f_ffff;
    if exp >= 31 {
        return sign | 0x7bff;
    }
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let m = man | 0x0080_0000;
        let shift = (14 - exp) as u32;
        let half = (m >> shift) as u16;
        let round = ((m >> (shift - 1)) & 1) as u16;
        return sign | (half + round);
    }
    let half = sign | ((exp as u16) << 10) | (man >> 13) as u16;
    let round = ((man >> 12) & 1) as u16;
    half + round
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_trip_closely() {
        let to_f32 = |h: u16| {
            let (s, e, m) = ((h >> 15) as i32, ((h >> 10) & 31) as i32, (h & 1023) as f32);
            let v = if e == 0 { m / 1024.0 * 2f32.powi(-14) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
            if s == 1 { -v } else { v }
        };
        for v in [0.0, 1.0, 0.5, 3.25, 100.0, 0.001, 50.0, 1234.5, 65000.0] {
            let back = to_f32(f16_bits(v));
            assert!((back - v).abs() <= v.abs() * 1e-3 + 1e-6, "{v} -> {back}");
        }
        assert_eq!(f16_bits(1e9), 0x7bff, "clamped, not infinity");
    }

    #[test]
    fn the_room_has_lamps_above_and_walls_around() {
        let room = Room::new();
        // Straight up looks at the ceiling panel; sideways at a wall, lit by the lamp.
        assert_eq!(room.radiance(Vec3::Y), Vec3::splat(100.0), "the +y panel");
        let wall = room.radiance(Vec3::new(0.0, 0.2, -1.0).normalize());
        assert!(wall.x > 0.0 && wall.x < 20.0, "a lit wall: {wall:?}");
        let down = room.radiance(-Vec3::Y);
        assert!(down.x > 0.0, "the floor catches the lamp too: {down:?}");
    }

    #[test]
    fn rays_see_the_nearest_thing() {
        let room = Room::new();
        // Toward +z at the +z panel's height (8.89 - 3.5): the panel, 43.
        let d = Vec3::new(-0.462, 8.89 - 3.5, 14.52).normalize();
        assert_eq!(room.radiance(d), Vec3::splat(43.0));
    }

    #[test]
    fn filtering_keeps_the_light_and_blurs_it() {
        let baked = Baked::new();
        assert_eq!(baked.layers.len(), LAYERS);
        let up = baked.sample(Vec3::Y, 0.0).x;
        let blurred = baked.sample(Vec3::Y, 1.0).x;
        assert!(up >= 99.0, "the sharp level keeps the ceiling panel: {up}");
        assert!(blurred < up && blurred > 0.1, "a rough one spreads it: {blurred}");
        let diffuse = baked.layers[LEVELS].sample(Vec3::Y).x;
        assert!(diffuse > 0.1 && diffuse < up, "diffuse light from above is a fraction of the panel: {diffuse}");
        assert!(baked.layers.iter().all(|l| l.px.iter().all(|p| p.is_finite())));
        assert_eq!(baked.texture_bytes().len(), LAYERS * (WIDTH * HEIGHT * 8) as usize);
    }
}
