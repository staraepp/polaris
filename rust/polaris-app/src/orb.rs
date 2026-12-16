//! The activity orb: an animated dotted sphere for what an agent is doing. A port of the
//! `thinking-orbs` component supplied with the task (the `@yogesharc/thinking-orbs` engine): eight
//! states, most with variants, on a Fibonacci sphere (or Background · Spiral's eight arms), drawn as
//! circles in one ink, with the same clocks, easings and constants, so it moves as the original does.
//!
//! One clock per look (state and speed) keeps every orb of that look in phase, and a frame's gap is
//! capped at 100 ms so a window coming back from the background carries on instead of jumping.

use crate::app::Msg;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const TAU: f64 = PI * 2.0;
const GOLDEN: f64 = PI * (3.0 - 2.236_067_977_499_79);

/// What an agent is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Base,
    Working,
    Reasoning,
    Searching,
    Background,
    Retrying,
    Compacting,
    Waiting,
}

impl State {
    pub const ALL: [State; 8] = [State::Base, State::Working, State::Reasoning, State::Searching, State::Background, State::Retrying, State::Compacting, State::Waiting];

    /// The looks each state comes in, `default` first (the component's `VARIANTS`).
    pub fn variants(self) -> &'static [&'static str] {
        match self {
            State::Base | State::Waiting => &["default"],
            State::Working => &["default", "gyro"],
            State::Reasoning => &["default", "twins"],
            State::Searching => &["default", "lighthouse"],
            State::Background => &["default", "spiral"],
            State::Retrying => &["default", "surge"],
            State::Compacting => &["default", "squeeze", "fuse"],
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            State::Base => "base",
            State::Working => "working",
            State::Reasoning => "reasoning",
            State::Searching => "searching",
            State::Background => "background",
            State::Retrying => "retrying",
            State::Compacting => "compacting",
            State::Waiting => "waiting",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            State::Base => "Idle",
            State::Working => "Working",
            State::Reasoning => "Thinking",
            State::Searching => "Searching the web",
            State::Background => "Background tasks",
            State::Retrying => "Retrying",
            State::Compacting => "Compacting context",
            State::Waiting => "Waiting for the limit to reset",
        }
    }

    pub fn from_id(id: &str) -> Option<State> {
        State::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// What the drawing keys on: a state with one of its variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Base,
    Working,
    WorkingGyro,
    Reasoning,
    ReasoningTwins,
    Searching,
    SearchingLighthouse,
    Background,
    BackgroundSpiral,
    Retrying,
    RetryingSurge,
    Compacting,
    CompactingSqueeze,
    CompactingFuse,
    Waiting,
}

impl Look {
    /// A state and a variant of it; a variant the state does not have falls back to its default.
    pub fn of(state: State, variant: &str) -> Look {
        match (state, variant) {
            (State::Working, "gyro") => Look::WorkingGyro,
            (State::Reasoning, "twins") => Look::ReasoningTwins,
            (State::Searching, "lighthouse") => Look::SearchingLighthouse,
            (State::Background, "spiral") => Look::BackgroundSpiral,
            (State::Retrying, "surge") => Look::RetryingSurge,
            (State::Compacting, "squeeze") => Look::CompactingSqueeze,
            (State::Compacting, "fuse") => Look::CompactingFuse,
            (State::Base, _) => Look::Base,
            (State::Working, _) => Look::Working,
            (State::Reasoning, _) => Look::Reasoning,
            (State::Searching, _) => Look::Searching,
            (State::Background, _) => Look::Background,
            (State::Retrying, _) => Look::Retrying,
            (State::Compacting, _) => Look::Compacting,
            (State::Waiting, _) => Look::Waiting,
        }
    }

    /// Time for one full turn, ms. Retrying's two set their own pace in [`yaw_of`].
    fn period(self) -> f64 {
        match self {
            Look::Base | Look::Reasoning | Look::ReasoningTwins => 6500.0,
            Look::Working | Look::WorkingGyro => 3000.0,
            Look::Compacting | Look::CompactingSqueeze | Look::CompactingFuse => 10000.0,
            _ => 13000.0,
        }
    }

    fn reasoning(self) -> bool {
        matches!(self, Look::Reasoning | Look::ReasoningTwins)
    }

    fn compacting(self) -> bool {
        matches!(self, Look::Compacting | Look::CompactingFuse)
    }
}

// ---------------------------------------------------------------- maths

fn ease(x: f64) -> f64 {
    (1.0 - (PI * x).cos()) / 2.0
}

fn hash(n: f64) -> f64 {
    let s = (n * 127.1).sin() * 43758.5453;
    s - s.floor()
}

fn dist2(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// The `k` points nearest `pts[i]`, nearest first: one pass keeping a short sorted list.
pub fn nearest(pts: &[[f64; 3]], i: usize, k: usize) -> Vec<usize> {
    let (mut idx, mut d): (Vec<usize>, Vec<f64>) = (vec![], vec![]);
    for j in 0..pts.len() {
        if j == i {
            continue;
        }
        let e = dist2(&pts[i], &pts[j]);
        let mut at = idx.len();
        if at == k {
            if e >= d[k - 1] {
                continue;
            }
            at -= 1;
        }
        while at > 0 && d[at - 1] > e {
            if at < idx.len() {
                idx[at] = idx[at - 1];
                d[at] = d[at - 1];
            } else {
                idx.push(idx[at - 1]);
                d.push(d[at - 1]);
            }
            at -= 1;
        }
        if at < idx.len() {
            idx[at] = j;
            d[at] = e;
        } else {
            idx.push(j);
            d.push(e);
        }
    }
    idx
}

/// A spring settling from 0 to 1: about 22 % past, ~5 % under, landing exactly on 1 at x = 1.
fn spring(x: f64) -> f64 {
    1.0 - (-4.5 * x).exp() * (3.0 * PI * x).cos() - x * (-4.5f64).exp()
}

/// Retrying's spin at `t` for speed `w` (rad/ms), every 3.2 s: turns 2 s, brakes over 0.2 s, springs
/// back 60 % of what it turned over 0.8 s, then speeds up again over 0.2 s. Whole cycles stack, so it never jumps.
fn rewind(t: f64, w: f64) -> f64 {
    let p = 3200.0;
    let k = (t / p).floor();
    let u = t - k * p;
    let back = 0.6 * 2100.0 * w;
    let fwd = (2000.0 + 100.0 + 100.0) * w;
    let a = if u < 2000.0 {
        u * w
    } else if u < 2200.0 {
        let x = (u - 2000.0) / 200.0;
        (2000.0 + 200.0 * (x - x * x / 2.0)) * w
    } else if u < 3000.0 {
        2100.0 * w - back * spring((u - 2200.0) / 800.0)
    } else {
        let x = (u - 3000.0) / 200.0;
        2100.0 * w - back + 100.0 * x * x * w
    };
    k * (fwd - back) + a
}

fn yaw_of(look: Look, t: f64) -> f64 {
    match look {
        // The rewind at double time, at half the rate, so it still averages 4.5 s a turn.
        Look::Retrying => rewind(2.0 * t, TAU / 9000.0),
        // Every turn, at 3.25 s, starts fast and eases out, then the next launches straight away.
        Look::RetryingSurge => {
            let turns = t / 3250.0;
            let u = turns - turns.floor();
            (turns.floor() + (1.0 - (1.0 - u).powi(3))) * TAU
        }
        _ => t / look.period() * TAU,
    }
}

/// Working's ring axis in view space: tipped 30° toward you, then rolled 10° so its right end rides higher.
fn ring_axis() -> [f64; 3] {
    let (tip, roll) = (30f64.to_radians(), 10f64.to_radians());
    [-roll.sin() * tip.cos(), roll.cos() * tip.cos(), tip.sin()]
}

/// Gyro and Squeeze: the ends turn up to this far (rad) against the middle, opposite ways.
const TWIST: f64 = 1.4;
/// Lighthouse: its beam leans this far (rad) right, and its trail dies out this far behind it.
const TRAIL: f64 = PI / 2.0;

// Searching: a lens hops between spots on the front of the sphere. Each hop is one segment: it
// glides for the first MOVE of it, then lingers on the spot.
const LENS_MS: f64 = 1800.0;
const MOVE: f64 = 0.4;
const LENS: f64 = 0.6;

/// The k-th spot, in view space (z toward you). Kept 15–45° off centre, never on the rim.
fn spot(k: f64) -> [f64; 3] {
    let phi = k * 2.45 + hash(k) * 1.5;
    let theta = (15.0 + 30.0 * hash(k + 0.5)).to_radians();
    [theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos()]
}

fn lens_at(t: f64) -> [f64; 3] {
    let k = (t / LENS_MS).floor();
    let u = t / LENS_MS - k;
    let e = if u < MOVE { (1.0 - (u / MOVE * PI).cos()) / 2.0 } else { 1.0 };
    let (a, b) = (spot(k), spot(k + 1.0));
    let v = [a[0] + (b[0] - a[0]) * e, a[1] + (b[1] - a[1]) * e, a[2] + (b[2] - a[2]) * e];
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

/// Reasoning's walk: a hop every HOP ms to one of the REACH nearest dots, with the last TAIL lit
/// and fading. WALK dots of each walk are kept.
const HOP: f64 = 220.0;
const TAIL: usize = 5;
const REACH: usize = 24;
const WALK: usize = 16;

/// Background · Spiral's eight arms, wound pole to pole, turning a radian of longitude per radian
/// of latitude. Toward the poles every other arm stops where they'd crowd, then every other of
/// those, so the caps fill without clotting.
fn arms(count: usize) -> Vec<[f64; 3]> {
    let at = |lat: f64, lon: f64| [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()];
    let g = (4.0 * PI / count as f64).sqrt();
    let n = 8usize;
    let along = 0.6 * g;
    let mut out = vec![];
    for m in 0..n {
        let room = if m > 0 { (m & m.wrapping_neg()) as f64 } else { n as f64 };
        let lim = (85f64.to_radians()).min((1f64.min(g * n as f64 / (TAU * room))).acos());
        // Each arm starts at its own offset so the dots don't line up into rings across arms.
        let mut lat = -lim + ((m as f64 * 0.618) % 1.0) * along;
        while lat <= lim {
            out.push(at(lat, m as f64 / n as f64 * TAU - lat));
            lat += along / (1.0 + lat.cos().powi(2)).sqrt();
        }
    }
    out
}

/// Where the dots sit: on a unit sphere, a Fibonacci spiral, or for Background · Spiral, eight arms.
fn distribute(look: Look, count: usize) -> Vec<[f64; 3]> {
    if look == Look::BackgroundSpiral {
        return arms(count);
    }
    (0..count)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / count as f64;
            let r = (1.0 - y * y).sqrt();
            let th = i as f64 * GOLDEN;
            [r * th.cos(), y, r * th.sin()]
        })
        .collect()
}

// ---------------------------------------------------------------- clocks

/// One clock (ms) per look and speed, so every orb of it stays in phase.
fn tick(look: Look, speed: f64) -> f64 {
    static CLOCKS: OnceLock<Mutex<HashMap<(Look, u64), (f64, f64)>>> = OnceLock::new();
    static START: OnceLock<Instant> = OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    let mut clocks = CLOCKS.get_or_init(Default::default).lock().unwrap();
    let c = clocks.entry((look, speed.to_bits())).or_insert((0.0, now));
    // A frame's timestamp can predate the clock's own, so never step back.
    if now > c.1 {
        c.0 += (now - c.1).min(100.0) * speed;
        c.1 = now;
    }
    c.0
}

// ---------------------------------------------------------------- the drawing

/// One dot placed on screen, in px of an orb `size` wide.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub a: f64,
}

/// The walkers' state: where each walk has been (head last) and how many hops were taken.
struct Walk {
    walks: Vec<Vec<usize>>,
    hops: i64,
}

/// The dots of a look, and what the walk needs.
pub struct Sphere {
    look: Look,
    size: f64,
    pts: Vec<[f64; 3]>,
    near: Vec<Vec<usize>>,
    walk: Walk,
    /// A dot's radius at rest.
    rs: f64,
}

impl Sphere {
    pub fn new(look: Look, size: f64, density: f64, dot_size: f64) -> Sphere {
        // Background's orb has a quarter of the dots, so each comes out twice the size.
        let dens = if look == Look::Background { 1.0 } else { 4.0 };
        let count = ((size * dens * density).round() as usize).max(8);
        // Dots shrink as they multiply, so the sphere's coverage holds steady.
        let rs = (size / 64.0).powf(0.6) * (0.72 * (4.0 / dens).sqrt()) * dot_size;
        let pts = distribute(look, count);
        // A walk needs somewhere to go: with under two dots, Reasoning just spins.
        let near = if look.reasoning() && pts.len() > 1 { (0..pts.len()).map(|i| nearest(&pts, i, REACH)).collect() } else { vec![] };
        let walks = vec![vec![]; if look == Look::ReasoningTwins { 2 } else { 1 }];
        Sphere { look, size, pts, near, walk: Walk { walks, hops: 0 }, rs }
    }

    pub fn len(&self) -> usize {
        self.pts.len()
    }

    /// Every dot at time `t` (ms), tilted `tilt` degrees from above.
    pub fn place(&mut self, t: f64, tilt: f64) -> Vec<Placed> {
        let look = self.look;
        let (size, rs) = (self.size, self.rs);
        let (c, big_r) = (size / 2.0, size / 2.0 * 0.8);
        let period = look.period();
        let yaw = yaw_of(look, t);
        // Working · Gyro's axis circles every 5 s like a spinning top's, tipping ±10° toward you and leaning ±12° side to side.
        let gyro = (look == Look::WorkingGyro).then(|| t / 5000.0 * TAU);
        let pitch = (tilt + gyro.map_or(0.0, |g| 10.0 * g.cos())).to_radians();
        let roll = gyro.map_or(0.0, |g| (12.0 * g.sin()).to_radians());
        let (sr, cr) = (roll.sin(), roll.cos());
        let (sy, cy, st, ct) = (yaw.sin(), yaw.cos(), pitch.sin(), pitch.cos());
        let pts = &self.pts;
        // How far a dot faces you right now, which the walk steers by.
        let facing = |k: usize| pts[k][1] * st + (-pts[k][0] * sy + pts[k][2] * cy) * ct;

        // Reasoning: how lit each dot on the walk's tail is, the head brightest.
        let mut lit: HashMap<usize, f64> = HashMap::new();
        if look.reasoning() && pts.len() > 1 {
            let s = t / HOP;
            let (n, f) = (s.floor() as i64, s - s.floor());
            if self.walk.walks[0].is_empty() {
                // The first walker starts at the dot facing you most; a second, at a front dot well away from it.
                let first = (0..pts.len()).fold(0, |b, k| if facing(k) > facing(b) { k } else { b });
                let apart = |k: usize| facing(k) + dist2(&pts[k], &pts[first]);
                let second = (0..pts.len()).fold(0, |b, k| if apart(k) > apart(b) { k } else { b });
                for (w, walk) in self.walk.walks.iter_mut().enumerate() {
                    walk.push(if w == 1 { second } else { first });
                }
            }
            self.walk.hops = self.walk.hops.max(n - WALK as i64);
            while self.walk.hops < n {
                self.walk.hops += 1;
                let hops = self.walk.hops;
                // Both walkers decide from where the other's head was before this hop.
                let heads: Vec<usize> = self.walk.walks.iter().map(|w| *w.last().unwrap()).collect();
                for w in 0..self.walk.walks.len() {
                    let walk = &mut self.walk.walks[w];
                    let from = *walk.last().unwrap();
                    let recent: Vec<usize> = walk.iter().rev().take(8).copied().collect();
                    let (mut best, mut score) = (None, f64::NEG_INFINITY);
                    // With two walkers, each also pushes away from the other's head, up to ~45° apart.
                    let other = (look == Look::ReasoningTwins).then(|| heads[1 - w]);
                    for (j, &k) in self.near[from].iter().enumerate() {
                        let apart = other.map_or(0.0, |o| 1.2 * dist2(&pts[k], &pts[o]).sqrt().min(0.8));
                        let sc = facing(k) + 0.35 * hash((hops * 31) as f64 + j as f64 + w as f64 * 977.0) + apart;
                        if !recent.contains(&k) && sc > score {
                            score = sc;
                            best = Some(k);
                        }
                    }
                    // With only a handful of dots every neighbour can be recent, so it hops back to the nearest.
                    walk.push(best.unwrap_or(self.near[from][0]));
                    if walk.len() > WALK {
                        walk.remove(0);
                    }
                }
            }
            for walk in &self.walk.walks {
                for j in (0..TAIL).rev() {
                    let Some(k) = walk.len().checked_sub(1 + j).map(|i| walk[i]) else { continue };
                    let v = if j == 0 { ease((f * 2.0).min(1.0)) } else { 1.0 - ((j - 1) as f64 + f) / TAIL as f64 };
                    let e = lit.entry(k).or_insert(0.0);
                    *e = e.max(v);
                }
            }
        }

        // Waiting: a comet's head runs round a lap every 2 s on screen, spiralling from 70° north to
        // 70° south every 6 s. `ahead` is how fast it moves over the sphere's own surface, in rad/ms.
        let head = t / 2000.0 * TAU + yaw;
        let ahead = TAU / 2000.0 + TAU / period;
        let head_lat = |tt: f64| 70f64.to_radians() * (1.0 - 2.0 * (tt.rem_euclid(6000.0) / 6000.0));
        // It fades in and out over the first and last ~10 % of each descent, so the jump back to the top doesn't show.
        let glow = (3.0 * (PI * (t % 6000.0 / 6000.0)).sin()).min(1.0);
        // The lens lives in view space, so it searches the face you see while the sphere turns under it.
        let lens = (look == Look::Searching).then(|| lens_at(t));
        // Gyro and Squeeze twist back and forth every 2.6 s, Gyro at half the twist.
        let tw = match look {
            Look::WorkingGyro => 0.5 * (t / 2600.0 * TAU).sin(),
            Look::CompactingSqueeze => (t / 2600.0 * TAU).sin(),
            _ => 0.0,
        };
        // Compacting: a line crosses left to right over 2 s, packing what it's passed, then all lets go
        // over 0.8 s. Compacting springs back past loose; Fuse burns out like a firework, with no bounce.
        let sweep = look.compacting().then(|| {
            let u = (t % 2800.0) / 2800.0;
            let s = (u - 0.7) / 0.3;
            let release = if look == Look::CompactingFuse {
                (1.0 - s).powi(3)
            } else if s < 0.45 {
                1.0 - 1.25 * ease(s / 0.45)
            } else if s < 0.7 {
                -0.25 * (1.0 - (s - 0.45) / 0.25).powi(2)
            } else {
                0.0
            };
            (-1.15 + 2.3 * (u / 0.7).min(1.0), if u < 0.7 { 1.0 } else { release })
        });
        let axis = ring_axis();

        let mut out = Vec::with_capacity(pts.len());
        for (i, &[x, y, z]) in pts.iter().enumerate() {
            // Twist turns each dot by an angle that grows with its height: top and bottom opposite ways.
            let turn = yaw + TWIST * tw * y;
            let (ly, lc) = if tw != 0.0 { (turn.sin(), turn.cos()) } else { (sy, cy) };
            let z1 = -x * ly + z * lc;
            let (mut vx, mut vy) = (x * lc + z * ly, y * ct - z1 * st);
            let vz = y * st + z1 * ct;
            let d = (vz + 1.0) / 2.0;
            let mut r = (0.5 + 1.4 * d) * rs;
            // Opacity ramps from 0 just behind the rim to 1 at the front, so the back fades instead of leaving a haze.
            let mut a = ((d - 0.3) / 0.7).max(0.0);
            if let Some(lens) = lens {
                // By direction, not position: a solid's dots sit at different distances from the centre.
                let ang = ((vx * lens[0] + vy * lens[1] + vz * lens[2]) / (vx * vx + vy * vy + vz * vz).sqrt().max(1e-12)).min(1.0).acos();
                let w = if ang < LENS { (1.0 - (ang / LENS).powi(2)).powi(2) } else { 0.0 };
                // Dim what's outside the lens. At 24px and under, dots are ~1px and growth alone barely reads, so it enlarges harder.
                a *= 1.0 - 0.55 * (1.0 - w);
                if size <= 24.0 {
                    r *= 1.0 + 0.5 * w;
                }
                if w > 0.0 {
                    // Swell out of the surface, then spread away from the lens centre like a magnifier, and enlarge.
                    vx *= 1.0 + 0.12 * w;
                    vy *= 1.0 + 0.12 * w;
                    vx += (vx - lens[0]) * 0.35 * w;
                    vy += (vy - lens[1]) * 0.35 * w;
                    r *= 1.0 + 0.9 * w;
                    a += (1.0 - a) * w;
                }
            }
            if let Some((at, hold)) = sweep {
                // Packed dots pull in and shrink, fully once the line is 0.2 past them: Compacting by 30 %
                // and 45 %, Fuse by 20 % and 30 %, fading them to half as well.
                let q = vx;
                let w = ((at - q) / 0.2).clamp(0.0, 1.0) * hold;
                let k = if look == Look::Compacting { 1.5 } else { 1.0 };
                vx *= 1.0 - 0.2 * k * w;
                vy *= 1.0 - 0.2 * k * w;
                r *= 1.0 - 0.3 * k * w;
                if look == Look::CompactingFuse {
                    a *= 1.0 - 0.5 * w;
                    // Fuse's line burns on the near half only, dots at it growing and lighting up.
                    let g = (-((q - at) / 0.08).powi(2)).exp() * hold.max(0.0) * (d / 0.5).min(1.0);
                    r *= 1.0 + 0.8 * g;
                    a += (1.0 - a) * g;
                }
            }
            if look == Look::Working {
                // Every 1.7 s a ring of light runs down the sphere over 1.2 s, through the back as well as the
                // front. What it's passed pulls in 8 % and shrinks 15 %, then lets go over 0.5 s.
                let u = t % 1700.0;
                let at = 1.3 - 2.6 * ease((u / 1200.0).min(1.0));
                let q = vx * axis[0] + vy * axis[1] + vz * axis[2];
                let g = if u < 1200.0 { (-((q - at) / 0.2).powi(2)).exp() } else { 0.0 };
                r *= 1.0 + 0.6 * g;
                a += (1.0 - a) * g;
                let w = ((q - at) / 0.2).clamp(0.0, 1.0) * if u < 1200.0 { 1.0 } else { 1.0 - (1.6 * ((u - 1200.0) / 800.0)).min(1.0) };
                vx *= 1.0 - 0.08 * w;
                vy *= 1.0 - 0.08 * w;
                r *= 1.0 - 0.15 * w;
            }
            if look == Look::SearchingLighthouse {
                // A beam leaning 30° right circles the axis, a lap every 2.5 s, crossing the face left to
                // right, with a trail dying out 90° behind it. It's full on the near half and a quarter
                // behind, over a sphere resting at 50 %.
                a *= 0.5;
                let lean = 30f64.to_radians();
                let (lr, lc) = (lean.sin(), lean.cos());
                let across = vx * lc - vy * lr;
                let toward = -st * (vx * lr + vy * lc) + ct * vz;
                let off = across.atan2(toward) - ((t / 2500.0 % 1.0) * TAU - PI);
                let dphi = (((off + PI) % TAU) + TAU) % TAU - PI;
                let beam = if dphi < 0.0 { (1.0 + dphi / TRAIL).max(0.0) } else { (-(dphi / 0.45).powi(2)).exp() };
                let g = beam * (0.25 + 0.75 * ((d - 0.4) / 0.3).clamp(0.0, 1.0));
                r *= 1.0 + 0.6 * g;
                a += (1.0 - a) * g;
            }
            if look.reasoning() {
                // The sphere rests at 50 %, so only the walk reaches full.
                let spark = lit.get(&i).copied().unwrap_or(0.0);
                a *= 0.5;
                if spark != 0.0 {
                    r *= 1.0 + 0.8 * spark;
                    a += (1.0 - a) * spark;
                }
            }
            if look == Look::Waiting {
                // A sharp head and a long fading tail, lit round the back too, over a sphere at 50 %.
                // Its width is measured along the surface, so it keeps its size away from the equator.
                let lat = (y / (x * x + y * y + z * z).sqrt().max(1e-12)).asin();
                let lon = z.atan2(x);
                let off = (lon - head).sin().atan2((lon - head).cos());
                let along = off * lat.cos();
                let width = if off * ahead > 0.0 { 0.12 } else { 1.0 };
                let g = (-((lat - head_lat(t + off / ahead)) / 0.28).powi(2)).exp() * (-(along / width).powi(2)).exp();
                let w = glow * g.powf(0.6);
                a = a * 0.5 + (1.0 - a * 0.5) * w;
                r *= 1.0 + 1.1 * w;
            }
            if roll != 0.0 {
                (vx, vy) = (vx * cr - vy * sr, vx * sr + vy * cr);
            }
            out.push(Placed { x: c + vx * big_r, y: c - vy * big_r, r: r.max(0.45), a: a.clamp(0.0, 1.0) });
        }
        out
    }
}

/// The canvas program: one orb, in `color`, at `speed` (1 is as designed).
pub struct Orb {
    pub look: Look,
    pub color: Color,
    pub speed: f32,
}

pub struct OrbState(RefCell<Option<Sphere>>);

impl Default for OrbState {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl canvas::Program<Msg> for Orb {
    type State = OrbState;

    fn update(&self, _: &mut OrbState, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        matches!(event, iced::Event::Window(iced::window::Event::RedrawRequested(_))).then(canvas::Action::request_redraw)
    }

    fn draw(&self, state: &OrbState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let size = bounds.width.min(bounds.height) as f64;
        let mut slot = state.0.borrow_mut();
        // Every orb is tuned to read at 20 px; the sphere is built for the size it is drawn at.
        if slot.as_ref().is_none_or(|s| s.look != self.look || (s.size - size).abs() > 0.5) {
            *slot = Some(Sphere::new(self.look, size, 1.0, 1.0));
        }
        let sphere = slot.as_mut().unwrap();
        let t = tick(self.look, f64::from(self.speed));
        let mut frame = Frame::new(renderer, bounds.size());
        for d in sphere.place(t, 20.0) {
            // A hidden dot stays hidden wherever it is.
            if d.a < 0.005 {
                continue;
            }
            frame.fill(&Path::circle(Point::new(d.x as f32, d.y as f32), d.r as f32), Color { a: self.color.a * d.a as f32, ..self.color });
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_counts_follow_the_component() {
        // 20 px: 80 dots, Background a quarter of that, Spiral its own arms.
        assert_eq!(Sphere::new(Look::Base, 20.0, 1.0, 1.0).len(), 80);
        assert_eq!(Sphere::new(Look::Background, 20.0, 1.0, 1.0).len(), 20);
        assert_eq!(Sphere::new(Look::Base, 4.0, 1.0, 1.0).len(), 16, "never fewer than 8 after scaling: 4 px × 4");
        let spiral = Sphere::new(Look::BackgroundSpiral, 20.0, 1.0, 1.0);
        assert!(spiral.len() > 20 && spiral.pts.iter().all(|p| (dist2(p, &[0.0; 3]).sqrt() - 1.0).abs() < 1e-9), "arms lie on the unit sphere");
    }

    #[test]
    fn the_nearest_dots_are_sorted_and_exclude_the_dot() {
        let pts = distribute(Look::Base, 80);
        let near = nearest(&pts, 5, REACH);
        assert_eq!(near.len(), REACH);
        assert!(!near.contains(&5));
        let d: Vec<f64> = near.iter().map(|&j| dist2(&pts[5], &pts[j])).collect();
        assert!(d.windows(2).all(|w| w[0] <= w[1]), "nearest first");
        let best = (0..80).filter(|&j| j != 5).map(|j| dist2(&pts[5], &pts[j])).fold(f64::MAX, f64::min);
        assert_eq!(d[0], best);
        assert_eq!(nearest(&pts[..3], 0, 24).len(), 2, "fewer dots than asked");
    }

    #[test]
    fn retrying_turns_forward_and_never_jumps() {
        let w = TAU / 9000.0;
        let mut last = rewind(0.0, w);
        let mut worst = 0.0f64;
        for ms in 1..40_000 {
            let now = rewind(ms as f64, w);
            worst = worst.max((now - last).abs());
            last = now;
        }
        // The return spring travels 1260*w in 800 ms, with a decaying sinusoidal velocity.
        let bound = 1260.0 / 800.0 * (4.5_f64.hypot(3.0 * PI) + (-4.5_f64).exp());
        assert!(worst <= w * bound, "step exceeds spring velocity bound: {worst}");
        for edge in [2000., 2200., 3000., 3200.] {
            assert!((rewind(edge + 1e-6, w) - rewind(edge - 1e-6, w)).abs() < 3e-6 * bound * w);
        }
        assert!(rewind(32_000.0, w) > rewind(0.0, w) + 10.0 * w * 1000.0 / 10.0, "net progress across cycles");
        assert!((spring(1.0) - 1.0).abs() < 1e-12 && spring(0.0).abs() < 1e-12);
    }

    #[test]
    fn every_look_places_every_dot_inside_the_orb() {
        for state in State::ALL {
            for variant in state.variants() {
                let look = Look::of(state, variant);
                let mut s = Sphere::new(look, 20.0, 1.0, 1.0);
                for step in 0..300 {
                    let dots = s.place(step as f64 * 97.0, 20.0);
                    assert_eq!(dots.len(), s.len());
                    for d in dots {
                        assert!(d.x.is_finite() && d.y.is_finite() && d.r.is_finite() && d.a.is_finite(), "{look:?} at step {step}");
                        assert!((-6.0..26.0).contains(&d.x) && (-6.0..26.0).contains(&d.y), "{look:?} strays to {},{}", d.x, d.y);
                        assert!((0.0..=1.0).contains(&d.a) && d.r >= 0.45);
                    }
                }
            }
        }
    }

    #[test]
    fn reasoning_lights_a_walk_and_twins_keep_apart() {
        let mut one = Sphere::new(Look::Reasoning, 20.0, 1.0, 1.0);
        let mut two = Sphere::new(Look::ReasoningTwins, 20.0, 1.0, 1.0);
        let (mut lit_one, mut lit_two) = (0, 0);
        for step in 0..60 {
            let t = step as f64 * HOP + 50.0;
            lit_one = lit_one.max(one.place(t, 20.0).iter().filter(|d| d.r > one.rs * 1.9).count());
            lit_two = lit_two.max(two.place(t, 20.0).iter().filter(|d| d.r > two.rs * 1.9).count());
        }
        assert!(lit_one >= 1, "the head of the walk is lit");
        assert!(lit_two >= lit_one, "two walkers light at least as many");
        assert_eq!(two.walk.walks.len(), 2);
        assert!(one.walk.walks[0].len() <= WALK + 1, "the walk keeps only its recent dots");
    }

    #[test]
    fn states_and_variants_resolve() {
        assert_eq!(Look::of(State::Compacting, "fuse"), Look::CompactingFuse);
        assert_eq!(Look::of(State::Working, "twins"), Look::Working, "a variant the state lacks falls back");
        assert_eq!(Look::of(State::Base, "gyro"), Look::Base);
        assert_eq!(State::from_id("waiting"), Some(State::Waiting));
        assert_eq!(State::ALL.iter().map(|s| s.variants().len()).sum::<usize>(), 15);
        assert!(State::ALL.iter().all(|s| s.variants()[0] == "default"));
    }

    #[test]
    fn clocks_are_shared_per_look_and_capped() {
        let a = tick(Look::Working, 1.0);
        let b = tick(Look::Working, 1.0);
        assert!(b >= a);
        assert!(tick(Look::Working, 1.0) - b < 100.0 + 1e-6, "one frame never advances more than 100 ms");
        assert!(tick(Look::Waiting, 2.0) >= 0.0);
    }
}
