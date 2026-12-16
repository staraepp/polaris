//! The interface font, changeable while the app runs.
//!
//! iced fixes its default font at startup, so every `text` in the app goes
//! through [`text`] here instead, which sets the current family on each widget.
//! The widget tree is rebuilt on every update, so a new family shows at once.
//! Code, tool output and file changes set [`code_font`] themselves.

use iced::Font;
use iced::widget::text::{self as iced_text, IntoFragment, Text};
use std::collections::HashMap;
use std::sync::{Mutex, RwLock};

pub use iced_text::Wrapping;

static CURRENT: RwLock<Option<&'static str>> = RwLock::new(None);
static CODE: RwLock<Option<&'static str>> = RwLock::new(None);
static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);

fn leaked(family: &str) -> &'static str {
    let mut names = NAMES.lock().unwrap();
    *names.get_or_insert_with(HashMap::new).entry(family.to_owned()).or_insert_with(|| Box::leak(family.to_owned().into_boxed_str()))
}

fn slot(family: Option<&str>) -> Option<&'static str> {
    family.map(str::trim).filter(|f| !f.is_empty()).map(leaked)
}

/// Switches the family (`None` is the system default). Iced wants `&'static str`
/// names, so each distinct family is leaked once and reused.
pub fn set(family: Option<&str>) {
    *CURRENT.write().unwrap() = slot(family);
}

/// Switches the code family (`None` is the system monospace).
pub fn set_code(family: Option<&str>) {
    *CODE.write().unwrap() = slot(family);
}

pub fn current() -> Font {
    match *CURRENT.read().unwrap() {
        Some(name) => Font::with_name(name),
        None => Font::DEFAULT,
    }
}

/// The family code, tool output and file changes are drawn in.
pub fn code_font() -> Font {
    match *CODE.read().unwrap() {
        Some(name) => Font::with_name(name),
        None => Font::MONOSPACE,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_font_defaults_to_system_monospace() {
        set_code(None);
        assert_eq!(code_font(), Font::MONOSPACE);
        set_code(Some("DejaVu Sans Mono"));
        assert_eq!(code_font(), Font::with_name("DejaVu Sans Mono"));
        set_code(None);
        assert_eq!(code_font(), Font::MONOSPACE);
    }
}
