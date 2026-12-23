//! Small custom widgets that make the UI move without rebuilding it every
//! frame. Each one keeps its own clock in the widget tree and asks for redraws
//! only while it is animating:
//!
//! - `SmoothScroll`: wheel scrolling that glides like Chromium's (a short,
//!   fixed-length ease per notch, so it never lags behind), touchpads 1:1, a
//!   draggable fading scrollbar, and stick-to-bottom for the chat.
//! - `Hover`: hover and "selected" backgrounds that fade in and out.
//! - `Reveal`: menus, dialogs, pages and new messages rise and fade in.
//! - `Grow`: a section that unfolds to its height (the "Worked for" groups).
//! - `Switch`: a toggle whose knob slides.
//! - `Shimmer`: the sweep over "Working" / "Thinking".

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector, mouse};
use std::time::{Duration, Instant};

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// Ends a touch past 1 and settles back: a soft "pop".
fn ease_out_back(t: f32) -> f32 {
    let (c1, t) = (1.3f32, t.clamp(0.0, 1.0) - 1.0);
    1.0 + (c1 + 1.0) * t * t * t + c1 * t * t
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

fn is_redraw(event: &Event) -> bool {
    matches!(event, Event::Window(iced::window::Event::RedrawRequested(_)))
}

/// A value easing towards a target over a fixed time.
#[derive(Clone, Copy, Debug)]
struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    dur: f32,
}

impl Tween {
    fn at_rest(v: f32) -> Self {
        Self { from: v, to: v, start: Instant::now() - Duration::from_secs(5), dur: 0.15 }
    }
    fn value(&self) -> f32 {
        let p = self.start.elapsed().as_secs_f32() / self.dur;
        self.from + (self.to - self.from) * ease_out(p)
    }
    fn running(&self) -> bool {
        self.start.elapsed().as_secs_f32() < self.dur
    }
    fn set(&mut self, to: f32, dur: f32) {
        if (to - self.to).abs() < f32::EPSILON {
            return;
        }
        *self = Self { from: self.value(), to, start: Instant::now(), dur };
    }
}

// ------------------------------------------------------------------ SmoothScroll

/// Pixels per wheel notch, about what Chromium scrolls on Linux.
const WHEEL_STEP: f32 = 110.0;
/// How long one notch glides.
const WHEEL_GLIDE: f32 = 0.2;
const BAR_W: f32 = 6.0;

pub struct SmoothScroll<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    /// A new key (another thread, another page) resets the scroll position.
    key: u64,
    /// Start at the bottom and follow new content while already there.
    bottom: bool,
    bar: Color,
}

struct ScrollState {
    key: u64,
    init: bool,
    /// Where the glide is heading; `glide` eases from the old offset to it.
    target: f32,
    glide: Tween,
    content_h: f32,
    view_h: f32,
    last_scroll: Option<Instant>,
    /// Dragging the scrollbar thumb: cursor y and offset when grabbed.
    drag: Option<(f32, f32)>,
    bar_hover: bool,
}

impl Default for ScrollState {
    fn default() -> Self {
        Self {
            key: 0,
            init: false,
            target: 0.0,
            glide: Tween::at_rest(0.0),
            content_h: 0.0,
            view_h: 0.0,
            last_scroll: None,
            drag: None,
            bar_hover: false,
        }
    }
}

impl ScrollState {
    fn max(&self) -> f32 {
        (self.content_h - self.view_h).max(0.0)
    }
    fn offset(&self) -> f32 {
        self.glide.value().clamp(0.0, self.max())
    }
    fn jump(&mut self, to: f32) {
        let to = to.clamp(0.0, self.max());
        self.target = to;
        self.glide = Tween::at_rest(to);
    }
    fn glide_to(&mut self, to: f32, dur: f32) {
        let to = to.clamp(0.0, self.max());
        self.target = to;
        let from = self.offset();
        self.glide = Tween { from, to, start: Instant::now(), dur };
    }
    fn thumb(&self, bounds: Rectangle) -> Option<Rectangle> {
        let max = self.max();
        if max <= 1.0 {
            return None;
        }
        let h = (self.view_h * self.view_h / self.content_h).max(32.0).min(self.view_h);
        let y = bounds.y + self.offset() / max * (self.view_h - h);
        Some(Rectangle { x: bounds.x + bounds.width - BAR_W - 3.0, y, width: BAR_W, height: h })
    }
}

pub fn smooth_scroll<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(
    content: impl Into<Element<'a, M, T, R>>,
    key: u64,
    bottom: bool,
    bar: Color,
) -> Element<'a, M, T, R> {
    Element::new(SmoothScroll { content: content.into(), key, bottom, bar })
}

fn shift(cursor: mouse::Cursor, bounds: Rectangle, offset: f32) -> mouse::Cursor {
    match cursor {
        mouse::Cursor::Available(p) if bounds.contains(p) => mouse::Cursor::Available(Point::new(p.x, p.y + offset)),
        _ => mouse::Cursor::Unavailable,
    }
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for SmoothScroll<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ScrollState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(ScrollState::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let max = limits.max();
        let child_limits = layout::Limits::new(Size::ZERO, Size::new(max.width, f32::INFINITY));
        let child = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &child_limits);
        let size = limits.resolve(Length::Fill, Length::Fill, child.size());
        let st = tree.state.downcast_mut::<ScrollState>();
        let old_max = st.max();
        let was_at_bottom = st.target >= old_max - 8.0;
        st.content_h = child.size().height;
        st.view_h = size.height;
        let new_max = st.max();
        if !st.init || st.key != self.key {
            st.init = true;
            st.key = self.key;
            st.drag = None;
            st.jump(if self.bottom { new_max } else { 0.0 });
        } else if self.bottom && was_at_bottom && new_max > old_max + 0.5 {
            // Follow growing content (streamed text) with a short glide.
            if st.glide.running() || new_max - old_max > 4.0 {
                st.glide_to(new_max, 0.16);
            } else {
                st.jump(new_max);
            }
        } else if st.target > new_max {
            st.jump(new_max);
        }
        layout::Node::with_children(size, vec![child])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, op: &mut dyn Operation) {
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().operate(&mut tree.children[0], child, renderer, op);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        {
            // The scrollbar comes first: grabbing it must not click what is under it.
            let st = tree.state.downcast_mut::<ScrollState>();
            let thumb = st.thumb(bounds);
            let grab_zone = thumb.map(|t| Rectangle { x: t.x - 6.0, width: t.width + 9.0, y: bounds.y, height: bounds.height });
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    if let (Some(p), Some(zone), Some(th)) = (cursor.position(), grab_zone, thumb) {
                        if zone.contains(p) {
                            if !th.contains(p) {
                                // Click on the track: jump there, then drag from the thumb's middle.
                                let max = st.max();
                                let frac = ((p.y - bounds.y - th.height / 2.0) / (st.view_h - th.height)).clamp(0.0, 1.0);
                                st.glide_to(frac * max, 0.18);
                            }
                            st.drag = Some((p.y, st.target));
                            st.last_scroll = Some(Instant::now());
                            shell.capture_event();
                            shell.request_redraw();
                            return;
                        }
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if st.drag.is_some() => {
                    st.drag = None;
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    if let (Some((y0, off0)), Some(th)) = (st.drag, thumb) {
                        let travel = (st.view_h - th.height).max(1.0);
                        st.jump(off0 + (position.y - y0) / travel * st.max());
                        st.last_scroll = Some(Instant::now());
                        shell.request_redraw();
                        shell.capture_event();
                        return;
                    }
                    let over = grab_zone.is_some_and(|z| z.contains(*position));
                    if over != st.bar_hover {
                        st.bar_hover = over;
                        if over {
                            st.last_scroll = Some(Instant::now());
                        }
                        shell.request_redraw();
                    }
                }
                _ => {}
            }
        }

        let offset = tree.state.downcast_ref::<ScrollState>().offset();
        let child_viewport = Rectangle { y: bounds.y + offset, ..bounds };
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
                shift(cursor, bounds, offset),
                renderer,
                clipboard,
                shell,
                &child_viewport,
            );
        }
        let st = tree.state.downcast_mut::<ScrollState>();
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) && !shell.is_event_captured() => {
                if st.max() <= 0.0 {
                    return;
                }
                match delta {
                    // A wheel notch glides; quick notches chain into one smooth move.
                    mouse::ScrollDelta::Lines { y, .. } => {
                        let to = st.target - y * WHEEL_STEP;
                        st.glide_to(to, WHEEL_GLIDE);
                    }
                    // Touchpads already send smooth deltas: follow the fingers 1:1.
                    mouse::ScrollDelta::Pixels { y, .. } => {
                        let to = st.target - y;
                        st.jump(to);
                    }
                }
                st.last_scroll = Some(Instant::now());
                shell.capture_event();
                shell.request_redraw();
            }
            e if is_redraw(e) => {
                if st.glide.running() {
                    shell.request_redraw();
                } else if st.last_scroll.is_some_and(|s| s.elapsed() < Duration::from_millis(1500)) || st.drag.is_some() {
                    // The scrollbar fades out; a slower redraw is enough for that.
                    shell.request_redraw_at(Instant::now() + Duration::from_millis(32));
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        let bounds = layout.bounds();
        let st = tree.state.downcast_ref::<ScrollState>();
        if st.drag.is_some() || st.bar_hover {
            return mouse::Interaction::Idle;
        }
        match layout.children().next() {
            Some(child) => self.content.as_widget().mouse_interaction(&tree.children[0], child, shift(cursor, bounds, st.offset()), viewport, renderer),
            None => mouse::Interaction::None,
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, T, R>> {
        let offset = tree.state.downcast_ref::<ScrollState>().offset();
        let bounds = layout.bounds();
        let child = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
            renderer,
            &bounds.intersection(viewport).unwrap_or(*viewport),
            translation - Vector::new(0.0, offset),
        )
    }

    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle) {
        let bounds = layout.bounds();
        let st = tree.state.downcast_ref::<ScrollState>();
        let Some(child) = layout.children().next() else { return };
        let offset = st.offset();
        let child_viewport = Rectangle { y: bounds.y + offset, ..bounds };
        renderer.with_layer(bounds, |renderer| {
            renderer.with_translation(Vector::new(0.0, -offset), |renderer| {
                self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, shift(cursor, bounds, offset), &child_viewport);
            });
        });
        if let Some(th) = st.thumb(bounds) {
            let since = st.last_scroll.map(|s| s.elapsed().as_secs_f32()).unwrap_or(9.0);
            let held = st.drag.is_some() || st.bar_hover;
            let alpha = if held { 1.0 } else if since < 0.9 { 1.0 } else { (1.0 - (since - 0.9) / 0.5).clamp(0.0, 1.0) };
            if alpha > 0.0 {
                renderer.with_layer(bounds, |renderer| {
                    renderer.fill_quad(
                        Quad { bounds: th, border: Border { radius: (BAR_W / 2.0).into(), ..Default::default() }, snap: false, ..Default::default() },
                        Color { a: self.bar.a * alpha * if held { 1.4 } else { 1.0 }, ..self.bar },
                    );
                });
            }
        }
    }
}

// ------------------------------------------------------------------------ Hover

/// Draws a fading background behind its content: `hover` while the cursor is
/// over it and `selected` (with an optional border) while `active`.
pub struct Hover<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    hover: Color,
    selected: Option<(Color, Option<Color>)>,
    active: bool,
    radius: f32,
}

struct HoverState {
    over: bool,
    hover: Tween,
    active: Tween,
    init: bool,
}

pub fn hover<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(
    content: impl Into<Element<'a, M, T, R>>,
    hover: Color,
    radius: f32,
) -> Hover<'a, M, T, R> {
    Hover { content: content.into(), hover, selected: None, active: false, radius }
}

impl<'a, M, T, R> Hover<'a, M, T, R> {
    /// Background (and border) shown while `active`; fades when it changes.
    pub fn selected(mut self, active: bool, bg: Color, border: Option<Color>) -> Self {
        self.active = active;
        self.selected = Some((bg, border));
        self
    }
}

impl<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a> From<Hover<'a, M, T, R>> for Element<'a, M, T, R> {
    fn from(h: Hover<'a, M, T, R>) -> Self {
        Element::new(h)
    }
}

const HOVER_IN: f32 = 0.1;
const HOVER_OUT: f32 = 0.22;

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Hover<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<HoverState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(HoverState { over: false, hover: Tween::at_rest(0.0), active: Tween::at_rest(if self.active { 1.0 } else { 0.0 }), init: true })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        let st = tree.state.downcast_mut::<HoverState>();
        if st.init {
            st.init = false;
            st.active = Tween::at_rest(if self.active { 1.0 } else { 0.0 });
        } else {
            st.active.set(if self.active { 1.0 } else { 0.0 }, 0.18);
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        let st = tree.state.downcast_mut::<HoverState>();
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft | mouse::Event::WheelScrolled { .. })
            | Event::Window(iced::window::Event::Unfocused) => {
                let over = cursor.position().is_some_and(|p| bounds.contains(p) && viewport.contains(p));
                if over != st.over {
                    st.over = over;
                    st.hover.set(if over { 1.0 } else { 0.0 }, if over { HOVER_IN } else { HOVER_OUT });
                    shell.request_redraw();
                }
            }
            e if is_redraw(e) => {
                if st.hover.running() || st.active.running() {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, T, R>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let st = tree.state.downcast_ref::<HoverState>();
        let bounds = layout.bounds();
        let radius = self.radius.min(bounds.height / 2.0).min(bounds.width / 2.0);
        let a = st.active.value();
        if let Some((bg, border)) = self.selected {
            if a > 0.001 {
                let border = border.map(|b| Border { color: crate::theme::edge(bg, Color { a: b.a * a, ..b }), width: 1.0, radius: radius.into() });
                renderer.fill_quad(
                    Quad { bounds, border: border.unwrap_or(Border { radius: radius.into(), ..Default::default() }), snap: false, ..Default::default() },
                    Color { a: bg.a * a, ..bg },
                );
            }
        }
        let h = st.hover.value();
        if h > 0.001 {
            renderer.fill_quad(
                Quad { bounds, border: Border { radius: radius.into(), ..Default::default() }, snap: false, ..Default::default() },
                Color { a: self.hover.a * h, ..self.hover },
            );
        }
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

// ------------------------------------------------------------------------ Reveal

/// Fades and rises its content in when it first appears, or when `key` changes.
pub struct Reveal<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    /// The surface color the content sits on; a veil of it fades away to fake opacity.
    veil: Color,
    radius: f32,
    rise: f32,
    duration: f32,
    key: u64,
    /// Grows from a little smaller, with a soft overshoot (dialogs).
    pop: bool,
}

struct RevealState {
    start: Instant,
    key: u64,
}

static VEILS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Fades are faked with a veil of the surface color, which would show as a
/// solid block over a background picture: off while one is behind the window.
pub fn set_veils(on: bool) {
    VEILS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn reveal<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(
    content: impl Into<Element<'a, M, T, R>>,
    veil: Color,
    radius: f32,
) -> Reveal<'a, M, T, R> {
    let veil = if VEILS.load(std::sync::atomic::Ordering::Relaxed) { veil } else { Color::TRANSPARENT };
    Reveal { content: content.into(), veil, radius, rise: 8.0, duration: 0.2, key: 0, pop: false }
}

impl<'a, M, T, R> Reveal<'a, M, T, R> {
    pub fn rise(mut self, px: f32) -> Self {
        self.rise = px;
        self
    }
    pub fn duration(mut self, secs: f32) -> Self {
        self.duration = secs;
        self
    }
    /// Dialogs: scale up from 94 % with a slight overshoot while fading in, a little slower.
    pub fn pop(mut self) -> Self {
        self.pop = true;
        self.duration = 0.32;
        self.rise = 6.0;
        self
    }
    /// Play again whenever this changes (a page or thread switch).
    pub fn key(mut self, key: u64) -> Self {
        self.key = key;
        self
    }
}

impl<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a> From<Reveal<'a, M, T, R>> for Element<'a, M, T, R> {
    fn from(r: Reveal<'a, M, T, R>) -> Self {
        Element::new(r)
    }
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Reveal<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RevealState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(RevealState { start: Instant::now(), key: self.key })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        let st = tree.state.downcast_mut::<RevealState>();
        if st.key != self.key {
            st.key = self.key;
            st.start = Instant::now();
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        let st = tree.state.downcast_ref::<RevealState>();
        if is_redraw(event) && st.start.elapsed().as_secs_f32() < self.duration + 0.03 {
            shell.request_redraw();
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, T, R>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let st = tree.state.downcast_ref::<RevealState>();
        let f = ease_out(st.start.elapsed().as_secs_f32() / self.duration);
        if f >= 1.0 {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        if self.pop {
            let raw = (st.start.elapsed().as_secs_f32() / self.duration).clamp(0.0, 1.0);
            let s = 0.94 + 0.06 * ease_out_back(raw);
            let c = bounds.center();
            let grow = iced::Transformation::translate(c.x * (1.0 - s), c.y * (1.0 - s) + (1.0 - f) * self.rise) * iced::Transformation::scale(s);
            let room = Rectangle { x: bounds.x - 40.0, y: bounds.y - 40.0, width: bounds.width + 80.0, height: bounds.height + 80.0 + self.rise };
            renderer.with_layer(room, |renderer| {
                renderer.with_transformation(grow, |renderer| {
                    self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
                    renderer.fill_quad(
                        Quad { bounds, border: Border { radius: self.radius.into(), ..Default::default() }, snap: false, ..Default::default() },
                        Color { a: self.veil.a * (1.0 - f), ..self.veil },
                    );
                });
            });
            return;
        }
        renderer.with_layer(Rectangle { y: bounds.y - 1.0, height: bounds.height + self.rise + 2.0, ..bounds }, |renderer| {
            renderer.with_translation(Vector::new(0.0, (1.0 - f) * self.rise), |renderer| {
                self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
                renderer.fill_quad(
                    Quad { bounds, border: Border { radius: self.radius.into(), ..Default::default() }, snap: false, ..Default::default() },
                    Color { a: self.veil.a * (1.0 - f), ..self.veil },
                );
            });
        });
    }
}

// -------------------------------------------------------------------------- Grow

/// Unfolds from zero to its content's height when it first appears.
pub struct Grow<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    duration: f32,
}

struct GrowState {
    start: Instant,
}

pub fn grow<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(content: impl Into<Element<'a, M, T, R>>) -> Element<'a, M, T, R> {
    Element::new(Grow { content: content.into(), duration: 0.22 })
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Grow<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<GrowState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(GrowState { start: Instant::now() })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        let s = self.content.as_widget().size();
        Size::new(s.width, Length::Shrink)
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        let child = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &limits.loose());
        let st = tree.state.downcast_ref::<GrowState>();
        let f = ease_in_out(st.start.elapsed().as_secs_f32() / self.duration);
        let size = child.size();
        layout::Node::with_children(Size::new(size.width, size.height * f), vec![child])
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, op: &mut dyn Operation) {
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().operate(&mut tree.children[0], child, renderer, op);
        }
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().update(&mut tree.children[0], event, child, cursor, renderer, clipboard, shell, viewport);
        }
        let st = tree.state.downcast_ref::<GrowState>();
        if is_redraw(event) && st.start.elapsed().as_secs_f32() < self.duration + 0.05 {
            shell.invalidate_layout();
            shell.request_redraw();
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        match layout.children().next() {
            Some(child) => self.content.as_widget().mouse_interaction(&tree.children[0], child, cursor, viewport, renderer),
            None => mouse::Interaction::None,
        }
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let Some(child) = layout.children().next() else { return };
        let bounds = layout.bounds();
        let st = tree.state.downcast_ref::<GrowState>();
        let f = ease_out(st.start.elapsed().as_secs_f32() / self.duration);
        if f >= 1.0 {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, cursor, viewport);
            return;
        }
        renderer.with_layer(bounds, |renderer| {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, cursor, viewport);
        });
    }
}

// ------------------------------------------------------------------------ Switch

/// A toggle like the web app's: a pill track and a knob that slides.
pub struct Switch<M> {
    on: bool,
    on_toggle: Option<Box<dyn Fn(bool) -> M>>,
    track_on: Color,
    track_off: Color,
    knob: Color,
}

struct SwitchState {
    pos: Tween,
    hover: Tween,
    init: bool,
}

pub fn switch<M>(on: bool, on_toggle: impl Fn(bool) -> M + 'static, track_on: Color, track_off: Color, knob: Color) -> Switch<M> {
    Switch { on, on_toggle: Some(Box::new(on_toggle)), track_on, track_off, knob }
}

const SW: f32 = 34.0;
const SH: f32 = 20.0;

impl<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a> From<Switch<M>> for Element<'a, M, T, R> {
    fn from(s: Switch<M>) -> Self {
        Element::new(s)
    }
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Switch<M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SwitchState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(SwitchState { pos: Tween::at_rest(if self.on { 1.0 } else { 0.0 }), hover: Tween::at_rest(0.0), init: true })
    }
    fn diff(&self, tree: &mut Tree) {
        let st = tree.state.downcast_mut::<SwitchState>();
        let v = if self.on { 1.0 } else { 0.0 };
        if st.init {
            st.init = false;
            st.pos = Tween::at_rest(v);
        } else {
            st.pos.set(v, 0.2);
        }
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(SW), Length::Fixed(SH))
    }
    fn layout(&mut self, _tree: &mut Tree, _renderer: &R, _limits: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(SW, SH))
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &R,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _viewport: &Rectangle,
    ) {
        let st = tree.state.downcast_mut::<SwitchState>();
        let over = cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                if let Some(f) = &self.on_toggle {
                    shell.publish(f(!self.on));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let target = if over { 1.0 } else { 0.0 };
                if (st.hover.to - target).abs() > 0.5 {
                    st.hover.set(target, 0.12);
                    shell.request_redraw();
                }
            }
            e if is_redraw(e) => {
                if st.pos.running() || st.hover.running() {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }
    fn mouse_interaction(&self, _tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &R) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Pointer } else { mouse::Interaction::None }
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, _theme: &T, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        let st = tree.state.downcast_ref::<SwitchState>();
        let b = layout.bounds();
        let p = st.pos.value();
        let mixc = |a: Color, c: Color, k: f32| Color::from_rgba(a.r + (c.r - a.r) * k, a.g + (c.g - a.g) * k, a.b + (c.b - a.b) * k, a.a + (c.a - a.a) * k);
        let track = mixc(self.track_off, self.track_on, p);
        let h = st.hover.value();
        let track = mixc(track, Color { a: track.a, ..Color::WHITE }, 0.06 * h);
        renderer.fill_quad(Quad { bounds: b, border: Border { radius: (SH / 2.0).into(), ..Default::default() }, snap: false, ..Default::default() }, track);
        let k = SH - 4.0;
        // The knob stretches a little mid-slide, like a pressed iOS switch.
        let stretch = (p * std::f32::consts::PI).sin() * 3.0;
        let x = b.x + 2.0 + (SW - 4.0 - k) * p - stretch * p;
        renderer.fill_quad(
            Quad {
                bounds: Rectangle { x, y: b.y + 2.0, width: k + stretch, height: k },
                border: Border { radius: (k / 2.0).into(), ..Default::default() },
                shadow: iced::Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.25), offset: Vector::new(0.0, 1.0), blur_radius: 3.0 },
                snap: false,
            },
            self.knob,
        );
    }
}

// ----------------------------------------------------------------------- Shimmer

/// A bright band that sweeps across a label (the "Working" word). Only the letters are drawn,
/// slice by slice in their own strength, so nothing shows behind them over a see-through window
/// or a picture.
pub struct Shimmer<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    color: Color,
}

/// `content` is a text without a color of its own: it is drawn in `color`.
pub fn shimmer<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(content: impl Into<Element<'a, M, T, R>>, color: Color) -> Element<'a, M, T, R> {
    Element::new(Shimmer { content: content.into(), color })
}

/// The slices a shimmering label `b` is drawn in at `t` (0..1 of a sweep), each with its strength.
/// They meet on whole pixels, so no letter is cut by a seam or drawn twice.
fn shimmer_slices(b: Rectangle, t: f32) -> Vec<(Rectangle, f32)> {
    let (left, right) = (b.x.floor(), (b.x + b.width).ceil());
    let step = ((right - left) / 16.0).ceil().max(1.0);
    let band = b.width * 0.45;
    let centre = b.x - band + (b.width + band * 2.0) * t;
    let mut out = Vec::with_capacity(16);
    let mut x = left;
    while x < right {
        let width = step.min(right - x);
        let away = ((x + width / 2.0 - centre).abs() / band.max(1.0)).min(1.0);
        out.push((Rectangle { x, y: b.y, width, height: b.height }, 1.0 - 0.55 * away));
        x += step;
    }
    out
}

struct ShimmerState {
    start: Instant,
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Shimmer<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ShimmerState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(ShimmerState { start: Instant::now() })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if is_redraw(event) {
            shell.request_redraw();
        }
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, _: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let st = tree.state.downcast_ref::<ShimmerState>();
        let t = (st.start.elapsed().as_secs_f32() / 1.6).fract();
        // Text clips itself to the viewport it is given.
        for (slice, strength) in shimmer_slices(layout.bounds(), t) {
            let Some(part) = slice.intersection(viewport) else { continue };
            let style = renderer::Style { text_color: Color { a: self.color.a * strength, ..self.color } };
            self.content.as_widget().draw(&tree.children[0], renderer, theme, &style, layout, cursor, &part);
        }
    }
}

// ------------------------------------------------------------------------- Probe

/// Reports its bounds (window coordinates) whenever they change, so overlays
/// can be placed against it (the composer's pickers open just above it).
pub struct Probe<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    on_bounds: Box<dyn Fn(Rectangle) -> M + 'a>,
}

pub fn probe<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(content: impl Into<Element<'a, M, T, R>>, on_bounds: impl Fn(Rectangle) -> M + 'a) -> Element<'a, M, T, R> {
    Element::new(Probe { content: content.into(), on_bounds: Box::new(on_bounds) })
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Probe<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Rectangle>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(None::<Rectangle>)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        let b = layout.bounds();
        let st = tree.state.downcast_mut::<Option<Rectangle>>();
        let moved = st.is_none_or(|old| (old.y - b.y).abs() > 0.5 || (old.x - b.x).abs() > 0.5 || (old.width - b.width).abs() > 0.5);
        if moved {
            *st = Some(b);
            shell.publish((self.on_bounds)(b));
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, T, R>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

// -------------------------------------------------------------------------- Scrim

/// What sits behind a dialog: a dim that fades in and, once ready, a blurred
/// picture of the window that fades in over it. Clicks pass through to the
/// dialog's own close area.
pub struct Scrim {
    dim: Color,
    frost: Option<(iced::widget::image::Handle, Instant)>,
    since: Instant,
}

/// `since`: when the dialog opened; `frost`: the blurred window and when it arrived.
pub fn scrim<'a, M: 'a>(dim: Color, frost: Option<(iced::widget::image::Handle, Instant)>, since: Instant) -> Element<'a, M, iced::Theme, iced::Renderer> {
    Element::new(Scrim { dim, frost, since })
}

const SCRIM_IN: f32 = 0.24;

impl<M> Widget<M, iced::Theme, iced::Renderer> for Scrim {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn update(&mut self, _: &mut Tree, event: &Event, _: Layout<'_>, _: mouse::Cursor, _: &iced::Renderer, _: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _: &Rectangle) {
        let busy = self.since.elapsed().as_secs_f32() < SCRIM_IN + 0.05 || self.frost.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs_f32() < SCRIM_IN + 0.05);
        if busy && is_redraw(event) {
            shell.request_redraw();
        }
    }
    fn draw(&self, _: &Tree, renderer: &mut iced::Renderer, _: &iced::Theme, _: &renderer::Style, layout: Layout<'_>, _: mouse::Cursor, _: &Rectangle) {
        use iced::advanced::Renderer as _;
        use iced::advanced::image::Renderer as _;
        let bounds = layout.bounds();
        if let Some((handle, at)) = &self.frost {
            let f = ease_out(at.elapsed().as_secs_f32() / SCRIM_IN);
            let mut picture = iced::advanced::image::Image::new(handle.clone());
            picture.opacity = f;
            picture.border_radius = 12.0.into();
            renderer.draw_image(picture, bounds, bounds);
        }
        let f = ease_out(self.since.elapsed().as_secs_f32() / SCRIM_IN);
        renderer.fill_quad(Quad { bounds, border: Border { radius: 12.0.into(), ..Default::default() }, ..Default::default() }, Color { a: self.dim.a * f, ..self.dim });
    }
}

#[cfg(test)]
mod shimmer_tests {
    use super::*;

    #[test]
    fn slices_cover_the_label_once_and_only_fade_it() {
        let b = Rectangle { x: 10.4, y: 3.0, width: 61.3, height: 17.0 };
        for t in [0.0, 0.3, 0.5, 0.99] {
            let parts = shimmer_slices(b, t);
            assert!(parts[0].0.x <= b.x && parts.last().map(|(r, _)| r.x + r.width).unwrap() >= b.x + b.width);
            for w in parts.windows(2) {
                assert_eq!(w[0].0.x + w[0].0.width, w[1].0.x, "no gap, no overlap");
            }
            assert!(parts.iter().all(|(r, a)| r.x.fract() == 0.0 && (0.44..=1.0).contains(a)));
        }
        let mid = shimmer_slices(b, 0.5);
        assert!(mid[mid.len() / 2].1 > mid[0].1, "the band is brightest where it is");
    }
}
