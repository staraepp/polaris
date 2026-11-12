//! Two small custom widgets that make the UI move smoothly without rebuilding it
//! every frame: `SmoothScroll` (eased wheel scrolling, stick-to-bottom) and
//! `Reveal` (menus and dialogs rise and fade in).

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::{Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector, mouse};
use std::time::{Duration, Instant};

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// ------------------------------------------------------------------ SmoothScroll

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
    offset: f32,
    target: f32,
    content_h: f32,
    view_h: f32,
    last_frame: Option<Instant>,
    last_scroll: Option<Instant>,
}

impl Default for ScrollState {
    fn default() -> Self {
        Self { key: 0, init: false, offset: 0.0, target: 0.0, content_h: 0.0, view_h: 0.0, last_frame: None, last_scroll: None }
    }
}

impl ScrollState {
    fn max(&self) -> f32 {
        (self.content_h - self.view_h).max(0.0)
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
        let was_at_bottom = st.offset >= old_max - 6.0;
        st.content_h = child.size().height;
        st.view_h = size.height;
        let new_max = st.max();
        if !st.init || st.key != self.key {
            st.init = true;
            st.key = self.key;
            st.offset = if self.bottom { new_max } else { 0.0 };
            st.target = st.offset;
        } else if self.bottom && was_at_bottom && st.target >= old_max - 6.0 {
            st.target = new_max; // follow growing content, eased
        }
        st.target = st.target.clamp(0.0, new_max);
        st.offset = st.offset.clamp(0.0, new_max);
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
        let offset = tree.state.downcast_ref::<ScrollState>().offset;
        let shifted = match cursor {
            mouse::Cursor::Available(p) if bounds.contains(p) => mouse::Cursor::Available(Point::new(p.x, p.y + offset)),
            _ => mouse::Cursor::Unavailable,
        };
        let child_viewport = Rectangle { y: bounds.y + offset, ..bounds };
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().update(&mut tree.children[0], event, child, shifted, renderer, clipboard, shell, &child_viewport);
        }
        let st = tree.state.downcast_mut::<ScrollState>();
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) && !shell.is_event_captured() => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y * 64.0,
                    mouse::ScrollDelta::Pixels { y, .. } => *y,
                };
                st.target = (st.target - dy).clamp(0.0, st.max());
                st.last_scroll = Some(Instant::now());
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                let dt = st.last_frame.map(|l| now.duration_since(l).as_secs_f32()).unwrap_or(1.0 / 60.0).min(0.1);
                st.last_frame = Some(*now);
                let diff = st.target - st.offset;
                if diff.abs() > 0.25 {
                    st.offset += diff * (1.0 - (-dt * 14.0).exp());
                    shell.request_redraw();
                } else {
                    st.offset = st.target;
                    st.last_frame = None;
                }
                // Keep redrawing while the scrollbar is fading out.
                if st.last_scroll.is_some_and(|s| s.elapsed() < Duration::from_millis(1400)) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        let bounds = layout.bounds();
        let offset = tree.state.downcast_ref::<ScrollState>().offset;
        let shifted = match cursor {
            mouse::Cursor::Available(p) if bounds.contains(p) => mouse::Cursor::Available(Point::new(p.x, p.y + offset)),
            _ => mouse::Cursor::Unavailable,
        };
        match layout.children().next() {
            Some(child) => self.content.as_widget().mouse_interaction(&tree.children[0], child, shifted, viewport, renderer),
            None => mouse::Interaction::None,
        }
    }

    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle) {
        let bounds = layout.bounds();
        let st = tree.state.downcast_ref::<ScrollState>();
        let Some(child) = layout.children().next() else { return };
        let shifted = match cursor {
            mouse::Cursor::Available(p) if bounds.contains(p) => mouse::Cursor::Available(Point::new(p.x, p.y + st.offset)),
            _ => mouse::Cursor::Unavailable,
        };
        let child_viewport = Rectangle { y: bounds.y + st.offset, ..bounds };
        renderer.with_layer(bounds, |renderer| {
            renderer.with_translation(Vector::new(0.0, -st.offset), |renderer| {
                self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, shifted, &child_viewport);
            });
        });
        let max = st.max();
        if max > 1.0 {
            let since = st.last_scroll.map(|s| s.elapsed().as_secs_f32()).unwrap_or(9.0);
            let alpha = if since < 0.9 { 1.0 } else { (1.0 - (since - 0.9) / 0.5).clamp(0.0, 1.0) };
            if alpha > 0.0 {
                let thumb = (st.view_h * st.view_h / st.content_h).clamp(28.0, st.view_h);
                let y = bounds.y + st.offset / max * (st.view_h - thumb);
                renderer.with_layer(bounds, |renderer| {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle { x: bounds.x + bounds.width - 7.0, y, width: 4.0, height: thumb },
                            border: Border { radius: 2.0.into(), ..Default::default() },
                            ..Default::default()
                        },
                        Color { a: self.bar.a * alpha, ..self.bar },
                    );
                });
            }
        }
    }
}

// ------------------------------------------------------------------------ Reveal

/// Fades and rises its content in when it first appears.
pub struct Reveal<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    /// The surface color the content sits on; a veil of it fades away to fake opacity.
    veil: Color,
    radius: f32,
    rise: f32,
    duration: f32,
}

struct RevealState {
    start: Instant,
}

pub fn reveal<'a, M: 'a, T: 'a, R: iced::advanced::Renderer + 'a>(
    content: impl Into<Element<'a, M, T, R>>,
    veil: Color,
    radius: f32,
) -> Element<'a, M, T, R> {
    Element::new(Reveal { content: content.into(), veil, radius, rise: 10.0, duration: 0.18 })
}

impl<M, T, R: iced::advanced::Renderer> Widget<M, T, R> for Reveal<'_, M, T, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RevealState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(RevealState { start: Instant::now() })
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
        if st.start.elapsed().as_secs_f32() < self.duration + 0.05 {
            shell.request_redraw();
        }
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &R) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &T, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let st = tree.state.downcast_ref::<RevealState>();
        let f = ease_out(st.start.elapsed().as_secs_f32() / self.duration);
        if f >= 1.0 {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        renderer.with_layer(Rectangle { height: bounds.height + self.rise, ..bounds }, |renderer| {
            renderer.with_translation(Vector::new(0.0, (1.0 - f) * self.rise), |renderer| {
                self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
                renderer.fill_quad(
                    Quad { bounds, border: Border { radius: self.radius.into(), ..Default::default() }, ..Default::default() },
                    Color { a: self.veil.a * (1.0 - f), ..self.veil },
                );
            });
        });
    }
}
