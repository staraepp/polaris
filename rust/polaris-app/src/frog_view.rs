//! Frogurt in the app: the 3D frog widget, his name pill, the picture he falls back to without a GPU,
//! and Settings → Appearance → Mascot.
//!
//! The drawing is `polaris-frog` (a wgpu renderer); this file only hosts it: an iced `shader`
//! widget that steps his animation on every redraw, feeds him the pointer and hands the renderer a
//! list of things to draw. Where iced runs on its software renderer there is no GPU to draw on, so
//! the widget never prepares and the pictures in `assets/frog` stand in for him.

use crate::app::*;
use crate::settings_view::{card, setting_row, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::wgpu;
use iced::widget::shader::{self, Pipeline, Primitive, Viewport};
use iced::widget::{column, container, image, row, space, stack};
use iced::{Alignment, Background, Border, Color, Gradient, Length, Padding, Rectangle, Shadow, Vector, gradient, mouse};
use polaris_frog::pose::Draw;
use polaris_frog::{Animator, Frame, Renderer, State};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Set the first time a frog is prepared: proof the GPU path works here.
static DRAWN: AtomicBool = AtomicBool::new(false);

pub fn drawn() -> bool {
    DRAWN.load(Ordering::Relaxed)
}

struct Pipe(Renderer);

impl Pipeline for Pipe {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Pipe(Renderer::new(device, queue, format))
    }
}

#[derive(Debug)]
struct Prim {
    key: u64,
    draws: Vec<Draw>,
}

impl Primitive for Prim {
    type Pipeline = Pipe;

    fn prepare(&self, pipe: &mut Pipe, device: &wgpu::Device, queue: &wgpu::Queue, bounds: &Rectangle, viewport: &Viewport) {
        let scale = viewport.scale_factor();
        let side = |v: f32| ((v * scale).round() as u32).clamp(16, 1024);
        pipe.0.render(device, queue, self.key, Frame { size: (side(bounds.width), side(bounds.height)), draws: &self.draws });
        DRAWN.store(true, Ordering::Relaxed);
    }

    fn draw(&self, pipe: &Pipe, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pipe.0.blit(pass, self.key)
    }
}

/// One frog: which state he is in, and under what key his picture is kept (one per frog on screen).
struct Frog {
    state: State,
    key: u64,
    /// Off: he stands still (Calm mode).
    animate: bool,
}

/// How long he keeps thinking or working before he switches to the other. An agent goes back and
/// forth between the two many times a minute, often for a fraction of a second, and each switch
/// swaps his glasses, fly and bubbles: followed to the letter, he flickers.
const HOLD: Duration = Duration::from_millis(1500);
/// The most often he is redrawn for his own sake, whatever the screen's refresh rate.
const FRAME: Duration = Duration::from_millis(16);

/// The state to show when the thread is in `wanted` and he has shown `shown` for `held`.
fn settle(shown: State, wanted: State, held: Duration) -> State {
    let busy = |s| matches!(s, State::Thinking | State::Working);
    if busy(shown) && busy(wanted) && held < HOLD { shown } else { wanted }
}

struct Live {
    /// Made on the first redraw, in the state he is in, so he does not start out as another one.
    started: bool,
    state_at: Instant,
    animator: Animator,
    start: Instant,
    last: Instant,
    pointer_at: Instant,
    pointer: Option<(f32, f32)>,
    draws: Vec<Draw>,
}

impl Default for Live {
    fn default() -> Self {
        let now = Instant::now();
        Live { started: false, state_at: now, animator: Animator::new(State::Idle), start: now, last: now, pointer_at: now, pointer: None, draws: vec![] }
    }
}

impl shader::Program<Msg> for Frog {
    type State = Live;
    type Primitive = Prim;

    fn update(&self, live: &mut Live, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<shader::Action<Msg>> {
        let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event else { return None };
        let t = now.saturating_duration_since(live.start).as_secs_f32();
        let dt = now.saturating_duration_since(live.last).as_secs_f32().min(0.1);
        live.last = *now;
        if !live.started {
            live.started = true;
            live.animator = Animator::new(self.state);
        }
        let state = settle(live.animator.state, self.state, now.saturating_duration_since(live.state_at));
        if state != live.animator.state {
            live.animator.state = state;
            live.state_at = *now;
        }
        if !self.animate {
            live.animator.state = self.state;
            live.animator.hold();
            live.draws = live.animator.draws(t, polaris_frog::shapes(), true);
            return None;
        }
        // The pointer in his box, up and right positive, as the web component measures it.
        let pointer = cursor.position().map(|p| (((p.x - (bounds.x + bounds.width / 2.0)) / bounds.width) * 1.6, (((bounds.y + bounds.height / 2.0) - p.y) / bounds.height) * 1.6));
        if pointer != live.pointer {
            live.pointer = pointer;
            live.pointer_at = *now;
        }
        live.animator.set_pointer(pointer);
        live.animator.step(t, dt);
        live.draws = live.animator.draws(t, polaris_frog::shapes(), false);
        // At rest 30 frames a second read the same as 60 and cost half.
        let calm = live.animator.calm(t) && now.saturating_duration_since(live.pointer_at) > Duration::from_secs(1);
        Some(shader::Action::request_redraw_at(*now + if calm { FRAME * 2 } else { FRAME }))
    }

    fn draw(&self, live: &Live, _: mouse::Cursor, _: Rectangle) -> Prim {
        let draws = if live.draws.is_empty() {
            // Before the first redraw: the state's face and props, standing still.
            let mut still = Animator::new(self.state);
            still.hold();
            still.draws(1.1, polaris_frog::shapes(), true)
        } else {
            live.draws.clone()
        };
        Prim { key: self.key, draws }
    }
}

fn sprite(state: State) -> image::Handle {
    static SPRITES: [&[u8]; 5] = [
        include_bytes!("../assets/frog/idle.png"),
        include_bytes!("../assets/frog/thinking.png"),
        include_bytes!("../assets/frog/working.png"),
        include_bytes!("../assets/frog/done.png"),
        include_bytes!("../assets/frog/limit.png"),
    ];
    let i = State::ALL.iter().position(|s| *s == state).unwrap_or(0);
    image::Handle::from_bytes(SPRITES[i])
}

/// The frog, `size` logical pixels square. `key` must differ between frogs shown together. With
/// `gpu` false (no GPU worked when the app looked) he is his picture instead.
pub fn frog<'a>(state: State, size: f32, key: u64, animate: bool, gpu: bool) -> El<'a> {
    if !gpu {
        return image(sprite(state)).width(size).height(size).into();
    }
    iced::widget::shader(Frog { state, key, animate }).width(size).height(size).into()
}

/// The status line's size in the pill, against the name's.
const STATUS: f32 = 0.84;
/// The pill's padding above and below, against its font size.
const PILL_PAD: f32 = 0.42;
/// How far down the frog's box his pill starts.
const PILL_TOP: f32 = 0.84;

fn pill_font(size: f32) -> f32 {
    (size * 0.11).clamp(12.0, 36.0)
}

/// How tall a frog of `size` with his pill is: the pill hangs out under his box.
fn framed_height(size: f32, status: bool) -> f32 {
    // iced's lines are 1.3 times the font size.
    let font = pill_font(size);
    let lines = if status { 1.0 + STATUS } else { 1.0 };
    size.max(size * PILL_TOP + font * (1.3 * lines + 2.0 * PILL_PAD)).ceil()
}

/// His pill: his name and, while he works, what he is doing. Clear glass: a lit rim, a sheen across
/// the top and a soft shadow (the web version blurs what is behind it; iced cannot).
pub fn pill<'a>(t: Tokens, name: &str, status: Option<&str>, size: f32) -> El<'a> {
    let font = pill_font(size);
    let dark = t.dark;
    let (top, bottom, rim, ink) = if dark {
        (Color::from_rgba8(48, 48, 54, 0.78), Color::from_rgba8(28, 28, 32, 0.7), Color::from_rgba(1.0, 1.0, 1.0, 0.2), Color::from_rgb8(0xfa, 0xfa, 0xfa))
    } else {
        (Color::from_rgba(1.0, 1.0, 1.0, 0.72), Color::from_rgba(1.0, 1.0, 1.0, 0.42), Color::from_rgba(1.0, 1.0, 1.0, 0.95), Color::from_rgb8(0x18, 0x18, 0x1b))
    };
    let mut body = column![text(name.to_owned()).size(font).color(ink)].align_x(Alignment::Center);
    if let Some(status) = status {
        body = body.push(crate::anim::shimmer(text(status.to_owned()).size(font * STATUS), if dark { Color::from_rgb8(0xa1, 0xa1, 0xaa) } else { Color::from_rgb8(0x6b, 0x6b, 0x74) }));
    }
    container(body)
        .padding([font * PILL_PAD, font * 0.85])
        .style(move |_| container::Style {
            background: Some(Background::Gradient(Gradient::Linear(gradient::Linear::new(std::f32::consts::PI).add_stop(0.0, top).add_stop(1.0, bottom)))),
            border: Border { color: rim, width: 1.5, radius: (font * 0.62).into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, if dark { 0.5 } else { 0.12 }), offset: Vector::new(0.0, 10.0), blur_radius: 28.0 },
            ..Default::default()
        })
        .into()
}

/// A frog with his pill tucked under him, as the component lays them out.
pub fn framed<'a>(t: Tokens, state: State, size: f32, key: u64, animate: bool, gpu: bool, name: Option<&str>) -> El<'a> {
    let Some(name) = name else { return frog(state, size, key, animate, gpu) };
    let tag = container(pill(t, name, state.status(), size)).width(Length::Fill).center_x(Length::Fill).padding(Padding { top: size * PILL_TOP, ..Padding::ZERO });
    // A stack is as large as its first layer, which must hold the whole pill, not just the frog.
    stack![space().width(size).height(framed_height(size, state.status().is_some())), frog(state, size, key, animate, gpu), tag].into()
}

impl App {
    /// Which state the frog is in for a thread: thinking or working while a turn runs, done once it
    /// has finished, and startled when the last thing it hit was a usage limit.
    pub fn frog_state(&self, thread: &polaris_core::model::Thread, running: bool) -> State {
        state_of(thread.messages.last(), running, self.out_of_usage())
    }

    /// Whether the GPU path has been seen working. Before the first look, trust it.
    pub fn frog_gpu(&self) -> bool {
        !self.frog_probed || drawn()
    }

    /// Settings → Appearance → Mascot: which one, and a live preview with a button for each state.
    pub fn s_mascot(&self, t: Tokens) -> El<'_> {
        use polaris_core::model::Mascot;
        let st = self.settings();
        let chosen = st.mascot;
        let mut pick = row![].spacing(8).align_y(Alignment::Center);
        for m in Mascot::ALL {
            let b = small_button(t, m.label(), Msg::SetMascot(m), false);
            pick = pick.push(if m == chosen { container(b).style(move |_| surface(Color::TRANSPARENT, t.primary, 8.0)).into() } else { b });
        }
        let chip = |label: &'static str, msg: Msg, on: bool| -> El<'_> {
            let b = small_button(t, label, msg, false);
            if on { container(b).style(move |_| surface(Color::TRANSPARENT, t.primary, 8.0)).into() } else { b }
        };
        let (stage, states): (El<'_>, El<'_>) = match chosen {
            Mascot::Star => {
                let mode = self.star_preview_mode();
                let mut r = row![].spacing(6).align_y(Alignment::Center);
                for s in ["Idle", "Thinking", "Working", "Reading", "Writing", "Limited", "Sleeping"] {
                    r = r.push(chip(s, Msg::Star(crate::companion::Control::Choose(s)), s == mode));
                }
                (self.star_pet(None, 180.0, Some(mode)), r.wrap().into())
            }
            Mascot::Frog => {
                let mut r = row![].spacing(6).align_y(Alignment::Center);
                for s in State::ALL {
                    r = r.push(chip(s.label(), Msg::FrogPreview(s), self.frog_preview == s));
                }
                (framed(t, self.frog_preview, 200.0, 1, !st.calm, self.frog_gpu(), Some("Frogurt")), r.into())
            }
            Mascot::Orbie => (
                row![
                    crate::bot::Bot { shape: crate::bot::ORBIE_SHAPE, mood: crate::bot::Mood::Idle, tone: crate::bot::Tone::orbie(t.dark), live: !st.calm, seed: 1, size: 110.0 },
                    crate::bot::Bot { shape: crate::bot::ORBIE_SHAPE, mood: crate::bot::Mood::Working, tone: crate::bot::Tone::orbie(t.dark), live: !st.calm, seed: 2, size: 110.0 },
                ]
                .spacing(30)
                .into(),
                text("Idle and working. While a turn runs, the activity orb shows beside the step too.").size(t.s(12.0)).color(t.muted_foreground).into(),
            ),
        };
        let about = match chosen {
            Mascot::Star => "The Polaris star sits on the composer and shows what the agent is doing. It dozes when nothing happens and wakes when you type. Click it to pet it; right-click for motion, particles and sleep.",
            Mascot::Orbie => "The Electron app's bots: project avatars, a bot on the composer, and the activity orb while a turn runs.",
            Mascot::Frog => "Frogurt sits on the composer: he thinks, puts his glasses on to work, hops when a turn is done and sweats at a usage limit. His eyes follow your pointer.",
        };
        let preview = container(column![stage, states].spacing(14).align_x(Alignment::Center)).width(Length::Fill).center_x(Length::Fill).padding([18, 16]);
        card(
            t,
            Some("Mascot"),
            vec![setting_row(t, "Mascot", about, pick.into()), preview.into()],
        )
    }
}

/// The frog's state from a thread's last message.
fn state_of(last: Option<&polaris_core::model::Message>, running: bool, limit: bool) -> State {
    use polaris_core::model::Message;
    match last {
        Some(Message::Thinking { .. }) if running => State::Thinking,
        _ if running => State::Working,
        _ if limit => State::Limit,
        Some(Message::Worked { .. }) => State::Done,
        _ => State::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polaris_core::model::Message;

    #[test]
    fn there_is_a_picture_for_every_state() {
        for s in State::ALL {
            let _ = sprite(s);
        }
    }

    #[test]
    fn quick_switches_between_thinking_and_working_wait() {
        let soon = Duration::from_millis(200);
        assert_eq!(settle(State::Thinking, State::Working, soon), State::Thinking);
        assert_eq!(settle(State::Working, State::Thinking, soon), State::Working);
        assert_eq!(settle(State::Thinking, State::Working, HOLD), State::Working);
        // Starting, finishing and running out show at once.
        for (from, to) in [(State::Idle, State::Thinking), (State::Working, State::Done), (State::Thinking, State::Limit), (State::Working, State::Idle)] {
            assert_eq!(settle(from, to, soon), to);
        }
    }

    #[test]
    fn the_pill_fits_under_him() {
        for size in [90.0, 150.0, 200.0, 400.0] {
            let line = pill_font(size) * 1.3;
            let room = framed_height(size, false) - size * PILL_TOP;
            assert!(room >= line + 2.0 * PILL_PAD * pill_font(size), "{size}: {room}");
            assert!(framed_height(size, true) - framed_height(size, false) >= line * STATUS - 1.0, "room for the status line too");
        }
    }

    #[test]
    fn the_frog_follows_what_the_thread_is_doing() {
        assert_eq!(state_of(None, false, false), State::Idle);
        assert_eq!(state_of(Some(&Message::Thinking { text: "hm".into() }), true, false), State::Thinking);
        assert_eq!(state_of(Some(&Message::Assistant { text: "ok".into() }), true, false), State::Working);
        assert_eq!(state_of(Some(&Message::Worked { secs: 3 }), false, false), State::Done);
        assert_eq!(state_of(Some(&Message::Worked { secs: 3 }), false, true), State::Limit, "a limit beats done");
        assert_eq!(state_of(Some(&Message::Assistant { text: "ok".into() }), true, true), State::Working, "still running: not startled yet");
    }
}
