//! Developer hook for checking the look without a screen grabber: with
//! `POLARIS_SHOT=/tmp/x.rgba` the app captures its own window after
//! `POLARIS_SHOT_DELAY` ms (default 2500), writes `"<w> <h>\n"` plus raw RGBA
//! to that file and quits. Unset, it does nothing. The capture reuses the
//! last drawn frame, so a text editor changed since then can come out blank;
//! `grim` on the real window shows what is on screen.

use crate::app::Msg;
use iced::Task;
use std::time::Duration;

pub fn boot() -> Option<Task<Msg>> {
    std::env::var_os("POLARIS_SHOT")?;
    let ms = std::env::var("POLARIS_SHOT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(2500);
    // POLARIS_SHOT_POPUP=model|effort|access|usage|project|fresh|pull|pull-ai opens that pop-up or dialog first.
    let popup = match std::env::var("POLARIS_SHOT_POPUP").as_deref() {
        Ok("model") => Some(crate::app::PopupKind::Tune),
        Ok("effort") => Some(crate::app::PopupKind::Tune),
        Ok("access") => Some(crate::app::PopupKind::Access),
        Ok("usage") => Some(crate::app::PopupKind::Usage),
        Ok("project") => Some(crate::app::PopupKind::DraftProject),
        Ok("tune") => Some(crate::app::PopupKind::Tune),
        _ => None,
    };
    let fresh = std::env::var("POLARIS_SHOT_POPUP").as_deref() == Ok("fresh");
    let pull = std::env::var("POLARIS_SHOT_POPUP").as_deref() == Ok("pull");
    let pull_ai = std::env::var("POLARIS_SHOT_POPUP").as_deref() == Ok("pull-ai");
    let open = match popup {
        None if pull => Task::perform(tokio::time::sleep(Duration::from_millis(600)), |_| Msg::NewPull(crate::new_pull::NewPullMsg::Open(None))),
        // pull-ai: then Write with AI, once the folder is read.
        None if pull_ai => Task::batch([
            Task::perform(tokio::time::sleep(Duration::from_millis(600)), |_| Msg::NewPull(crate::new_pull::NewPullMsg::Open(None))),
            Task::perform(tokio::time::sleep(Duration::from_millis(6000)), |_| Msg::NewPull(crate::new_pull::NewPullMsg::Describe)),
        ]),
        None if fresh => Task::perform(tokio::time::sleep(Duration::from_millis(600)), |_| Msg::FreshOpen),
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

/// `POLARIS_SHOT_GLOW=typing|gold|silver|red` forces the composer glow for screenshots.
pub fn forced_glow() -> Option<crate::fx::Glow> {
    use crate::fx::Glow;
    match std::env::var("POLARIS_SHOT_GLOW").ok()?.as_str() {
        "typing" => Some(Glow::Typing),
        "gold" => Some(Glow::Gold),
        "silver" => Some(Glow::Silver),
        "red" => Some(Glow::LowQuota),
        _ => None,
    }
}
