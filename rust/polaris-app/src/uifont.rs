//! The interface font, changeable while the app runs.
//!
//! iced fixes its default font at startup, so every `text` in the app goes
//! through [`text`] here instead, which sets the current family on each widget.
//! The widget tree is rebuilt on every update, so a new family shows at once.
//! Code, tool output and file changes set `Font::MONOSPACE` themselves.

use iced::Font;
use iced::widget::text::{self as iced_text, IntoFragment, Text};
use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

pub use iced_text::Wrapping;

static CURRENT: RwLock<Option<&'static str>> = RwLock::new(None);
static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);

/// Switches the family (`None` is the system default). Iced wants `&'static str`
/// names, so each distinct family is leaked once and reused.
pub fn set(family: Option<&str>) {
    let name = family.map(str::trim).filter(|f| !f.is_empty()).map(|f| {
        let mut names = NAMES.lock().unwrap();
        *names.get_or_insert_with(HashMap::new).entry(f.to_owned()).or_insert_with(|| Box::leak(f.to_owned().into_boxed_str()))
    });
    *CURRENT.write().unwrap() = name;
}

pub fn current() -> Font {
    match *CURRENT.read().unwrap() {
        Some(name) => Font::with_name(name),
        None => Font::DEFAULT,
    }
}

/// `iced::widget::text` wearing the current interface font.
pub fn text<'a, Theme, Renderer>(content: impl IntoFragment<'a>) -> Text<'a, Theme, Renderer>
where
    Theme: iced_text::Catalog + 'a,
    Renderer: iced::advanced::text::Renderer<Font = Font>,
{
    iced::widget::text(content).font(current())
}
