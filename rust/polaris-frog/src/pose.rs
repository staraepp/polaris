//! How Frogurt moves, and what he wears and carries in each state: the `Pose` and its blending, and
//! the list of things to draw for a pose. A port of the supplied component's `target`, `step` and
//! `place`, with its numbers.

use crate::mesh::{Shapes, DOME, SEAT, clamp, smooth, srgb};
use glam::{EulerRot, Mat4, Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Idle,
    Thinking,
    Working,
    Done,
    Limit,
}

impl State {
    pub const ALL: [State; 5] = [State::Idle, State::Thinking, State::Working, State::Done, State::Limit];

    pub fn label(self) -> &'static str {
        match self {
            State::Idle => "Idle",
            State::Thinking => "Thinking",
            State::Working => "Working",
            State::Done => "Done",
            State::Limit => "At limit",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Thinking => "thinking",
            State::Working => "working",
            State::Done => "done",
            State::Limit => "limit",
        }
    }

    /// What his pill says in this state, if it is open.
    pub fn status(self) -> Option<&'static str> {
        match self {
            State::Thinking => Some("Thinking…"),
            State::Working => Some("Working…"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub tilt: f32,
    pub sx: f32,
    pub sy: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub look_x: f32,
    pub look_y: f32,
    pub size: f32,
    pub squint: f32,
    pub happy: f32,
    pub blink: f32,
    pub glasses: f32,
    pub think: f32,
    pub fly: f32,
    pub swarm: f32,
    pub sweat: f32,
    pub gloom: f32,
}

/// The fields blended exactly (not eased): x, y, tilt, sx, sy and blink.
const EXACT: [usize; 6] = [0, 1, 2, 3, 4, 12];
const BLINK: usize = 12;

impl Pose {
    pub fn rest() -> Pose {
        Pose { x: 0.0, y: 0.0, tilt: 0.0, sx: 1.0, sy: 1.0, yaw: 0.0, pitch: 0.0, look_x: 0.0, look_y: 0.0, size: 1.0, squint: 0.0, happy: 0.0, blink: 0.0, glasses: 0.0, think: 0.0, fly: 0.0, swarm: 0.0, sweat: 0.0, gloom: 0.0 }
    }

    /// Each state's face and props, before any motion.
    pub fn dressed(state: State) -> Pose {
        let mut p = Pose::rest();
        match state {
            State::Thinking => {
                p.look_x = 0.022;
                p.look_y = 0.026;
                p.squint = 1.0;
                p.think = 1.0;
            }
            State::Working => {
                p.glasses = 1.0;
                p.fly = 1.0;
                p.size = 0.92;
            }
            State::Done => {
                p.happy = 1.0;
                p.swarm = 1.0;
            }
            State::Limit => {
                // Startled: eyes wide, gone pale, sweating.
                p.size = 1.32;
                p.sweat = 1.0;
                p.gloom = 1.0;
                p.look_y = 0.006;
            }
            State::Idle => {}
        }
        p
    }

    fn arr(&self) -> [f32; 19] {
        [self.x, self.y, self.tilt, self.sx, self.sy, self.yaw, self.pitch, self.look_x, self.look_y, self.size, self.squint, self.happy, self.blink, self.glasses, self.think, self.fly, self.swarm, self.sweat, self.gloom]
    }

    fn from_arr(a: [f32; 19]) -> Pose {
        Pose { x: a[0], y: a[1], tilt: a[2], sx: a[3], sy: a[4], yaw: a[5], pitch: a[6], look_x: a[7], look_y: a[8], size: a[9], squint: a[10], happy: a[11], blink: a[12], glasses: a[13], think: a[14], fly: a[15], swarm: a[16], sweat: a[17], gloom: a[18] }
    }
}

/// The working fly: a loose orbit round his head, behind it and back.
pub fn fly_path(t: f32) -> Vec3 {
    let a = t * 1.35;
    Vec3::new(1.12 * a.sin() + 0.03 * (t * 13.0).sin(), 1.06 + 0.12 * (t * 2.7).sin() + 0.03 * (t * 17.0).cos(), 0.15 + 0.72 * a.cos())
}

/// Done's flies: a happy swarm circling him, each on its own ring.
pub fn swarm_path(t: f32, i: usize) -> Vec3 {
    let fi = i as f32;
    let a = t * (1.6 + fi * 0.17) + fi * std::f32::consts::TAU / 5.0;
    let r = 1.12 + 0.1 * (fi * 1.7).sin();
    Vec3::new(r * a.sin(), 1.12 + 0.22 * (fi * 2.1).sin() + 0.08 * (t * 4.0 + fi).sin(), 0.05 + 0.6 * a.cos())
}

/// A small, fast random source: his gaze and blinks only need to look unplanned.
#[derive(Clone, Debug)]
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Everything that moves him: the state he is in, where the pointer is, and his current pose.
#[derive(Clone, Debug)]
pub struct Animator {
    pub state: State,
    pub follow_pointer: bool,
    /// The pointer in his box, each axis -1..1, up and right positive.
    pointer: Option<(f32, f32)>,
    pose: Pose,
    from: Option<Pose>,
    blend_at: f32,
    state_since: f32,
    last_state: State,
    blink_at: f32,
    gaze: (f32, f32, f32),
    aim: [f32; 4],
    fly: Vec3,
    fly_last: [Vec3; 5],
    rng: Rng,
}

impl Animator {
    pub fn new(state: State) -> Animator {
        let mut rng = Rng(0x9e37_79b9);
        let blink_at = 1.0 + rng.next() * 2.0;
        Animator {
            state,
            follow_pointer: true,
            pointer: None,
            pose: Pose::dressed(state),
            from: None,
            blend_at: 0.0,
            state_since: 0.0,
            last_state: state,
            blink_at,
            gaze: (0.0, 0.0, 0.0),
            aim: [0.0; 4],
            fly: fly_path(0.0),
            fly_last: [Vec3::ZERO; 5],
            rng,
        }
    }

    pub fn set_pointer(&mut self, pointer: Option<(f32, f32)>) {
        self.pointer = pointer.map(|(x, y)| (clamp(x, -1.0, 1.0), clamp(y, -1.0, 1.0)));
    }

    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// Whether nothing is changing fast, so 30 frames a second read the same as 60. A moving
    /// pointer is the host's to account for.
    pub fn calm(&self, t: f32) -> bool {
        let since = t - self.state_since;
        self.from.is_none() && (self.state == State::Idle || (self.state == State::Done && since > 4.0) || self.state == State::Thinking)
    }

    fn target(&mut self, t: f32) -> Pose {
        let state = self.state;
        let since = t - self.state_since;
        let mut p = Pose::dressed(state);
        let breath = (t * 1.6).sin();
        let calm = state == State::Idle || (state == State::Done && since > 1.2);
        let pointer = if self.follow_pointer { self.pointer } else { None };

        if calm {
            if pointer.is_some() {
                p.look_x = self.aim[0] * 0.026;
                p.look_y = self.aim[1] * 0.02;
            } else {
                if t > self.gaze.2 {
                    self.gaze = ((self.rng.next() - 0.5) * 0.036, (self.rng.next() - 0.5) * 0.022, t + 1.6 + self.rng.next() * 2.6);
                }
                p.look_x = self.gaze.0;
                p.look_y = self.gaze.1;
            }
            p.y = 0.03 * (t * 1.1).sin().max(0.0);
            p.sy = 1.0 + 0.02 * breath;
            p.sx = 1.0 - 0.012 * breath;
            p.tilt = 0.02 * (t * 0.7).sin();
            p.yaw = 0.06 * (t * 0.45).sin();
            if state == State::Done {
                // Eyes open again after the hop, and the flies leave.
                let open = since >= 3.0;
                p.happy = if open { 0.0 } else { 1.0 };
                p.swarm = if open { 0.0 } else { 1.0 };
            }
        } else if state == State::Thinking {
            p.look_x += 0.004 * (t * 0.9).sin();
            p.tilt = 0.06 + 0.015 * (t * 0.8).sin();
            p.yaw = 0.18;
            p.pitch = -0.08;
            p.sy = 1.0 + 0.014 * breath;
        } else if state == State::Working {
            // Eyes on the fly, the head turning after it.
            let dx = clamp(self.fly.x / 1.12, -1.0, 1.0);
            p.look_x = dx * 0.03 * if self.fly.z < 0.0 { 0.5 } else { 1.0 };
            p.look_y = 0.022;
            p.yaw = dx * 0.32;
            p.pitch = -0.1;
            p.tilt = -dx * 0.04;
            p.sy = 1.0 + 0.015 * breath;
        } else if state == State::Done {
            // One hop: crouch, up, land with a squash.
            let u = since / 1.2;
            let pi = std::f32::consts::PI;
            if u < 0.15 {
                let s = (u / 0.15 * pi).sin();
                p.sy = 1.0 - 0.13 * s;
                p.sx = 1.0 + 0.1 * s;
            } else if u < 0.72 {
                let v = (u - 0.15) / 0.57;
                p.y = 0.48 * 4.0 * v * (1.0 - v);
                p.sy = 1.0 + 0.08 * (v * pi).sin();
                p.sx = 1.0 - 0.05 * (v * pi).sin();
            } else if u < 0.9 {
                let s = ((u - 0.72) / 0.18 * pi).sin();
                p.sy = 1.0 - 0.11 * s;
                p.sx = 1.0 + 0.09 * s;
            }
            p.tilt = -0.07 * (u * pi * 2.0).sin();
        } else if state == State::Limit {
            let u = since.rem_euclid(2.2);
            let shake = if u < 0.6 { 1.0 - u / 0.6 } else { 0.0 };
            p.x = 0.04 * (u * 38.0).sin() * shake;
            p.sx = 1.01;
            p.sy = 0.96;
            p.pitch = 0.04;
        }

        // The head turns after the eyes.
        p.x += self.aim[2] * 0.05;
        p.yaw += self.aim[2] * 0.4;
        p.pitch -= self.aim[3] * 0.22;

        if t > self.blink_at + 0.15 {
            self.blink_at = t + if state == State::Limit { 6.0 } else { 3.5 } + self.rng.next() * 3.5;
        }
        let b = (t - self.blink_at) / 0.15;
        if (0.0..=1.0).contains(&b) && p.happy < 0.5 {
            p.blink = if b < 0.4 { b / 0.4 } else { 1.0 - (b - 0.4) / 0.6 };
        }
        p
    }

    /// Advances to time `t` (seconds since he was made), `dt` after the last step.
    pub fn step(&mut self, t: f32, dt: f32) {
        if self.state != self.last_state {
            self.from = Some(self.pose);
            self.blend_at = t;
            self.state_since = t;
            self.last_state = self.state;
        }
        let pointer = if self.follow_pointer { self.pointer } else { None };
        let (px, py) = pointer.unwrap_or((0.0, 0.0));
        let ke = 1.0 - (-dt * 12.0).exp();
        let kh = 1.0 - (-dt * 5.0).exp();
        self.aim[0] += (px - self.aim[0]) * ke;
        self.aim[1] += (py - self.aim[1]) * ke;
        self.aim[2] += (px - self.aim[2]) * kh;
        self.aim[3] += (py - self.aim[3]) * kh;
        self.fly = fly_path(t);
        let goal = self.target(t).arr();
        let s = match self.from {
            Some(_) => ((t - self.blend_at) / 0.4).min(1.0),
            None => 1.0,
        };
        let blend = s * s * s * (s * (s * 6.0 - 15.0) + 10.0);
        let from = self.from.map(|f| f.arr());
        if s >= 1.0 {
            self.from = None;
        }
        let ease = 1.0 - (-dt * 10.0).exp();
        let mut now = self.pose.arr();
        for (k, value) in now.iter_mut().enumerate() {
            let exact = EXACT.contains(&k);
            *value = match from {
                Some(from) if s < 1.0 && exact && k != BLINK => from[k] + (goal[k] - from[k]) * blend,
                _ if exact => goal[k],
                _ => *value + (goal[k] - *value) * ease,
            };
        }
        self.pose = Pose::from_arr(now);
    }

    /// Stands him still: the state's face and props, at a moment where all show.
    pub fn hold(&mut self) {
        self.pose = Pose::dressed(self.state);
        self.fly = fly_path(0.6);
        self.from = None;
    }

    /// What to draw for his pose at time `t`.
    pub fn draws(&mut self, t: f32, shapes: &Shapes, still: bool) -> Vec<Draw> {
        let t = if still { 1.1 } else { t };
        let p = self.pose;
        let fly = self.fly;
        let mut out: Vec<Draw> = Vec::with_capacity(48);
        let lift = clamp(p.y / 0.48, 0.0, 1.0);

        out.push(Draw {
            mesh: MeshId::Shadow,
            model: Mat4::from_translation(Vec3::new(p.x, SEAT - 0.005, 0.0)) * Mat4::from_scale(Vec3::splat(1.0 - lift * 0.4)),
            surface: Surface::shade(1.0 - lift * 0.65),
        });

        let pivot = Mat4::from_translation(Vec3::new(p.x, SEAT + p.y, 0.0)) * Mat4::from_euler(EulerRot::XYZ, p.pitch, p.yaw, p.tilt) * Mat4::from_scale(Vec3::new(p.sx, p.sy, p.sx));
        let frog = pivot * Mat4::from_translation(Vec3::new(0.0, -SEAT, 0.0));

        let grey = srgb("#c8d0c8");
        out.push(Draw { mesh: MeshId::Body, model: frog, surface: Surface::skin(Vec3::ONE.lerp(grey, p.gloom * 0.8), 0.9 * (1.0 - p.gloom * 0.6)) });

        for (i, (pos, normal)) in shapes.eyes.iter().enumerate() {
            let anchor = frog * Mat4::from_translation(*pos - *normal * 0.018) * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Z, *normal) * Quat::from_rotation_z(if i == 0 { -0.05 } else { 0.05 }));
            let squash = (1.0 - 0.9 * p.blink) * (1.0 - 0.56 * p.squint);
            let widen = 1.0 + 0.08 * p.blink + 0.1 * p.squint;
            let open = 1.0 - p.happy;
            if open > 0.02 {
                out.push(Draw {
                    mesh: MeshId::Eye,
                    model: anchor * Mat4::from_translation(Vec3::new(p.look_x, p.look_y - 0.03 * p.squint, 0.0)) * Mat4::from_scale(Vec3::new(p.size * widen, (p.size * squash * open).max(0.001), 1.0)),
                    surface: Surface::ink(),
                });
            }
            if p.happy > 0.02 {
                out.push(Draw {
                    mesh: MeshId::Happy,
                    model: anchor * Mat4::from_translation(Vec3::new(p.look_x * 0.5, 0.0, 0.0)) * Mat4::from_scale(Vec3::splat(p.happy.max(0.001))),
                    surface: Surface::ink(),
                });
            }
        }

        if p.glasses > 0.01 {
            let glasses = frog * Mat4::from_translation(Vec3::new(0.0, (1.0 - p.glasses) * 0.35, 0.0));
            let frame_opacity = clamp(p.glasses * 1.5, 0.0, 1.0);
            for (i, (pos, rot)) in shapes.lens_poses().iter().enumerate() {
                let g = glasses * Mat4::from_rotation_translation(*rot, *pos);
                out.push(Draw { mesh: MeshId::LensRim, model: g, surface: Surface::frame(frame_opacity) });
                out.push(Draw { mesh: MeshId::Lens, model: g, surface: Surface::glass(0.14 * p.glasses) });
                let (mesh, x) = if i == 0 { (MeshId::Temple, 0.2) } else { (MeshId::TempleMirror, -0.2) };
                out.push(Draw { mesh, model: g * Mat4::from_translation(Vec3::new(x, 0.02, 0.0)), surface: Surface::frame(frame_opacity) });
            }
            out.push(Draw { mesh: MeshId::Bridge, model: glasses, surface: Surface::frame(frame_opacity) });
        }

        // Thought bubbles, up and to his right: two small, then a little cloud with three dots in it.
        const BUBBLE_AT: [[f32; 3]; 3] = [[0.78, 0.98, 0.35], [0.93, 1.16, 0.3], [1.0, 1.38, 0.15]];
        let life = (t / 2.6).rem_euclid(1.0);
        for (i, at) in BUBBLE_AT.iter().enumerate() {
            let fi = i as f32;
            let show = smooth(0.04 + fi * 0.12, 0.14 + fi * 0.12, life) * (1.0 - smooth(0.9, 0.98, life)) * p.think;
            if show <= 0.01 {
                continue;
            }
            let scale = (0.5 + 0.5 * show).max(0.001) * (show * 3.0).min(1.0);
            let group = Mat4::from_translation(Vec3::new(at[0] + p.x * 0.6, at[1] + 0.02 * (t * 2.0 + fi).sin(), at[2])) * Mat4::from_scale(Vec3::splat(scale));
            let ball = |x: f32, y: f32, z: f32, r: f32, surface: Surface| Draw {
                mesh: MeshId::Sphere,
                model: group * Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_scale(Vec3::splat(r)),
                surface,
            };
            match i {
                0 => out.push(ball(0.0, 0.0, 0.0, 0.05, Surface::pearl())),
                1 => out.push(ball(0.0, 0.0, 0.0, 0.08, Surface::pearl())),
                _ => {
                    out.push(ball(0.0, 0.0, 0.0, 0.17, Surface::pearl()));
                    out.push(ball(-0.15, -0.05, -0.01, 0.12, Surface::pearl()));
                    out.push(ball(0.15, -0.04, -0.01, 0.12, Surface::pearl()));
                    out.push(ball(0.03, 0.1, -0.03, 0.12, Surface::pearl()));
                    for (j, x) in [-0.075f32, 0.0, 0.075].iter().enumerate() {
                        let y = -0.01 + 0.03 * (t * 7.0 - j as f32 * 0.9).sin().max(0.0);
                        out.push(ball(*x, y, 0.17, 0.027, Surface::ink()));
                    }
                }
            }
        }

        // Flies: one while he works, a swarm when he is done.
        for i in 0..5 {
            let working = if i == 0 { p.fly } else { 0.0 };
            let pop = clamp(p.swarm * 1.4 - i as f32 * 0.08, 0.0, 1.0);
            let amount = working.max(pop);
            if amount <= 0.02 {
                continue;
            }
            // Swarm flies arrive from out wide and leave the same way.
            let mut at = if working >= pop { fly } else { swarm_path(t, i) };
            if working < pop {
                let away = 1.0 - p.swarm;
                at.x *= 1.0 + away * 1.4;
                at.z *= 1.0 + away * 1.4;
                at.y += away * 0.7;
            }
            let position = Vec3::new(at.x + p.x, at.y, at.z);
            let heading = at - self.fly_last[i];
            let yaw = if heading.length_squared() > 1e-8 { heading.x.atan2(heading.z) } else { 0.0 };
            self.fly_last[i] = at;
            let flap = (t * 70.0 + i as f32).sin() * 0.6;
            let group = Mat4::from_translation(position) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(amount));
            let part = |pos: Vec3, rot: f32, scale: Vec3, surface: Surface, mesh: MeshId| Draw { mesh, model: group * Mat4::from_translation(pos) * Mat4::from_rotation_z(rot) * Mat4::from_scale(scale), surface };
            out.push(part(Vec3::ZERO, 0.0, Vec3::new(0.05, 0.042, 0.065), Surface::bug(), MeshId::Sphere));
            out.push(part(Vec3::new(0.0, 0.0, 0.065), 0.0, Vec3::splat(0.032), Surface::bug(), MeshId::Sphere));
            out.push(part(Vec3::new(0.055, 0.042, -0.015), flap, Vec3::new(0.075, 0.006, 0.04), Surface::wing(), MeshId::Sphere));
            out.push(part(Vec3::new(-0.055, 0.042, -0.015), -flap, Vec3::new(0.075, 0.006, 0.04), Surface::wing(), MeshId::Sphere));
        }

        if p.sweat > 0.02 {
            let slide = (t * 0.45).rem_euclid(1.0);
            let scale = 0.085 * p.sweat * smooth(0.0, 0.12, slide) * (1.0 - smooth(0.8, 1.0, slide)) + 0.0001;
            out.push(Draw {
                mesh: MeshId::Drop,
                model: frog * Mat4::from_translation(Vec3::new(0.84, 0.9 - slide * 0.14, 0.32)) * Mat4::from_scale(Vec3::splat(scale)),
                surface: Surface::water(),
            });
        }
        let _ = DOME;
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MeshId {
    Body,
    Eye,
    Happy,
    LensRim,
    Lens,
    Temple,
    TempleMirror,
    Bridge,
    Sphere,
    Drop,
    Shadow,
}

/// How a surface is drawn: opaque, or blended (with or without writing depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Opaque,
    /// Alpha-blended, writes depth: the frame and the water.
    Blend,
    /// Alpha-blended, both faces, no depth: the lenses.
    Glass,
    /// Alpha-blended, front face, no depth: a fly's wings.
    Wing,
    /// The flat, unlit shadow.
    Shade,
}

/// One material: a three.js `MeshPhysicalMaterial`'s settings.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub color: Vec3,
    pub opacity: f32,
    pub roughness: f32,
    pub coat: f32,
    pub coat_roughness: f32,
    /// Sheen colour times sheen strength (black: none).
    pub sheen: Vec3,
    pub sheen_roughness: f32,
    pub vertex_colors: bool,
    pub kind: Kind,
}

impl Surface {
    fn base(color: Vec3, roughness: f32) -> Surface {
        Surface { color, opacity: 1.0, roughness, coat: 0.0, coat_roughness: 0.0, sheen: Vec3::ZERO, sheen_roughness: 1.0, vertex_colors: false, kind: Kind::Opaque }
    }

    /// Matte, soft-touch: a rough surface with a velvet sheen at its edges and only a faint, wide coat.
    pub fn skin(tint: Vec3, sheen: f32) -> Surface {
        Surface { vertex_colors: true, coat: 0.12, coat_roughness: 0.6, sheen: srgb("#eefcb4") * sheen, sheen_roughness: 0.75, ..Surface::base(tint, 0.68) }
    }

    pub fn ink() -> Surface {
        Surface { coat: 1.0, coat_roughness: 0.04, ..Surface::base(srgb("#0a0c09"), 0.12) }
    }

    pub fn frame(opacity: f32) -> Surface {
        Surface { coat: 1.0, coat_roughness: 0.08, opacity, kind: Kind::Blend, ..Surface::base(srgb("#121314"), 0.22) }
    }

    pub fn glass(opacity: f32) -> Surface {
        Surface { opacity, kind: Kind::Glass, ..Surface::base(Vec3::ONE, 0.04) }
    }

    pub fn pearl() -> Surface {
        Surface { coat: 1.0, coat_roughness: 0.1, ..Surface::base(Vec3::ONE, 0.25) }
    }

    pub fn water() -> Surface {
        Surface { coat: 1.0, opacity: 0.92, kind: Kind::Blend, ..Surface::base(srgb("#bfe6ff"), 0.05) }
    }

    pub fn wing() -> Surface {
        Surface { coat: 1.0, opacity: 0.85, kind: Kind::Wing, ..Surface::base(Vec3::ONE, 0.1) }
    }

    pub fn bug() -> Surface {
        Surface { coat: 1.0, coat_roughness: 0.1, ..Surface::base(srgb("#20242b"), 0.25) }
    }

    pub fn shade(opacity: f32) -> Surface {
        Surface { opacity, kind: Kind::Shade, vertex_colors: true, ..Surface::base(Vec3::ZERO, 1.0) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Draw {
    pub mesh: MeshId,
    pub model: Mat4,
    pub surface: Surface,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: &mut Animator, from: f32, secs: f32) -> f32 {
        let dt = 1.0 / 60.0;
        let mut t = from;
        while t < from + secs {
            t += dt;
            a.step(t, dt);
        }
        t
    }

    #[test]
    fn every_state_has_its_own_face_and_props() {
        let working = Pose::dressed(State::Working);
        assert_eq!((working.glasses, working.fly), (1.0, 1.0));
        assert_eq!(Pose::dressed(State::Thinking).think, 1.0);
        assert_eq!(Pose::dressed(State::Done).happy, 1.0);
        let limit = Pose::dressed(State::Limit);
        assert!(limit.size > 1.3 && limit.sweat == 1.0 && limit.gloom == 1.0);
        assert_eq!(Pose::dressed(State::Idle), Pose::rest());
        assert_eq!(State::Thinking.status(), Some("Thinking…"));
        assert_eq!(State::Idle.status(), None);
    }

    #[test]
    fn he_blends_into_a_new_state_and_settles() {
        let mut a = Animator::new(State::Idle);
        let t = run(&mut a, 0.0, 2.0);
        assert!(a.pose().glasses < 0.01);
        a.state = State::Working;
        let t = run(&mut a, t, 1.5);
        assert!(a.pose().glasses > 0.95 && a.pose().fly > 0.95, "glasses on and a fly: {:?}", a.pose());
        assert!((a.pose().size - 0.92).abs() < 0.02);
        a.state = State::Idle;
        run(&mut a, t, 1.5);
        assert!(a.pose().glasses < 0.05);
    }

    #[test]
    fn a_done_frog_hops_then_opens_his_eyes() {
        let mut a = Animator::new(State::Idle);
        let t = run(&mut a, 0.0, 0.5);
        a.state = State::Done;
        let start = t;
        let mut peak = 0.0f32;
        let mut t = t;
        while t < start + 1.2 {
            t += 1.0 / 60.0;
            a.step(t, 1.0 / 60.0);
            peak = peak.max(a.pose().y);
        }
        assert!(peak > 0.4, "the hop clears 0.4: {peak}");
        assert!(a.pose().happy > 0.9, "happy eyes while the flies circle");
        run(&mut a, t, 3.5);
        assert!(a.pose().happy < 0.05 && a.pose().swarm < 0.05, "eyes open, flies gone");
    }

    #[test]
    fn a_limit_frog_shakes_then_stills() {
        let mut a = Animator::new(State::Limit);
        a.step(0.0, 0.016);
        let mut max_x = 0.0f32;
        let mut t = 0.0;
        while t < 0.6 {
            t += 1.0 / 60.0;
            a.step(t, 1.0 / 60.0);
            max_x = max_x.max(a.pose().x.abs());
        }
        assert!(max_x > 0.02, "he shakes: {max_x}");
        run(&mut a, t, 0.6);
        assert!(a.pose().x.abs() < 0.001 + 1e-3);
    }

    #[test]
    fn the_pointer_turns_his_head_and_eyes() {
        let mut a = Animator::new(State::Idle);
        a.set_pointer(Some((5.0, 0.0)));
        run(&mut a, 0.0, 2.0);
        assert!(a.pose().look_x > 0.02, "eyes right: {}", a.pose().look_x);
        assert!(a.pose().yaw > 0.2, "head follows: {}", a.pose().yaw);
        a.follow_pointer = false;
        a.set_pointer(Some((-1.0, 0.0)));
        run(&mut a, 2.0, 3.0);
        assert!(a.pose().yaw.abs() < 0.2, "an ignored pointer lets the head come back");
    }

    #[test]
    fn what_he_wears_is_drawn() {
        let shapes = Shapes::build();
        let count = |state: State, mesh: MeshId| {
            let mut a = Animator::new(state);
            a.hold();
            a.draws(1.1, &shapes, true).iter().filter(|d| d.mesh == mesh).count()
        };
        assert_eq!(count(State::Idle, MeshId::Body), 1);
        assert_eq!(count(State::Idle, MeshId::Eye), 2);
        assert_eq!(count(State::Idle, MeshId::LensRim), 0);
        assert_eq!(count(State::Working, MeshId::LensRim), 2);
        assert_eq!(count(State::Working, MeshId::Bridge), 1);
        assert_eq!(count(State::Done, MeshId::Happy), 2);
        assert_eq!(count(State::Done, MeshId::Eye), 0);
        assert_eq!(count(State::Limit, MeshId::Drop), 1);
        assert!(count(State::Done, MeshId::Sphere) >= 5 * 4, "a swarm of flies");
        assert!(count(State::Thinking, MeshId::Sphere) >= 3, "thought bubbles");
    }
}
