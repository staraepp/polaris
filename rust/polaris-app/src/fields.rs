//! What every text field in the app gets, on top of iced's own:
//!
//! - `root`: wraps the whole window so Ctrl+V in any field reads the system clipboard through
//!   `wl-paste` / `xclip` first (iced's own clipboard misses what many Wayland apps copy), then
//!   falls back to iced's.
//! - `input` / `editor`: Ctrl+Z undoes and Ctrl+Shift+Z (or Ctrl+Y) redoes while the field has
//!   focus. Typing is grouped into runs (a word, or a burst without a pause), like most editors.

use iced::advanced::clipboard::Kind;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay};
use iced::widget::text_editor;
use iced::{Element, Event, Length, Rectangle, Size, Vector, keyboard, mouse};
use std::time::{Duration, Instant};

type Theme = iced::Theme;
type Renderer = iced::Renderer;

/// Steps kept per field.
const LIMIT: usize = 200;
/// A pause this long starts a new undo step.
const PAUSE: Duration = Duration::from_millis(1000);

/// The undo and redo stacks of one field.
#[derive(Debug, Default)]
pub struct History {
    key: String,
    last: Option<String>,
    undo: Vec<String>,
    redo: Vec<String>,
    /// When the running group of edits last changed, and whether it was adding text.
    run: Option<(Instant, bool)>,
}

impl History {
    /// Notes the field's current text. `key` names the field: a different field showing up in
    /// the same place starts a fresh history.
    pub fn observe(&mut self, key: &str, now: &str, at: Instant) {
        if self.key != key {
            *self = History { key: key.to_owned(), ..Default::default() };
        }
        let Some(last) = self.last.as_deref() else {
            self.last = Some(now.to_owned());
            return;
        };
        if last == now {
            return;
        }
        let (a, b) = (last.chars().count(), now.chars().count());
        let adding = b > a;
        let one_char = a.abs_diff(b) == 1;
        let typed_space = adding && now.ends_with(char::is_whitespace) && !last.ends_with(char::is_whitespace);
        let same_run = matches!(self.run, Some((t, dir)) if dir == adding && at.saturating_duration_since(t) < PAUSE);
        if !(one_char && same_run && !typed_space) {
            self.undo.push(last.to_owned());
            if self.undo.len() > LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.run = Some((at, adding));
        self.last = Some(now.to_owned());
    }

    /// The text to go back to, if any.
    pub fn undo(&mut self) -> Option<String> {
        let target = self.undo.pop()?;
        if let Some(cur) = self.last.replace(target.clone()) {
            self.redo.push(cur);
        }
        self.run = None;
        Some(target)
    }

    /// The text an undo left, if any.
    pub fn redo(&mut self) -> Option<String> {
        let target = self.redo.pop()?;
        if let Some(cur) = self.last.replace(target.clone()) {
            self.undo.push(cur);
        }
        self.run = None;
        Some(target)
    }
}

/// A `text_input` with undo and redo. `build` styles it (everything but `on_input`).
pub fn input<'a, M: Clone + 'a>(
    hint: &str,
    value: &str,
    on_input: impl Fn(String) -> M + 'a,
    build: impl FnOnce(iced::widget::TextInput<'a, M>) -> iced::widget::TextInput<'a, M>,
) -> Element<'a, M> {
    let set = std::rc::Rc::new(on_input);
    let typed = set.clone();
    let field = build(iced::widget::text_input(hint, value).on_input(move |s| typed(s)));
    Element::new(Undo { content: field.into(), key: hint.to_owned(), value: value.to_owned(), set: Box::new(move |s| vec![set(s)]), input: true })
}

/// Undo and redo for a `text_editor`. `on_action` is the message its `on_action` sends.
pub fn editor<'a, M: 'a>(
    field: impl Into<Element<'a, M>>,
    key: &str,
    content: &text_editor::Content,
    on_action: impl Fn(text_editor::Action) -> M + 'a,
) -> Element<'a, M> {
    let set = move |s: String| {
        let edit = if s.is_empty() { text_editor::Edit::Delete } else { text_editor::Edit::Paste(std::sync::Arc::new(s)) };
        vec![on_action(text_editor::Action::SelectAll), on_action(text_editor::Action::Edit(edit))]
    };
    Element::new(Undo { content: field.into(), key: key.to_owned(), value: content.text(), set: Box::new(set), input: false })
}

struct Undo<'a, M> {
    content: Element<'a, M>,
    key: String,
    value: String,
    /// The messages that put a text in the field.
    set: Box<dyn Fn(String) -> Vec<M> + 'a>,
    /// A `text_input` (its cursor is moved to the end after an undo).
    input: bool,
}

struct UndoState {
    history: History,
    /// After an undo, move the input's cursor to the end once the text arrives.
    cursor_to_end: Option<String>,
}

/// Which way Ctrl+Z / Ctrl+Shift+Z / Ctrl+Y goes, if the key is one of them.
fn undo_key(key: &keyboard::Key, physical: keyboard::key::Physical, modifiers: keyboard::Modifiers) -> Option<bool> {
    if !modifiers.command() || modifiers.alt() {
        return None;
    }
    match key.to_latin(physical).map(|c| c.to_ascii_lowercase()) {
        Some('z') => Some(modifiers.shift()),
        Some('y') if !modifiers.shift() => Some(true),
        _ => None,
    }
}

/// Whether anything focusable under a widget has focus.
struct AnyFocused(bool);

impl Operation for AnyFocused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(&mut self, _id: Option<&iced::widget::Id>, _bounds: Rectangle, state: &mut dyn operation::Focusable) {
        self.0 |= state.is_focused();
    }
}

impl<M> Widget<M, Theme, Renderer> for Undo<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<UndoState>()
    }
    fn state(&self) -> tree::State {
        let mut history = History::default();
        history.observe(&self.key, &self.value, Instant::now());
        tree::State::new(UndoState { history, cursor_to_end: None })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
        let st = tree.state.downcast_mut::<UndoState>();
        st.history.observe(&self.key, &self.value, Instant::now());
        if st.cursor_to_end.as_deref() == Some(self.value.as_str()) {
            st.cursor_to_end = None;
            if self.input
                && let tree::State::Some(inner) = &mut tree.children[0].state
                && let Some(s) = inner.downcast_mut::<iced::widget::text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>>()
            {
                s.move_cursor_to_end();
            }
        }
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, op: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, physical_key, modifiers, .. }) = event
            && let Some(redo) = undo_key(key, *physical_key, *modifiers)
        {
            let mut focused = AnyFocused(false);
            self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, &mut focused);
            if focused.0 {
                let st = tree.state.downcast_mut::<UndoState>();
                let target = if redo { st.history.redo() } else { st.history.undo() };
                if let Some(text) = target {
                    st.cursor_to_end = Some(text.clone());
                    for m in (self.set)(text) {
                        shell.publish(m);
                    }
                }
                shell.capture_event();
                return;
            }
        }
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
    fn draw(&self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

/// iced's clipboard, read through the system's clipboard tools first.
struct SystemClipboard<'c> {
    inner: &'c mut dyn Clipboard,
}

impl Clipboard for SystemClipboard<'_> {
    fn read(&self, kind: Kind) -> Option<String> {
        polaris_core::attachment::clipboard_text_blocking(kind == Kind::Primary).or_else(|| self.inner.read(kind))
    }
    fn write(&mut self, kind: Kind, contents: String) {
        self.inner.write(kind, contents);
    }
}

/// The whole window, with every field's Ctrl+V reading the system clipboard.
pub fn root<'a, M: 'a, R: iced::advanced::Renderer + 'a>(content: impl Into<Element<'a, M, Theme, R>>) -> Element<'a, M, Theme, R> {
    Element::new(Root { content: content.into(), read: polaris_core::attachment::clipboard_text_blocking })
}

struct Root<'a, M, R> {
    content: Element<'a, M, Theme, R>,
    /// Reads the system clipboard's text (`true`: the middle-click selection).
    read: fn(bool) -> Option<String>,
}

/// Ctrl+V, Ctrl+Shift+V or Shift+Insert.
fn paste_key(key: &keyboard::Key, physical: keyboard::key::Physical, modifiers: keyboard::Modifiers) -> bool {
    let v = modifiers.command() && !modifiers.alt() && key.to_latin(physical).is_some_and(|c| c.eq_ignore_ascii_case(&'v'));
    let insert = modifiers.shift() && !modifiers.command() && matches!(key, keyboard::Key::Named(keyboard::key::Named::Insert));
    v || insert
}

/// Whether a `text_input` (not a `text_editor`, whose pastes the app handles) has focus. A text
/// input reports itself as a text input, then as focusable, with the same bounds.
#[derive(Default)]
struct FocusedTextInput {
    last: Option<Rectangle>,
    found: bool,
}

impl Operation for FocusedTextInput {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn text_input(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, _state: &mut dyn operation::TextInput) {
        self.last = Some(bounds);
    }
    fn focusable(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, state: &mut dyn operation::Focusable) {
        if state.is_focused() && self.last == Some(bounds) {
            self.found = true;
        }
        self.last = None;
    }
}

/// Pasted text for a one-line field: line breaks become spaces, other control characters go.
fn one_line(s: &str) -> String {
    s.trim_end_matches(['\n', '\r']).chars().map(|c| if c == '\n' { ' ' } else { c }).filter(|c| !c.is_control()).collect()
}

impl<M, R: iced::advanced::Renderer> Widget<M, Theme, R> for Root<'_, M, R> {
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
        // Ctrl+V in a text input: the system clipboard's text goes in as typed text, without
        // leaning on the input's own shortcut handling (which reads iced's clipboard and its own
        // copy of the modifier keys).
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, physical_key, modifiers, .. }) = event
            && paste_key(key, *physical_key, *modifiers)
        {
            let mut focused = FocusedTextInput::default();
            self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, &mut focused);
            if focused.found
                && let Some(text) = (self.read)(false).or_else(|| clipboard.read(Kind::Standard)).map(|t| one_line(&t)).filter(|t| !t.is_empty())
            {
                let commit = Event::InputMethod(iced::advanced::input_method::Event::Commit(text));
                self.content.as_widget_mut().update(&mut tree.children[0], &commit, layout, cursor, renderer, clipboard, shell, viewport);
                shell.capture_event();
                return;
            }
        }
        let mut clipboard = SystemClipboard { inner: clipboard };
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, &mut clipboard, shell, viewport);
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
    ) -> Option<overlay::Element<'b, M, Theme, R>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
    fn draw(&self, tree: &Tree, renderer: &mut R, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(h: &mut History, steps: &[&str], start: Instant, gap_ms: u64) {
        for (i, s) in steps.iter().enumerate() {
            h.observe("f", s, start + Duration::from_millis(gap_ms * i as u64));
        }
    }

    #[test]
    fn quick_typing_is_one_step_per_word() {
        let t0 = Instant::now();
        let mut h = History::default();
        typed(&mut h, &["", "h", "hi", "hi ", "hi t", "hi th"], t0, 50);
        assert_eq!(h.undo().as_deref(), Some("hi"));
        assert_eq!(h.undo().as_deref(), Some(""));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo().as_deref(), Some("hi"));
        assert_eq!(h.redo().as_deref(), Some("hi th"));
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn a_pause_or_a_paste_starts_a_new_step() {
        let t0 = Instant::now();
        let mut h = History::default();
        typed(&mut h, &["", "a", "ab"], t0, 2000);
        h.observe("f", "ab pasted", t0 + Duration::from_secs(5));
        assert_eq!(h.undo().as_deref(), Some("ab"));
        assert_eq!(h.undo().as_deref(), Some("a"));
        assert_eq!(h.undo().as_deref(), Some(""));
    }

    #[test]
    fn deleting_after_typing_is_its_own_step() {
        let t0 = Instant::now();
        let mut h = History::default();
        typed(&mut h, &["", "a", "ab", "a"], t0, 50);
        assert_eq!(h.undo().as_deref(), Some("ab"));
        assert_eq!(h.undo().as_deref(), Some(""));
    }

    #[test]
    fn an_edit_after_undo_drops_redo_and_the_echo_is_ignored() {
        let t0 = Instant::now();
        let mut h = History::default();
        typed(&mut h, &["", "one"], t0, 50);
        let back = h.undo().unwrap();
        // The app shows the undone text: not a new step.
        h.observe("f", &back, t0 + Duration::from_secs(1));
        assert_eq!(h.redo().as_deref(), Some("one"));
        h.undo();
        h.observe("f", "x", t0 + Duration::from_secs(2));
        assert_eq!(h.redo(), None);
    }

    #[test]
    fn another_field_in_the_same_place_starts_fresh() {
        let t0 = Instant::now();
        let mut h = History::default();
        typed(&mut h, &["", "secret"], t0, 50);
        h.observe("other", "", t0 + Duration::from_secs(1));
        assert_eq!(h.undo(), None);
    }

    #[test]
    fn undo_keys() {
        use keyboard::key::{Code, Physical};
        let z = keyboard::Key::Character("z".into());
        let big_z = keyboard::Key::Character("Z".into());
        let p = Physical::Code(Code::KeyZ);
        assert_eq!(undo_key(&z, p, keyboard::Modifiers::COMMAND), Some(false));
        assert_eq!(undo_key(&big_z, p, keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT), Some(true));
        assert_eq!(undo_key(&keyboard::Key::Character("y".into()), Physical::Code(Code::KeyY), keyboard::Modifiers::COMMAND), Some(true));
        assert_eq!(undo_key(&z, p, keyboard::Modifiers::empty()), None);
    }

    /// Drives a focused text input inside `root` with a click, Ctrl and V, like the window does.
    #[test]
    fn ctrl_v_in_a_field_pastes_through_root() {
        use iced::advanced::widget::Tree;
        use iced::advanced::{Shell, layout};
        use iced::{Point, Size, keyboard, mouse};

        struct Fake(String);
        impl Clipboard for Fake {
            fn read(&self, _: Kind) -> Option<String> {
                Some(self.0.clone())
            }
            fn write(&mut self, _: Kind, _: String) {}
        }

        let field = iced::widget::text_input::<String, Theme, ()>("URL", "").on_input(|s| s).width(200);
        let mut el: Element<'_, String, Theme, ()> = Element::new(Root { content: field.into(), read: |_| Some("https://example.org/o/r.git\n".into()) });
        let mut tree = Tree::new(&el);
        let node = el.as_widget_mut().layout(&mut tree, &(), &layout::Limits::new(Size::ZERO, Size::new(400.0, 100.0)));
        let at = mouse::Cursor::Available(Point::new(5.0, 5.0));
        let viewport = iced::Rectangle::with_size(Size::new(400.0, 100.0));
        let mut clipboard = Fake("from iced".into());
        let mut messages = vec![];
        let v = keyboard::Key::Character("v".into());
        for event in [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: v.clone(),
                modified_key: v.clone(),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyV),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::COMMAND,
                text: None,
                repeat: false,
            }),
        ] {
            let mut shell = Shell::new(&mut messages);
            el.as_widget_mut().update(&mut tree, &event, Layout::new(&node), at, &(), &mut clipboard, &mut shell, &viewport);
        }
        // No ModifiersChanged reached the input: Root pastes from the key press alone.
        assert_eq!(messages.last().map(String::as_str), Some("https://example.org/o/r.git"));
        assert_eq!(one_line("a\nb\r\n"), "a b");
    }
}
