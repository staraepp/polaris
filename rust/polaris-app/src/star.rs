use std::f32::consts::{PI, TAU};
pub const STATES: [&str; 11] = [
    "Idle",
    "Thinking",
    "Working",
    "Reading",
    "Writing",
    "Tool",
    "Approval",
    "Focus",
    "Limited",
    "Sleeping",
    "Disconnected",
];
pub const ACTIONS: [&str; 11] = [
    "Success", "Error", "Startup", "Wake", "Stretch", "Yawn", "Jump", "Confused", "Pet", "Sparkle",
    "Doze",
];
#[derive(Clone, Copy, Default)]
pub struct Pose {
    pub tilt: f32,
    pub lift: f32,
    pub stretch: f32,
    pub gaze: [f32; 2],
    pub eyes: f32,
    pub smile: f32,
    pub open: f32,
    pub turn: f32,
    pub wave: f32,
    pub reaction_phase: f32,
}
pub struct Motion {
    pub pose: Pose,
    seed: u32,
    next: f32,
    blink: f32,
    ambient: f32,
    kind: u32,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            pose: Pose {
                eyes: 1.,
                smile: 1.,
                ..Pose::default()
            },
            seed: 173,
            next: 2.,
            blink: -2.,
            ambient: -3.,
            kind: 0,
        }
    }
}
fn pulse(x: f32) -> f32 {
    (PI * x.clamp(0., 1.)).sin().powi(2)
}
impl Motion {
    pub fn seeded(seed: u32) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }
    pub fn step(
        &mut self,
        state: &str,
        shot: &str,
        u: f32,
        t: f32,
        dt: f32,
        cursor: [f32; 2],
        power: f32,
        idles: bool,
    ) -> Pose {
        let mut p = Pose {
            eyes: 1.,
            smile: 1.,
            ..Pose::default()
        };
        let a = (t * 3.).sin();
        let b = (t * 6.).sin();
        p.stretch = 0.009 * (t * 1.7).sin();
        p.tilt = 0.019 * (t * 1.15).sin();
        p.wave = 0.009;
        match state {
            "Thinking" => {
                p.tilt = 0.17 + 0.04 * a;
                p.gaze = [0.044, 0.06];
                p.smile = 0.2;
                p.open = 0.018
            }
            "Working" => {
                p.eyes = 0.78;
                p.tilt = 0.035 * a;
                p.stretch += 0.009 * b;
                p.smile = 0.35
            }
            "Reading" => {
                p.gaze = [0.08 * a, -0.035];
                p.turn = a * 0.11;
                p.smile = 0.1
            }
            "Writing" => {
                p.gaze = [0.03 * b, -0.05];
                p.tilt = 0.09 + 0.03 * b;
                p.stretch = 0.009 * (6. * t).sin();
                p.eyes = 0.76;
                p.smile = 0.15
            }
            "Tool" => {
                p.eyes = 1.15;
                p.gaze = [0.05, 0.02 * a];
                p.turn = 0.1
            }
            "Approval" => {
                p.tilt = -0.23;
                p.eyes = 1.14;
                p.smile = 0.6
            }
            "Focus" => {
                p.wave = 0.;
                p.tilt = 0.;
                p.stretch *= 0.3;
                p.eyes = 0.65;
                p.smile = 0.1
            }
            "Limited" => {
                p.stretch = -0.13 + 0.012 * a;
                p.eyes = 0.36;
                p.smile = -0.65;
                p.tilt = 0.12
            }
            "Sleeping" => {
                p.stretch = -0.16 + 0.018 * (1.3 * t).sin();
                p.eyes = 0.;
                p.tilt = 0.07;
                p.wave = 0.007
            }
            "Disconnected" => {
                p.turn = 0.38 * (2. * t).sin();
                p.tilt = 0.12 * a;
                p.smile = -0.6;
                p.gaze[0] = p.turn * 0.14
            }
            _ => {}
        }
        if t >= self.next {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            self.next = t + 2.2 + (self.seed % 320) as f32 / 100.;
            self.blink = t;
            if self.seed & 4 != 0 {
                self.ambient = t;
                self.kind = self.seed % 5
            }
        }
        if state != "Sleeping" && state != "Focus" {
            if state == "Idle" && idles {
                let k = pulse((t - self.ambient) / 1.5);
                match self.kind {
                    0 => p.tilt += k * 0.048 * b,
                    1 => p.lift = k * 0.018,
                    2 => p.smile += k * 0.6,
                    3 => p.stretch += k * 0.035,
                    _ => p.gaze[0] = k * 0.07,
                }
            }
            if matches!(state, "Idle" | "Approval") {
                p.gaze[0] += cursor[0] * 0.048;
                p.gaze[1] += cursor[1] * 0.045;
                p.turn += cursor[0] * 0.09
            }
            let d = t - self.blink;
            p.eyes *= 1. - pulse(d / 0.19);
            if self.seed % 3 == 0 {
                p.eyes *= 1. - pulse((d - 0.28) / 0.18)
            }
        }
        let k = pulse(u);
        let hop = pulse((u - 0.18) / 0.58);
        match shot {
            "Success" | "Jump" | "Startup" => {
                p.lift += hop * if shot == "Jump" { 0.155 } else { 0.025 };
                p.stretch +=
                    0.042 * hop - 0.045 * pulse(u / 0.26) - 0.026 * pulse((u - 0.68) / 0.28);
                p.open += 0.043 * hop;
                p.tilt += k * 0.065;
                p.wave += k * 0.025
            }
            "Error" => {
                p.turn += k * (u * 16.).sin() * 0.13;
                p.smile -= (p.smile + 0.85) * k;
                p.stretch -= 0.1 * k
            }
            "Wake" | "Stretch" => {
                p.stretch += 0.095 * k;
                p.eyes *= 1. - k;
                p.wave += 0.025 * k
            }
            "Yawn" => {
                p.open += 0.062 * k;
                p.smile *= 1. - k;
                p.eyes *= 1. - k
            }
            "Confused" => {
                p.tilt += 0.35 * k;
                p.smile -= (p.smile + 0.55) * k;
                p.eyes += 0.2 * k
            }
            "Pet" => {
                p.stretch -= 0.095 * pulse(u / 0.55) - 0.02 * pulse((u - 0.45) / 0.55);
                p.eyes *= 1. - k;
                p.smile += k * 0.6
            }
            "Doze" => {
                p.tilt += 0.12 * k;
                p.stretch -= 0.08 * k
            }
            _ => {}
        }
        p.lift *= power;
        p.tilt *= power;
        p.wave *= power;
        p.turn *= power;
        p.stretch *= power;
        let q = &mut self.pose;
        let f = 1. - (-dt * 13.).exp();
        macro_rules! blend{($($v:ident),*)=>{$(q.$v+=(p.$v-q.$v)*f;)*}}
        blend!(tilt, lift, stretch, smile, open, turn, wave);
        for i in 0..2 {
            q.gaze[i] += (p.gaze[i] - q.gaze[i]) * f
        }
        q.eyes += (p.eyes - q.eyes) * (f * 1.9).min(1.);
        q.reaction_phase = u;
        *q
    }
}
// Reserve a clear band between the lowest eye and highest mouth stroke in
// face space. Roll preserves this distance and yaw only compresses width.
fn face_layout(p: Pose, scale: f32) -> (f32, f32, f32) {
    let eye_y = 0.012 + p.gaze[1].clamp(-0.034, 0.055);
    let radius = 0.021 + 0.038 * p.eyes.min(1.);
    let sy = 1. + p.stretch;
    let bottom = eye_y - 0.031 * p.eyes - radius.max(0.8 / scale) / sy;
    // Upper envelope of smile*x² + open*sqrt(1-x²), including the lip.
    let curve = 0.044 * p.smile * sy;
    let peak = if curve > p.open * 0.5 {
        curve + p.open * p.open / (4. * curve)
    } else {
        p.open
    };
    let gap = 0.045_f32.max(1.8 / scale);
    let mouth = (-0.18_f32).min(bottom - (peak + 0.021_f32.max(0.8 / scale) + gap) / sy);
    (eye_y, radius, mouth)
}
#[derive(Clone, Copy)]
struct Sample {
    x: f32,
    y: f32,
    z: f32,
    n: [f32; 3],
    fiber: f32,
    phase: f32,
}
/// Static samples of both hemispheres with precomputed normals and fiber offsets.
pub struct Model {
    points: Vec<Sample>,
    density: f32,
}
/// Latitude-dependent lobes preserve a full belly and soften the valleys.
fn surface(a: f32, v: f32) -> [f32; 3] {
    let s = v.sin();
    let h = (5. * a).cos();
    let r = s * (0.81 + s.powi(3) * (0.154 * h - 0.036 * h * h + 0.018 * (3. * a + 1.).sin()));
    [
        r * a.sin(),
        r * a.cos(),
        0.51 * v.cos() * (1. + 0.22 * h * s.powi(4)),
    ]
}
impl Model {
    pub fn new(density: usize) -> Self {
        let mut points = vec![];
        let mut seed = 23u32;
        let mut rand = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as f32 / u32::MAX as f32
        };
        for j in 0..density * 2 {
            let v = PI * (j as f32 + 0.5) / (density * 2) as f32;
            let count = (4.8 * density as f32 * v.sin()).ceil() as usize;
            for i in 0..count {
                let a = TAU * (i as f32 + rand() * 0.64) / count as f32;
                let v = v + (rand() - 0.5) / density as f32;
                let [x, y, z] = surface(a, v);
                let [l, m, o] = surface(a + 0.001, v);
                let [d, e, f] = surface(a, v + 0.001);
                let mut n = [
                    (m - y) * (f - z) - (o - z) * (e - y),
                    (o - z) * (d - x) - (l - x) * (f - z),
                    (l - x) * (e - y) - (m - y) * (d - x),
                ];
                let len = n.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-12);
                for c in &mut n {
                    *c /= len
                }
                let fiber = rand().powi(3);
                let fuzz =
                    0.035 * fiber + 0.005 * (a * 47. + v * 61.).sin() * (v * 83. - a * 19.).cos();
                points.push(Sample {
                    x: x + n[0] * fuzz,
                    y: y + n[1] * fuzz,
                    z: z + n[2] * fuzz,
                    n,
                    fiber,
                    phase: a * 5. / TAU,
                });
            }
        }
        Self {
            points,
            density: density as f32,
        }
    }
    pub fn render(
        &self,
        size: usize,
        p: Pose,
        t: f32,
        angle: f32,
        zoom: f32,
        light: f32,
        effect: &str,
    ) -> Vec<u8> {
        let mut img = vec![0u8; size * size * 4];
        let mut depth = vec![f32::NEG_INFINITY; size * size];
        let scale = size as f32 * 0.428 * zoom;
        let (s, c) = (angle + p.turn).sin_cos();
        let (r, h) = p.tilt.sin_cos();
        let project = |x: f32, y: f32, z: f32| {
            let x = x * (1. - 0.62 * p.stretch);
            let y = y * (1. + p.stretch) + 0.65 * p.stretch;
            let w = x * c + z * s;
            [
                (size as f32 * 0.5 + scale * (w * h - y * r)),
                size as f32 * 0.52 - scale * (y * h + w * r + p.lift),
                z * c - x * s,
            ]
        };
        let mut dot = |[x, y, z]: [f32; 3], radius: f32, col: [u8; 3]| {
            let radius = radius.max(0.8);
            for j in ((y - radius).ceil() as usize)..=((y + radius) as usize).min(size - 1) {
                for i in ((x - radius).ceil() as usize)..=((x + radius) as usize).min(size - 1) {
                    let idx = j * size + i;
                    if depth[idx] <= z
                        && (i as f32 - x).powi(2) + (j as f32 - y).powi(2) <= radius * radius
                    {
                        depth[idx] = z;
                        img[idx * 4..idx * 4 + 4].copy_from_slice(&[col[0], col[1], col[2], 255])
                    }
                }
            }
        };
        let waves: [f32; 6] =
            std::array::from_fn(|i| p.wave * (t * 3.1 + i as f32 * TAU / 5.).sin());
        for q in &self.points {
            let [nx, ny, nz] = q.n;
            let front = nz * c - nx * s;
            if front < -0.23 {
                continue;
            }
            // Blend neighboring tip offsets so the valleys stay stitched during a jump.
            let i = (q.phase as usize).min(4);
            let w = q.phase - i as f32;
            let wave = (waves[i] + (waves[i + 1] - waves[i]) * w * w * (3. - 2. * w))
                * (q.x * q.x + q.y * q.y);
            let pos = project(q.x * (1. + wave), q.y + wave, q.z);
            let key = (-(nx * c + nz * s) * 0.42 + ny * 0.74 + front * 0.52).max(0.);
            let shade = (0.32
                + 0.59 * key
                + 0.09 * q.y
                + 0.155 * q.fiber
                + 0.22 * (1. - front.abs()).powi(3))
                * light;
            let color = [
                (8. + 66. * shade.powi(3)) as u8,
                (46. + 169. * shade) as u8,
                (30. + 82. * shade) as u8,
            ];
            dot(pos, scale * (1.94 - 0.96 * q.fiber) / self.density, color);
        }
        let ink = [12, 21, 24];
        let (eye_y, eye_radius, mouth_y) = face_layout(p, scale);
        for side in [-1., 1.] {
            let x = side * 0.236 + p.gaze[0].clamp(-0.045, 0.045);
            let y = eye_y;
            for i in -12..=12 {
                let u = i as f32 / 12.;
                let flat = (1. - p.eyes * 2.).max(0.);
                dot(
                    project(
                        x + flat * u * 0.072,
                        y + u * 0.031 * p.eyes + flat * 0.029 * u * u,
                        0.546,
                    ),
                    scale * eye_radius,
                    ink,
                )
            }
            if p.eyes > 0.68 && c > 0.25 {
                dot(
                    project(x - 0.016, y + 0.034, 0.558),
                    scale * 0.012,
                    [186, 219, 211],
                )
            }
        }
        for i in -20..=20 {
            let x = i as f32 / 20.;
            dot(
                project(x * 0.08, mouth_y + p.smile * 0.044 * x * x, 0.552),
                scale * (0.021 + p.open * (1. - x * x).sqrt()),
                ink,
            )
        }
        // Effects use a separate, translucent pass. Avoid stacking opacity
        // where successive samples of the same stroke overlap.
        let mut fx = |x: f32, y: f32, r: f32, alpha: f32, color: [u8; 3]| {
            if alpha < 0.01 {
                return;
            }
            let x = size as f32 * 0.5 + x * scale;
            let y = size as f32 * 0.52 - y * scale;
            let r = (scale * r).max(0.7);
            for j in ((y - r - 1.) as usize)..=((y + r + 1.) as usize).min(size - 1) {
                for i in ((x - r - 1.) as usize)..=((x + r + 1.) as usize).min(size - 1) {
                    let coverage = (r + 0.5
                        - ((i as f32 - x).powi(2) + (j as f32 - y).powi(2)).sqrt())
                    .clamp(0., 1.);
                    let pixel = &mut img[(j * size + i) * 4..][..4];
                    let opacity = (255. * alpha * coverage) as u8;
                    if opacity > pixel[3] {
                        pixel[..3].copy_from_slice(&color);
                        pixel[3] = opacity
                    }
                }
            }
        };
        let mint = [201, 244, 224];
        match effect {
            "Thinking" => {
                for i in 0..3 {
                    let k = i as f32;
                    let age = ((t + 0.55 - 0.24 * k).rem_euclid(6.)) / 3.2;
                    fx(
                        0.55 + 0.126 * k,
                        0.57 + 0.106 * k + 0.072 * age,
                        0.024 + 0.012 * k,
                        0.78 * pulse(age),
                        mint,
                    )
                }
            }
            "Limited" => {
                let age = (t + 0.35).rem_euclid(6.5) / 2.5;
                for i in 0..12 {
                    let u = i as f32 / 11.;
                    fx(
                        0.7 + 0.02 * age,
                        0.69 - 0.10 * u - 0.094 * age,
                        0.041 * u,
                        0.78 * pulse(age),
                        [137, 212, 237],
                    )
                }
            }
            "Sleeping" => {
                for i in 0..2 {
                    let age = (t + 1.3 - i as f32 * 2.8).rem_euclid(5.6) / 4.6;
                    let side = 0.09 + 0.045 * age;
                    for j in 0..15 {
                        let u = j as f32 / 14.;
                        for (x, y) in [(u, 0.), (u, 1.), (u, u)] {
                            fx(
                                0.49 + 0.22 * age + x * side,
                                0.42 + 0.42 * age + y * side,
                                0.013,
                                0.74 * pulse(age),
                                mint,
                            )
                        }
                    }
                }
            }
            "Success" | "Sparkle" | "Tool" => {
                let tool = effect == "Tool";
                for (i, (x, y)) in [(0.64, 0.66), (-0.56, 0.72), (0.89, 0.55)]
                    .into_iter()
                    .enumerate()
                {
                    if tool && i > 0 {
                        break;
                    }
                    let age = if tool {
                        0.5
                    } else {
                        (p.reaction_phase - 0.105 * i as f32) / 0.78
                    };
                    let k = if tool {
                        0.56 + 0.12 * (t * 2.3).sin()
                    } else {
                        pulse(age)
                    };
                    for j in -9..=9 {
                        let v = j as f32 / 9.;
                        let l = v * (0.035 + 0.045 * k);
                        for (dx, dy) in [(l * 0.78, 0.), (0., l)] {
                            fx(
                                x + dx,
                                y + dy + 0.10 * age,
                                0.018 - 0.013 * v.abs(),
                                0.9 * k,
                                if tool { mint } else { [255, 226, 147] },
                            )
                        }
                    }
                }
            }
            _ => {}
        }
        img
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn facial_strokes_keep_clearance_during_reactions() {
        for state in STATES {
            let mut motion = Motion::default();
            for action in ACTIONS {
                for frame in 0..36 {
                    let u = frame as f32 / 35.;
                    let pose = motion.step(
                        state,
                        action,
                        u,
                        frame as f32 / 24.,
                        1. / 24.,
                        [-1., -1.],
                        1.,
                        true,
                    );
                    let sy = 1. + pose.stretch;
                    let scale = 80. * 0.428;
                    let (eye, r, mouth) = face_layout(pose, scale);
                    let bottom = (eye - 0.031 * pose.eyes) * sy - r.max(0.8 / scale);
                    for j in 0..=20 {
                        let x = j as f32 / 20.;
                        let top = (mouth + pose.smile * 0.044 * x * x) * sy
                            + (0.021 + pose.open * (1. - x * x).sqrt()).max(0.8 / scale);
                        assert!((bottom - top) * scale > 1.79, "{state} {action} {frame}");
                    }
                }
            }
        }
    }
    #[test]
    fn automatic_hops_stay_small() {
        for action in ["", "Startup", "Success", "Jump"] {
            let mut m = Motion::default();
            for i in 0..600 {
                let t = i as f32 / 30.;
                let p = m.step("Idle", action, t.fract(), t, 1. / 30., [0.; 2], 1., true);
                assert!(p.lift <= if action == "Jump" { 0.18 } else { 0.044 });
            }
        }
    }
    #[test]
    fn all_clips_render_and_settle() {
        let m = Model::new(40);
        let mut fingerprints = std::collections::HashSet::new();
        for state in STATES {
            let mut motion = Motion::default();
            let p = motion.step(state, "", 0., 0.8, 1., [0.; 2], 1., true);
            let img = m.render(80, p, 0.8, 0., 1., 1., state);
            assert!(img.chunks_exact(4).filter(|p| p[3] > 0).count() > 1300);
            assert!(fingerprints.insert(img));
        }
        for action in ACTIONS {
            let mut motion = Motion::default();
            for i in 0..100 {
                let u = i as f32 / 50.;
                let p = motion.step("Idle", action, u, u, 0.025, [0.; 2], 1., false);
                assert!(p.lift.is_finite() && p.stretch.abs() < 0.4);
                if i == 99 {
                    assert!(p.lift.abs() < 0.001)
                }
            }
        }
    }
}
