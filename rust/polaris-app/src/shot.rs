//! Developer hook for checking the look without a screen grabber: with
//! `POLARIS_SHOT=/tmp/x.rgba` the app captures its own window after
//! `POLARIS_SHOT_DELAY` ms (default 2500), writes `"<w> <h>\n"` plus raw RGBA
//! to that file and quits. Unset, it does nothing.

use crate::app::Msg;
use iced::Task;
use std::time::Duration;

pub fn boot() -> Option<Task<Msg>> {
    std::env::var_os("POLARIS_SHOT")?;
    let ms = std::env::var("POLARIS_SHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(2500);
    // POLARIS_SHOT_POPUP=model|effort|access|usage opens that pop-up first.
    let popup = match std::env::var("POLARIS_SHOT_POPUP").as_deref() {
        Ok("model") => Some(crate::app::PopupKind::Model),
        Ok("effort") => Some(crate::app::PopupKind::Effort),
        Ok("access") => Some(crate::app::PopupKind::Access),
        Ok("usage") => Some(crate::app::PopupKind::Usage),
        _ => None,
    };
    let open = match popup {
        Some(k) => Task::perform(tokio::time::sleep(Duration::from_millis(600)), move |_| Msg::OpenPopup(k)),
        None => Task::none(),
    };
    Some(Task::batch([
        open,
        Task::perform(tokio::time::sleep(Duration::from_millis(ms)), |_| ())
            .then(|_| iced::window::latest())
            .and_then(iced::window::screenshot)
            .map(Msg::Shot),
    ]))
}

pub fn save(s: iced::window::Screenshot) -> Task<Msg> {
    if let Some(path) = std::env::var_os("POLARIS_SHOT") {
        let mut out = format!("{} {}\n", s.size.width, s.size.height).into_bytes();
        out.extend_from_slice(&s.rgba);
        let _ = std::fs::write(path, out);
    }
    iced::window::latest().and_then(iced::window::close)
}
