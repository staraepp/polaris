//! Frogurt's shape. His body is a signed distance field (a body, two eye domes, a flat seat) meshed
//! once in code: a fine sphere whose every vertex is pushed out along its ray from his middle until it
//! meets the field, with normals taken from the field itself, so he is smooth all over. No model file,
//! no image. A port of the `build()` of the supplied three.js component, with three's own
//! geometries (sphere, tube, lathe, shape) rebuilt the way three builds them.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// Where his eye domes sit.
pub const DOME: Dome = Dome { x: 0.47, y: 0.6, z: 0.2, r: 0.37 };
/// His seat: the flat he sits on.
pub const SEAT: f32 = -0.6;

pub struct Dome {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub r: f32,
}

pub fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}

pub fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = clamp((v - a) / (b - a), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    b * (1.0 - h) + a * h - k * h * (1.0 - h)
}

fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

fn ellipsoid(p: Vec3, r: Vec3) -> f32 {
    let k0 = (p / r).length();
    let k1 = (p / (r * r)).length();
    k0 * (k0 - 1.0) / k1.max(1e-6)
}

/// The distance to his surface: negative inside.
pub fn field(p: Vec3) -> f32 {
    let mut d = ellipsoid(p, Vec3::new(1.0, 0.8, 0.86));
    d = smin(d, (p - Vec3::new(DOME.x, DOME.y, DOME.z)).length() - DOME.r, 0.24);
    d = smin(d, (p - Vec3::new(-DOME.x, DOME.y, DOME.z)).length() - DOME.r, 0.24);
    smax(d, -(p.y - SEAT), 0.2)
}

pub fn normal_at(p: Vec3) -> Vec3 {
    let e = 0.002;
    Vec3::new(
        field(p + Vec3::X * e) - field(p - Vec3::X * e),
        field(p + Vec3::Y * e) - field(p - Vec3::Y * e),
        field(p + Vec3::Z * e) - field(p - Vec3::Z * e),
    )
    .normalize()
}

/// The first point on his surface along a ray, from outside.
pub fn hit(origin: Vec3, dir: Vec3) -> Vec3 {
    let mut t = 0.0;
    for _ in 0..200 {
        let p = origin + dir * t;
        let d = field(p);
        if d < 1e-4 {
            return p;
        }
        t += d * 0.8;
    }
    origin
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    fn push(&mut self, p: Vec3, n: Vec3, c: Vec3) -> u32 {
        self.vertices.push(Vertex { pos: p.to_array(), normal: n.to_array(), color: c.to_array() });
        (self.vertices.len() - 1) as u32
    }

    /// Smooth normals from the triangles (what three's `computeVertexNormals` does).
    pub fn compute_normals(&mut self) {
        let mut acc = vec![Vec3::ZERO; self.vertices.len()];
        for t in self.indices.chunks_exact(3) {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let (pa, pb, pc) = (Vec3::from(self.vertices[a].pos), Vec3::from(self.vertices[b].pos), Vec3::from(self.vertices[c].pos));
            let n = (pc - pb).cross(pa - pb);
            acc[a] += n;
            acc[b] += n;
            acc[c] += n;
        }
        for (v, n) in self.vertices.iter_mut().zip(acc) {
            v.normal = n.try_normalize().unwrap_or(Vec3::Y).to_array();
        }
    }

    /// Points every normal away from `centre`, for a closed shape whose winding came out inside-out.
    pub fn face_outward(&mut self, centre: Vec3) {
        let outward: f32 = self.vertices.iter().map(|v| Vec3::from(v.normal).dot(Vec3::from(v.pos) - centre)).sum();
        if outward < 0.0 {
            for v in &mut self.vertices {
                v.normal = (-Vec3::from(v.normal)).to_array();
            }
        }
    }

    /// The same shape reflected across x, with its winding reversed so it still faces out.
    pub fn mirrored_x(&self) -> Mesh {
        let flip = |a: [f32; 3]| [-a[0], a[1], a[2]];
        Mesh {
            vertices: self.vertices.iter().map(|v| Vertex { pos: flip(v.pos), normal: flip(v.normal), color: v.color }).collect(),
            indices: self.indices.chunks_exact(3).flat_map(|t| [t[0], t[2], t[1]]).collect(),
        }
    }

    pub fn transformed(&self, m: Mat4) -> Mesh {
        let n = glam::Mat3::from_mat4(m).inverse().transpose();
        Mesh {
            vertices: self
                .vertices
                .iter()
                .map(|v| Vertex { pos: m.transform_point3(Vec3::from(v.pos)).to_array(), normal: (n * Vec3::from(v.normal)).normalize().to_array(), color: v.color })
                .collect(),
            indices: self.indices.clone(),
        }
    }
}

/// three's `SphereGeometry(1, w, h)`: its vertex grid, its winding and its poles.
fn sphere_grid(w: usize, h: usize) -> Mesh {
    let mut m = Mesh::default();
    let mut grid = vec![];
    for iy in 0..=h {
        let v = iy as f32 / h as f32;
        let mut row = vec![];
        for ix in 0..=w {
            let u = ix as f32 / w as f32;
            let (phi, theta) = (u * TAU, v * PI);
            let p = Vec3::new(-phi.cos() * theta.sin(), theta.cos(), phi.sin() * theta.sin());
            row.push(m.push(p, p.normalize(), Vec3::ONE));
        }
        grid.push(row);
    }
    for iy in 0..h {
        for ix in 0..w {
            let (a, b, c, d) = (grid[iy][ix + 1], grid[iy][ix], grid[iy + 1][ix], grid[iy + 1][ix + 1]);
            if iy != 0 {
                m.indices.extend([a, b, d]);
            }
            if iy != h - 1 {
                m.indices.extend([b, c, d]);
            }
        }
    }
    m
}

/// A unit sphere for the bubbles and flies.
pub fn sphere() -> Mesh {
    sphere_grid(32, 24)
}

/// His body.
pub fn body() -> Mesh {
    let top = srgb("#e4f78c");
    let mid = srgb("#a9d64a");
    let low = srgb("#5f9a24");
    let centre = Vec3::new(0.0, 0.1, 0.0);
    let mut m = sphere_grid(128, 96);
    for v in &mut m.vertices {
        let dir = Vec3::from(v.pos).normalize();
        let (mut lo, mut hi) = (0.02f32, 2.2f32);
        for _ in 0..28 {
            let mid_t = (lo + hi) / 2.0;
            if field(centre + dir * mid_t) < 0.0 {
                lo = mid_t;
            } else {
                hi = mid_t;
            }
        }
        let p = centre + dir * ((lo + hi) / 2.0);
        v.pos = p.to_array();
        v.normal = normal_at(p).to_array();
        // Lit lime on top, deep green down his sides and under him.
        let t = clamp((p.y - SEAT) / 1.55, 0.0, 1.0);
        let c = if t > 0.45 { mid.lerp(top, smooth(0.45, 1.0, t)) } else { low.lerp(mid, smooth(0.0, 0.45, t)) };
        v.color = c.to_array();
    }
    m
}

/// Merges vertices at the same place (three's `mergeVertices`), dropping the degenerate triangles that leaves.
fn merge_vertices(m: &Mesh) -> Mesh {
    let key = |p: [f32; 3]| p.map(|c| (c * 1e4).round() as i64);
    let mut map: HashMap<[i64; 3], u32> = HashMap::new();
    let mut out = Mesh::default();
    let mut remap = vec![0u32; m.vertices.len()];
    for (i, v) in m.vertices.iter().enumerate() {
        remap[i] = *map.entry(key(v.pos)).or_insert_with(|| {
            out.vertices.push(*v);
            (out.vertices.len() - 1) as u32
        });
    }
    for t in m.indices.chunks_exact(3) {
        let (a, b, c) = (remap[t[0] as usize], remap[t[1] as usize], remap[t[2] as usize]);
        if a != b && b != c && a != c {
            out.indices.extend([a, b, c]);
        }
    }
    out
}

/// An eye: a tall pill, flatter at top and bottom than an oval.
pub fn eye() -> Mesh {
    let mut m = sphere_grid(48, 32);
    for v in &mut m.vertices {
        let [mut x, mut y, z] = v.pos;
        let r = x.hypot(y);
        if r > 1e-6 {
            let f = ((x / r).abs().powf(2.6) + (y / r).abs().powf(2.6)).powf(-1.0 / 2.6);
            x *= f;
            y *= f;
        }
        v.pos = [x * 0.1, y * 0.175, z * 0.058];
    }
    let mut e = merge_vertices(&m);
    e.compute_normals();
    e.face_outward(Vec3::ZERO);
    e
}

// ---------------------------------------------------------------- curves and tubes

/// A curve sampled densely, so points and tangents can be asked for by fraction of arc length
/// (three's `getPointAt` and `getTangentAt`).
pub struct Curve {
    pts: Vec<Vec3>,
    lens: Vec<f32>,
    closed: bool,
}

impl Curve {
    pub fn new(f: impl Fn(f32) -> Vec3, closed: bool) -> Curve {
        let n = 400;
        let pts: Vec<Vec3> = (0..=n).map(|i| f(i as f32 / n as f32)).collect();
        let mut lens = vec![0.0];
        for w in pts.windows(2) {
            lens.push(lens.last().unwrap() + (w[1] - w[0]).length());
        }
        Curve { pts, lens, closed }
    }

    pub fn quadratic(a: Vec3, b: Vec3, c: Vec3) -> Curve {
        Curve::new(move |t| a * (1.0 - t).powi(2) + b * (2.0 * (1.0 - t) * t) + c * (t * t), false)
    }

    /// A closed centripetal Catmull-Rom spline through `points` (three's `CatmullRomCurve3(…, true)`).
    pub fn catmull_closed(points: Vec<Vec3>) -> Curve {
        let n = points.len();
        Curve::new(
            move |t| {
                let p = t * n as f32;
                let i = (p.floor() as usize).min(n - 1);
                let w = p - i as f32;
                let at = |k: i64| points[(((i as i64 + k) % n as i64) + n as i64) as usize % n];
                let (p0, p1, p2, p3) = (at(-1), at(0), at(1), at(2));
                // Centripetal parameterisation, as three does.
                let t0 = 0.0;
                let t1 = t0 + (p1 - p0).length().powf(0.5).max(1e-4);
                let t2 = t1 + (p2 - p1).length().powf(0.5).max(1e-4);
                let t3 = t2 + (p3 - p2).length().powf(0.5).max(1e-4);
                let tt = t1 + (t2 - t1) * w;
                let a1 = p0 * ((t1 - tt) / (t1 - t0)) + p1 * ((tt - t0) / (t1 - t0));
                let a2 = p1 * ((t2 - tt) / (t2 - t1)) + p2 * ((tt - t1) / (t2 - t1));
                let a3 = p2 * ((t3 - tt) / (t3 - t2)) + p3 * ((tt - t2) / (t3 - t2));
                let b1 = a1 * ((t2 - tt) / (t2 - t0)) + a2 * ((tt - t0) / (t2 - t0));
                let b2 = a2 * ((t3 - tt) / (t3 - t1)) + a3 * ((tt - t1) / (t3 - t1));
                b1 * ((t2 - tt) / (t2 - t1)) + b2 * ((tt - t1) / (t2 - t1))
            },
            true,
        )
    }

    fn total(&self) -> f32 {
        *self.lens.last().unwrap()
    }

    pub fn point_at(&self, u: f32) -> Vec3 {
        let target = u.rem_euclid(if self.closed && u >= 1.0 { 1.0 } else { f32::MAX }).clamp(0.0, 1.0) * self.total();
        let i = self.lens.partition_point(|l| *l < target).clamp(1, self.pts.len() - 1);
        let (l0, l1) = (self.lens[i - 1], self.lens[i]);
        let f = if l1 > l0 { (target - l0) / (l1 - l0) } else { 0.0 };
        self.pts[i - 1].lerp(self.pts[i], f)
    }

    pub fn tangent_at(&self, u: f32) -> Vec3 {
        let d = 0.0001;
        let (a, b) = ((u - d).max(0.0), (u + d).min(1.0));
        (self.point_at(b) - self.point_at(a)).try_normalize().unwrap_or(Vec3::X)
    }
}

/// three's `TubeGeometry(curve, tubular, radius, radial, closed)`, with its frame computation.
pub fn tube(curve: &Curve, tubular: usize, radius: f32, radial: usize, closed: bool) -> Mesh {
    let n = tubular;
    let tangents: Vec<Vec3> = (0..=n).map(|i| curve.tangent_at(i as f32 / n as f32)).collect();
    let mut normals = vec![Vec3::ZERO; n + 1];
    let mut binormals = vec![Vec3::ZERO; n + 1];
    // The first normal: perpendicular to the tangent, off its smallest axis.
    let t0 = tangents[0];
    let (ax, ay, az) = (t0.x.abs(), t0.y.abs(), t0.z.abs());
    let seed = if ax <= ay && ax <= az { Vec3::X } else if ay <= ax && ay <= az { Vec3::Y } else { Vec3::Z };
    let v = t0.cross(seed).normalize();
    normals[0] = t0.cross(v);
    binormals[0] = t0.cross(normals[0]);
    for i in 1..=n {
        normals[i] = normals[i - 1];
        binormals[i] = binormals[i - 1];
        let axis = tangents[i - 1].cross(tangents[i]);
        if axis.length() > f32::EPSILON {
            let theta = tangents[i - 1].dot(tangents[i]).clamp(-1.0, 1.0).acos();
            normals[i] = Quat::from_axis_angle(axis.normalize(), theta) * normals[i];
        }
        binormals[i] = tangents[i].cross(normals[i]);
    }
    if closed {
        // Spread the leftover twist over the loop so its end meets its start.
        let mut theta = normals[0].dot(normals[n]).clamp(-1.0, 1.0).acos() / n as f32;
        if tangents[0].dot(normals[0].cross(normals[n])) > 0.0 {
            theta = -theta;
        }
        for i in 1..=n {
            normals[i] = Quat::from_axis_angle(tangents[i], theta * i as f32) * normals[i];
            binormals[i] = tangents[i].cross(normals[i]);
        }
    }
    let mut m = Mesh::default();
    let ring = |m: &mut Mesh, at: usize| {
        let p = curve.point_at(at as f32 / n as f32);
        let (nn, bb) = (normals[at], binormals[at]);
        for j in 0..=radial {
            let v = j as f32 / radial as f32 * TAU;
            let normal = nn * -v.cos() + bb * v.sin();
            m.push(p + normal * radius, normal.normalize(), Vec3::ONE);
        }
    };
    for i in 0..n {
        ring(&mut m, i);
    }
    ring(&mut m, if closed { 0 } else { n });
    let r1 = radial + 1;
    for j in 1..=n {
        for i in 1..=radial {
            let (a, b, c, d) = (r1 * (j - 1) + (i - 1), r1 * j + (i - 1), r1 * j + i, r1 * (j - 1) + i);
            m.indices.extend([a as u32, b as u32, d as u32, b as u32, c as u32, d as u32]);
        }
    }
    m
}

/// Happy: the closed eye, arched up.
pub fn happy() -> Mesh {
    let c = Curve::quadratic(Vec3::new(-0.09, -0.035, 0.02), Vec3::new(0.0, 0.13, 0.05), Vec3::new(0.09, -0.035, 0.02));
    tube(&c, 32, 0.024, 10, false)
}

/// The rim points of a glasses lens: a rounded square.
fn rim_points() -> Vec<Vec3> {
    (0..72)
        .map(|i| {
            let a = i as f32 / 72.0 * TAU;
            let (ca, sa) = (a.cos(), a.sin());
            Vec3::new(0.2 * ca.signum() * ca.abs().powf(2.0 / 3.4), 0.18 * sa.signum() * sa.abs().powf(2.0 / 3.4), 0.0)
        })
        .collect()
}

pub fn lens_rim() -> Mesh {
    tube(&Curve::catmull_closed(rim_points()), 144, 0.026, 12, true)
}

/// The lens itself: a flat face filling the rim, facing +z.
pub fn lens() -> Mesh {
    let pts = rim_points();
    let mut m = Mesh::default();
    let centre = m.push(Vec3::ZERO, Vec3::Z, Vec3::ONE);
    let first = m.vertices.len() as u32;
    for p in &pts {
        m.push(*p, Vec3::Z, Vec3::ONE);
    }
    for i in 0..pts.len() as u32 {
        m.indices.extend([centre, first + i, first + (i + 1) % pts.len() as u32]);
    }
    m
}

pub fn temple() -> Mesh {
    let c = Curve::quadratic(Vec3::ZERO, Vec3::new(0.06, 0.0, -0.25), Vec3::new(0.02, -0.04, -0.55));
    tube(&c, 24, 0.022, 10, false)
}

/// A drop of sweat: round below, drawn to a point above.
pub fn drop() -> Mesh {
    let profile: Vec<Vec2> = (0..=32)
        .map(|i| {
            let y = -1.0 + 2.7 * (i as f32 / 32.0);
            let r = if y <= 0.0 { (1.0 - y * y).max(0.0).sqrt() } else { (1.0 - y / 1.7).max(0.0).powf(1.25) };
            Vec2::new(r, y)
        })
        .collect();
    let segments = 32;
    let mut m = Mesh::default();
    for i in 0..=segments {
        let phi = i as f32 / segments as f32 * TAU;
        let (s, c) = phi.sin_cos();
        for p in &profile {
            m.push(Vec3::new(p.x * s, p.y, p.x * c), Vec3::Y, Vec3::ONE);
        }
    }
    let n = profile.len();
    for i in 0..segments {
        for j in 0..n - 1 {
            let base = j + i * n;
            let (a, b, c, d) = (base, base + n, base + n + 1, base + 1);
            m.indices.extend([a as u32, b as u32, d as u32, c as u32, d as u32, b as u32]);
        }
    }
    m.compute_normals();
    // The first and last rings are the same place: give them one normal, so the seam does not show.
    for j in 0..n {
        let (a, b) = (j, segments * n + j);
        let avg = (Vec3::from(m.vertices[a].normal) + Vec3::from(m.vertices[b].normal)).normalize_or_zero();
        m.vertices[a].normal = avg.to_array();
        m.vertices[b].normal = avg.to_array();
    }
    m.face_outward(Vec3::new(0.0, 0.3, 0.0));
    m
}

/// The shadow's plane: 2.6 × 2.6, lying flat, with (u, v) in the vertex colour's x and y for the soft round.
pub fn shadow_plane() -> Mesh {
    let mut m = Mesh::default();
    let h = 1.3;
    for (x, z, u, v) in [(-h, -h, 0.0, 0.0), (h, -h, 1.0, 0.0), (h, h, 1.0, 1.0), (-h, h, 0.0, 1.0)] {
        m.push(Vec3::new(x, 0.0, z), Vec3::Y, Vec3::new(u, v, 0.0));
    }
    m.indices = vec![0, 2, 1, 0, 3, 2];
    m
}

// ---------------------------------------------------------------- colours

/// A CSS hex colour as the linear colour three.js works in.
pub fn srgb(hex: &str) -> Vec3 {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    let c = |shift: u32| {
        let v = ((n >> shift) & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    Vec3::new(c(16), c(8), c(0))
}

/// Everything shared by every frog: built once.
pub struct Shapes {
    pub body: Mesh,
    pub eye: Mesh,
    pub happy: Mesh,
    pub lens_rim: Mesh,
    pub lens: Mesh,
    pub temple: Mesh,
    pub sphere: Mesh,
    pub drop: Mesh,
    pub shadow: Mesh,
    /// Each eye's seat on his dome: where, and facing which way (right eye first).
    pub eyes: [(Vec3, Vec3); 2],
}

impl Shapes {
    pub fn build() -> Shapes {
        let eyes = [1.0f32, -1.0].map(|side| {
            let d = Vec3::new(0.22 * side, -0.05, 1.0).normalize();
            let dome = Vec3::new(DOME.x * side, DOME.y, DOME.z);
            let p = hit(dome + d * 1.5, -d);
            (p, normal_at(p))
        });
        Shapes {
            body: body(),
            eye: eye(),
            happy: happy(),
            lens_rim: lens_rim(),
            lens: lens(),
            temple: temple(),
            sphere: sphere(),
            drop: drop(),
            shadow: shadow_plane(),
            eyes,
        }
    }

    /// The pose of each lens group: where it sits on its dome and which way it faces.
    pub fn lens_poses(&self) -> [(Vec3, Quat); 2] {
        [0, 1].map(|i| {
            let (pos, normal) = self.eyes[i];
            let mut p = pos + normal * 0.11;
            p.y += 0.01;
            let facing = Vec3::new(normal.x * 0.45, normal.y * 0.25, 1.0).normalize();
            (p, Quat::from_rotation_arc(Vec3::Z, facing))
        })
    }

    /// The bridge, built to the gap between the lenses: an arch over the dip between his domes.
    pub fn bridge(&self) -> Mesh {
        let [(pl, ql), (pr, qr)] = self.lens_poses();
        let inner = |p: Vec3, q: Quat, side: f32| p + q * Vec3::new(side * 0.2, 0.01, 0.0);
        // The component's `lenses[1]` is the one on his left (x < 0): its inner edge faces +x.
        let a = inner(pr, qr, 1.0);
        let b = inner(pl, ql, -1.0);
        let mid = Vec3::new(0.0, a.y.max(b.y) + 0.07, a.z.max(b.z) + 0.04);
        tube(&Curve::quadratic(a, mid, b), 32, 0.024, 10, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_inside_at_his_middle_and_outside_far_away() {
        assert!(field(Vec3::new(0.0, 0.1, 0.0)) < 0.0);
        assert!(field(Vec3::new(3.0, 0.0, 0.0)) > 0.0);
        assert!(field(Vec3::new(0.0, SEAT - 0.5, 0.0)) > 0.0, "nothing below his seat");
        assert!(field(Vec3::new(DOME.x, DOME.y, DOME.z)) < 0.0, "a dome is part of him");
    }

    #[test]
    fn his_body_lies_on_the_field_with_unit_normals() {
        let b = body();
        assert_eq!(b.vertices.len(), 129 * 97);
        for v in b.vertices.iter().step_by(97) {
            assert!(field(Vec3::from(v.pos)).abs() < 2e-3, "on the surface");
            assert!((Vec3::from(v.normal).length() - 1.0).abs() < 1e-4);
        }
        let top = b.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        let seat = b.vertices.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
        assert!((0.75..1.1).contains(&top) && (seat - SEAT).abs() < 0.05, "from his seat up to his domes: {seat}..{top}");
        // Lime on top, deep green low.
        let colour_at = |high: bool| {
            let v = b.vertices.iter().max_by(|x, y| ((x.pos[1] > y.pos[1]) == high).cmp(&true).then(x.pos[1].total_cmp(&y.pos[1]))).unwrap();
            v.color
        };
        let _ = colour_at;
        let (hi, lo) = (b.vertices.iter().max_by(|a, b| a.pos[1].total_cmp(&b.pos[1])).unwrap(), b.vertices.iter().min_by(|a, b| a.pos[1].total_cmp(&b.pos[1])).unwrap());
        assert!(hi.color[0] > lo.color[0] && hi.color[1] > lo.color[1], "lighter on top");
    }

    #[test]
    fn every_triangle_points_at_real_vertices() {
        let s = Shapes::build();
        for (name, m) in [("body", &s.body), ("eye", &s.eye), ("happy", &s.happy), ("rim", &s.lens_rim), ("lens", &s.lens), ("temple", &s.temple), ("sphere", &s.sphere), ("drop", &s.drop), ("shadow", &s.shadow)] {
            assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0, "{name}");
            assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()), "{name}");
            assert!(m.vertices.iter().all(|v| v.pos.iter().chain(&v.normal).all(|c| c.is_finite())), "{name}: finite");
        }
        let bridge = s.bridge();
        assert!(bridge.vertices.iter().all(|v| v.pos.iter().all(|c| c.is_finite())));
    }

    #[test]
    fn an_eye_is_a_tall_pill_and_its_normals_face_out() {
        let e = eye();
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for v in &e.vertices {
            min = min.min(Vec3::from(v.pos));
            max = max.max(Vec3::from(v.pos));
        }
        assert!((max.y - 0.175).abs() < 1e-3 && (max.x - 0.1).abs() < 1e-3 && (max.z - 0.058).abs() < 1e-3);
        assert!(e.vertices.iter().all(|v| Vec3::from(v.normal).dot(Vec3::from(v.pos)) > -1e-4), "normals point away from the middle");
    }

    #[test]
    fn eyes_sit_on_the_front_of_each_dome() {
        let s = Shapes::build();
        for (i, side) in [1.0f32, -1.0].iter().enumerate() {
            let (p, n) = s.eyes[i];
            assert!(p.x * side > 0.3 && p.z > 0.3, "out to its own side and forward: {p:?}");
            assert!(field(p).abs() < 1e-3 && n.z > 0.5);
        }
    }

    #[test]
    fn tubes_have_the_rings_three_would_give_them() {
        let m = tube(&Curve::quadratic(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 0.0, 0.0)), 24, 0.05, 10, false);
        assert_eq!(m.vertices.len(), 25 * 11);
        assert_eq!(m.indices.len(), 24 * 10 * 6);
        // Every vertex is a tube radius from the curve.
        let c = Curve::quadratic(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0), Vec3::new(2.0, 0.0, 0.0));
        let r = m.vertices.iter().map(|v| (0..=200).map(|i| (c.point_at(i as f32 / 200.0) - Vec3::from(v.pos)).length()).fold(f32::MAX, f32::min)).fold(0.0, f32::max);
        assert!(r < 0.06, "within a tube's radius: {r}");
        let rim = lens_rim();
        assert_eq!(rim.vertices.len(), 145 * 13);
        assert_eq!(rim.indices.len(), 144 * 12 * 6);
        for i in 0..13 {
            assert_eq!(rim.vertices[i].pos, rim.vertices[144 * 13 + i].pos);
        }
    }

    #[test]
    fn srgb_colours_become_linear() {
        let c = srgb("#ffffff");
        assert!((c - Vec3::ONE).length() < 1e-5);
        assert!(srgb("#808080").x < 0.25 && srgb("#808080").x > 0.2, "mid grey is about 0.216 in linear");
        assert_eq!(srgb("#000000"), Vec3::ZERO);
    }
}
