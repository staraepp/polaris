use super::star::*;
use crate::{
    app::{App, Msg},
    theme::Tokens,
    uifont::text,
    view::{El, surface},
};
use iced::advanced::{
    Clipboard, Shell, Widget,
    image::{self, Handle},
    layout::{self, Layout},
    renderer,
    widget::{Tree, tree},
};
use iced::{
    Alignment, Color, Event, Length, Rectangle, Size, mouse,
    widget::{button, column, container, mouse_area, row, scrollable},
};
use polaris_core::provider::AgentEvent;
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
type Name = &'static str;
#[derive(Default)]
struct Turn {
    tools: Vec<(String, Name)>,
    base: Name,
    failure: Name,
    done: bool,
    shot: Option<(Name, Instant)>,
}
impl Turn {
    fn event(&mut self, e: &AgentEvent) {
        if self.done {
            return;
        }
        match e {
            AgentEvent::Text(_) => self.base = "Writing",
            AgentEvent::Thinking(_) => self.base = "Thinking",
            AgentEvent::ToolUse { id, name, .. } => {
                let n = name.to_lowercase();
                let mode = if ["read", "search", "grep", "list", "glob"]
                    .iter()
                    .any(|s| n.contains(s))
                {
                    "Reading"
                } else if ["write", "edit", "patch"].iter().any(|s| n.contains(s)) {
                    "Writing"
                } else {
                    "Tool"
                };
                self.tools.push((id.clone(), mode))
            }
            AgentEvent::ToolResult { id, is_error, .. } => {
                self.tools.retain(|(key, _)| key != id);
                if *is_error {
                    self.shot = Some(("Error", Instant::now()))
                }
            }
            AgentEvent::Error(s) => {
                let s = s.to_lowercase();
                self.failure = if ["429", "rate limit", "quota"].iter().any(|x| s.contains(x)) {
                    "Limited"
                } else if ["disconnected", "connection", "offline", "network"]
                    .iter()
                    .any(|x| s.contains(x))
                {
                    "Disconnected"
                } else {
                    "Error"
                };
                self.shot = Some(("Error", Instant::now()))
            }
            AgentEvent::Done => {
                self.done = true;
                if self.failure.is_empty() {
                    self.shot = Some(("Success", Instant::now()))
                }
            }
            _ => {}
        }
    }
    fn state(&self) -> Name {
        match self.failure {
            "Limited" | "Disconnected" => self.failure,
            _ if self.done => "Idle",
            _ => self.tools.last().map(|x| x.1).unwrap_or(self.base),
        }
    }
}
#[derive(Clone, Debug)]
pub enum Control {
    Choose(Name),
    Play(Name),
    Toggle(usize),
    Menu,
    Adjust(usize, f32),
    Activity,
}
pub struct Companion {
    turns: HashMap<String, Turn>,
    last: Instant,
    shot: Option<(Name, Instant)>,
    pub studio: bool,
    mode: Name,
    menu: bool,
    options: [usize; 6],
    params: [f32; 4],
    gallery: Vec<Handle>,
    metrics: std::cell::Cell<u128>,
}
fn path() -> std::path::PathBuf {
    polaris_core::store::home_dir().join("star.preferences")
}
impl Default for Companion {
    fn default() -> Self {
        let studio = std::env::var_os("POLARIS_STUDIO").is_some();
        let mut options = [1, 2, 1, 1, 2, 0];
        if let Ok(bytes) = std::fs::read(path()) {
            for (i, b) in bytes.into_iter().take(6).enumerate() {
                options[i] = b as usize % COUNTS[i]
            }
        }
        let mut gallery = vec![];
        if studio {
            let model = Model::new(47);
            for state in STATES {
                let p = Motion::default().step(state, "", 0., 0.7, 1., [0.; 2], 1., false);
                gallery.push(Handle::from_rgba(
                    96,
                    96,
                    model.render(96, p, 0.7, 0., 1., 1., state),
                ))
            }
        }
        Self {
            studio,
            options,
            turns: HashMap::new(),
            last: Instant::now(),
            shot: Some(("Startup", Instant::now())),
            mode: "Idle",
            menu: false,
            params: [0., 1., 1., 1.],
            gallery,
            metrics: Default::default(),
        }
    }
}
const COUNTS: [usize; 6] = [2, 3, 2, 2, 4, 2];
impl Companion {
    pub fn start(&mut self, id: &str) {
        self.turns.insert(
            id.into(),
            Turn {
                base: "Working",
                ..Default::default()
            },
        );
        self.last = Instant::now()
    }
    pub fn cancel(&mut self, id: &str) {
        self.turns.remove(id);
        self.last = Instant::now()
    }
    pub fn event(&mut self, id: &str, e: &AgentEvent) {
        if let Some(turn) = self.turns.get_mut(id) {
            turn.event(e);
            self.last = Instant::now()
        }
    }
    fn asleep(&self) -> bool {
        self.last.elapsed().as_secs() >= [u64::MAX, 60, 300, 1800][self.options[4]]
    }
    pub fn control(&mut self, c: Control) {
        match c {
            Control::Choose(m) => {
                self.mode = m;
                self.shot = None
            }
            Control::Play(s) => {
                self.shot = Some((s, Instant::now()));
                if self.studio {
                    match s {
                        "Doze" => self.mode = "Sleeping",
                        "Wake" => self.mode = "Idle",
                        _ => {}
                    }
                }
            }
            Control::Toggle(i) => {
                self.options[i] = (self.options[i] + 1) % COUNTS[i];
                let _ = std::fs::write(path(), self.options.map(|v| v as u8));
            }
            Control::Adjust(i, x) => self.params[i] = x,
            Control::Menu => self.menu = !self.menu,
            Control::Activity => {
                if self.asleep() && !self.studio {
                    self.shot = Some(("Wake", Instant::now()))
                }
            }
        }
        self.last = Instant::now()
    }
}
struct Star<'a> {
    size: f32,
    mode: Name,
    shot: Option<(Name, Instant)>,
    params: [f32; 4],
    power: f32,
    ambient: bool,
    particles: bool,
    metrics: &'a std::cell::Cell<u128>,
}
struct Frame {
    model: Model,
    motion: Motion,
    last: Instant,
    time: f32,
    handle: Option<Handle>,
    mode: Name,
    changed: Instant,
    ready: Instant,
}
impl Widget<Msg, iced::Theme, iced::Renderer> for Star<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RefCell<Frame>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(RefCell::new(Frame {
            model: Model::new(if self.size > 100. { 166 } else { 40 }),
            motion: Motion::seeded(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos(),
            ),
            last: Instant::now(),
            time: 0.,
            handle: None,
            mode: self.mode,
            changed: Instant::now(),
            ready: Instant::now(),
        }))
    }
    fn size(&self) -> Size<Length> {
        Size::new(self.size.into(), self.size.into())
    }
    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, l: &layout::Limits) -> layout::Node {
        layout::atomic(l, self.size, self.size)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if !matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) || !bounds.intersects(viewport)
        {
            return;
        }
        let mut f = tree.state.downcast_ref::<RefCell<Frame>>().borrow_mut();
        let [angle, zoom, speed, light] = self.params;
        let (mut shot, u) = self
            .shot
            .map(|(s, start)| (s, start.elapsed().as_secs_f32() * speed / 1.25))
            .unwrap_or(("", 2.));
        if u >= 1. || self.power == 0. {
            shot = ""
        }
        let hover = cursor.is_over(bounds);
        let ms = if self.power == 0. {
            500
        } else if self.size > 100. || !shot.is_empty() || hover {
            33
        } else {
            match self.mode {
                "Sleeping" => 200,
                "Focus" => 125,
                "Idle" => 66,
                _ => 42,
            }
        };
        let wait = Duration::from_millis(ms);
        let now = Instant::now();
        let dt = f.last.elapsed();
        if self.power == 0.
            && f.handle.is_some()
            && f.mode == self.mode
            && self.size < 100.
            && f.time == 0.
        {
            return;
        }
        if (dt >= wait && now >= f.ready) || f.handle.is_none() {
            if f.mode != self.mode
                && (f.changed.elapsed().as_millis() > 145
                    || matches!(self.mode, "Limited" | "Disconnected" | "Approval"))
            {
                f.mode = self.mode;
                f.changed = now
            }
            let mode = f.mode;
            let dt = dt.as_secs_f32().min(0.25) * speed;
            if self.power > 0. {
                f.time += dt
            } else {
                f.time = 0.
            }
            let t = f.time;
            let gaze = cursor
                .position()
                .map(|pt| {
                    [
                        ((pt.x - bounds.center_x()) / 180.).clamp(-1., 1.),
                        ((bounds.center_y() - pt.y) / 180.).clamp(-1., 1.),
                    ]
                })
                .unwrap_or_default();
            let mut pose = f.motion.step(
                mode,
                shot,
                u,
                t,
                if self.power == 0. { 1. } else { dt },
                if self.power > 0. { gaze } else { [0.; 2] },
                self.power,
                self.ambient,
            );
            if hover && self.power > 0. && mode == "Idle" {
                pose.smile += 0.35
            }
            // As many pixels as it covers on screen: a smaller frame stretched to fit looks soft.
            let n = ((self.size * crate::bot::scale()).round() as usize).clamp(24, 360);
            let effect = if !self.particles || self.power == 0. {
                ""
            } else if matches!(shot, "Success" | "Sparkle") {
                shot
            } else {
                mode
            };
            let data = f.model.render(n, pose, t, angle, zoom, light, effect);
            f.handle = Some(Handle::from_rgba(n as u32, n as u32, data));
            f.last = now;
            // Always leave time for input, even when a debug build misses its frame budget.
            let cost = now.elapsed();
            f.ready = Instant::now() + cost / 2;
            self.metrics.set(cost.as_micros())
        }
        shell.request_redraw_at((f.last + wait).max(f.ready))
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _: &iced::Theme,
        _: &renderer::Style,
        l: Layout<'_>,
        _: mouse::Cursor,
        v: &Rectangle,
    ) {
        if let Some(h) = &tree.state.downcast_ref::<RefCell<Frame>>().borrow().handle {
            let b = l.bounds();
            let k = crate::bot::scale();
            let side = (b.width * k).round() / k;
            let target = Rectangle { x: (b.x * k).round() / k, y: (b.y * k).round() / k, width: side, height: side };
            let mut img = image::Image::new(h.clone());
            img.filter_method = image::FilterMethod::Nearest;
            img.snap = true;
            image::Renderer::draw_image(renderer, img, target, *v)
        }
    }
}
fn chip<'a>(t: Tokens, label: impl Into<String>, action: Control, active: bool) -> El<'a> {
    button(
        text(label.into())
            .size(13)
            .color(if active { t.background } else { t.foreground }),
    )
    .padding([7, 11])
    .on_press(Msg::Star(action))
    .style(move |_, status| iced::widget::button::Style {
        background: Some(
            if active {
                t.foreground
            } else if status == iced::widget::button::Status::Hovered {
                t.accent
            } else {
                t.input
            }
            .into(),
        ),
        border: iced::Border {
            radius: 9.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}
impl App {
    pub fn star_view(&self, t: Tokens) -> El<'_> {
        let a = &self.companion;
        let [visible, power, particles, ambient, _sleep, focus] = a.options;
        let turn = self.active_thread.as_ref().and_then(|id| a.turns.get(id));
        let mut mode = turn.map(Turn::state).unwrap_or("Idle");
        if mode == "Idle" && a.asleep() {
            mode = "Sleeping"
        } else if focus == 1 && !matches!(mode, "Limited" | "Disconnected" | "Approval") {
            mode = "Focus"
        }
        if a.studio {
            mode = a.mode
        }
        let shot = if a.studio {
            a.shot
        } else {
            a.shot
                .into_iter()
                .chain(turn.and_then(|v| v.shot))
                .max_by_key(|x| x.1)
        };
        if visible == 0 && !a.studio {
            return chip(t, "✦", Control::Menu, false);
        }
        let widget: El = iced::Element::new(Star {
            size: if a.studio { 320. } else { 44. },
            mode,
            shot,
            params: a.params,
            power: if self.settings().calm {
                0.
            } else {
                power as f32 * 0.5
            },
            ambient: ambient == 1,
            particles: particles == 1,
            metrics: &a.metrics,
        });
        let hero = mouse_area(widget)
            .on_press(Msg::Star(Control::Play("Pet")))
            .on_right_press(Msg::Star(Control::Menu));
        if !a.studio {
            return hero.into();
        }
        let mut states = row![].spacing(5);
        let mut shots = row![].spacing(5);
        let mut gallery = row![].spacing(4);
        for (i, s) in STATES.into_iter().enumerate() {
            states = states.push(chip(t, s, Control::Choose(s), s == mode));
            gallery = gallery.push(
                column![
                    iced::widget::image(a.gallery[i].clone()).width(83),
                    text(s).size(12).color(t.muted_foreground)
                ]
                .align_x(Alignment::Center),
            )
        }
        for s in ACTIONS {
            shots = shots.push(chip(t, s, Control::Play(s), false))
        }
        let mut controls = row![].spacing(18);
        for (i, label) in ["Orbit", "Zoom", "Speed", "Light"].iter().enumerate() {
            controls = controls.push(
                column![
                    text(format!("{}   {:.2}", label, a.params[i])).size(13),
                    iced::widget::slider(
                        [-std::f32::consts::PI, 0.5, 0.2, 0.5][i]..=[std::f32::consts::PI, 1.4, 2., 1.5][i],
                        a.params[i],
                        move |v| Msg::Star(Control::Adjust(i, v))
                    )
                    .step(0.01_f32)
                    .width(145)
                ]
                .spacing(6),
            )
        }
        let bg = if a.menu {
            Color::from_rgb8(203, 220, 211)
        } else {
            Color::from_rgb8(12, 14, 17)
        };
        let stage = container(hero)
            .width(Length::Fill)
            .center_x(Length::Fill)
            .style(move |_| surface(bg, Color::TRANSPARENT, 18.));
        let board = column![
            row![
                text("Polaris   /   Motion studio")
                    .size(22)
                    .color(t.foreground),
                text(format!(
                    "320 x 320    /    {:.2} ms per frame",
                    a.metrics.get() as f32 / 1000.
                ))
                .size(14)
                .color(t.foreground),
                chip(t, "Background", Control::Menu, false)
            ]
            .align_y(Alignment::Center)
            .spacing(15),
            stage,
            states.wrap(),
            shots.wrap(),
            controls,
            gallery.wrap()
        ]
        .spacing(18)
        .align_x(Alignment::Center)
        .max_width(1090)
        .padding(24);
        scrollable(container(board).center_x(Length::Fill)).into()
    }
    /// The star as a pet: in the state of `thread`'s running turn (or `mode` when given), awake or
    /// asleep, petted by a click, with its menu on a right click.
    pub fn star_pet(&self, thread: Option<&str>, size: f32, mode: Option<Name>) -> El<'_> {
        let a = &self.companion;
        let [_, power, particles, ambient, _sleep, focus] = a.options;
        let turn = thread.and_then(|id| a.turns.get(id));
        let mode = mode.unwrap_or_else(|| {
            let m = turn.map(Turn::state).unwrap_or("Idle");
            if m == "Idle" && a.asleep() {
                "Sleeping"
            } else if focus == 1 && !matches!(m, "Limited" | "Disconnected" | "Approval") {
                "Focus"
            } else {
                m
            }
        });
        let shot = a.shot.into_iter().chain(turn.and_then(|v| v.shot)).max_by_key(|x| x.1);
        let widget: El = iced::Element::new(Star {
            size,
            mode,
            shot,
            params: a.params,
            power: if self.settings().calm { 0. } else { power as f32 * 0.5 },
            ambient: ambient == 1,
            particles: particles == 1,
            metrics: &a.metrics,
        });
        mouse_area(widget).on_press(Msg::Star(Control::Play("Pet"))).on_right_press(Msg::Star(Control::Menu)).interaction(mouse::Interaction::Pointer).into()
    }

    /// Whether the pet is shown at all (its menu's Visible switch).
    pub fn star_visible(&self) -> bool {
        self.companion.options[0] == 1
    }

    /// The state the Settings preview shows.
    pub fn star_preview_mode(&self) -> Name {
        self.companion.mode
    }

    pub fn star_menu(&self, t: Tokens) -> El<'_> {
        let a = &self.companion;
        if !a.menu {
            return iced::widget::space().height(0).into();
        }
        let mut items = column![].spacing(4);
        for (i, label) in [
            "Visible",
            "Motion",
            "Particles",
            "Idle gestures",
            "Sleep",
            "Focus",
        ]
        .iter()
        .enumerate()
        {
            let value = match i {
                1 => ["Reduced", "Soft", "Full"][a.options[i]],
                4 => ["Never", "1 min", "5 min", "30 min"][a.options[i]],
                _ => ["Off", "On"][a.options[i]],
            };
            items = items.push(chip(
                t,
                format!("{label}   ·   {value}"),
                Control::Toggle(i),
                false,
            ))
        }
        container(items.push(chip(t, "Done", Control::Menu, true)))
            .padding(10)
            .into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_calls_and_completion() {
        let mut a = Companion::default();
        a.start("a");
        a.start("b");
        a.event("a", &AgentEvent::Thinking("x".into()));
        assert_eq!(a.turns["a"].state(), "Thinking");
        for (id, name, mode) in [
            ("1", "Read", "Reading"),
            ("2", "shell", "Tool"),
            ("3", "Edit", "Writing"),
        ] {
            a.event(
                "a",
                &AgentEvent::ToolUse {
                    id: id.into(),
                    name: name.into(),
                    summary: String::new(),
                },
            );
            assert_eq!(a.turns["a"].state(), mode)
        }
        a.event("a", &AgentEvent::Text("x".into()));
        for (id, mode) in [("3", "Tool"), ("2", "Reading"), ("1", "Writing")] {
            a.event(
                "a",
                &AgentEvent::ToolResult {
                    id: id.into(),
                    output: String::new(),
                    is_error: false,
                },
            );
            assert_eq!(a.turns["a"].state(), mode)
        }
        a.event("a", &AgentEvent::Done);
        let shot = a.turns["a"].shot.unwrap();
        assert_eq!(shot.0, "Success");
        a.event("a", &AgentEvent::Done);
        assert_eq!(a.turns["a"].shot, Some(shot));
        assert_eq!(a.turns["b"].state(), "Working");
        a.cancel("b");
        a.event("b", &AgentEvent::Done);
        assert!(!a.turns.contains_key("b"))
    }
    #[test]
    fn failures_survive_done() {
        for (error, state) in [
            ("429 quota", "Limited"),
            ("connection lost", "Disconnected"),
            ("bad request", "Idle"),
        ] {
            let mut turn = Turn::default();
            turn.event(&AgentEvent::Error(error.into()));
            turn.event(&AgentEvent::Done);
            assert_eq!(turn.shot.unwrap().0, "Error");
            assert_eq!(turn.state(), state)
        }
    }
}
