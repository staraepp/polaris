//! Makes a plain `cargo install` enough: on start (Linux) Polaris writes its own
//! app-menu entry and icon under `~/.local/share`, so it shows up in the launcher
//! and the window matches it in the taskbar and task manager.
//!
//! The file name doubles as the window's app id (`APP_ID`), which is how the
//! desktop environment pairs a running window with its menu entry and icon.

/// Window class / Wayland app id. Must equal the `.desktop` file's base name.
pub const APP_ID: &str = "polaris-rust";

/// 256 px icon for the launcher; the 64 px raw RGBA is the window's own icon.
pub const ICON_PNG: &[u8] = include_bytes!("../assets/polaris.png");
const ICON_RGBA_64: &[u8] = include_bytes!("../assets/polaris-64.rgba");

pub fn window_icon() -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(ICON_RGBA_64.to_vec(), 64, 64).ok()
}

/// The `.desktop` file text for a binary at `exe`.
pub fn entry_text(exe: &str) -> String {
    // The Exec value is a quoted string; `\`, `"`, `$` and the backtick need escaping,
    // and a literal `%` is written `%%`.
    let mut exec = String::new();
    for c in exe.chars() {
        match c {
            '\\' | '"' | '`' | '$' => {
                exec.push('\\');
                exec.push('\\');
                exec.push(c);
            }
            '%' => exec.push_str("%%"),
            _ => exec.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Polaris Rust\nComment=Coding agents in one native window\n\
         Exec=\"{exec}\" %U\nIcon={APP_ID}\nTerminal=false\nCategories=Development;\n\
         StartupWMClass={APP_ID}\nStartupNotify=true\n"
    )
}

/// Writes `path` only when its content differs. Returns whether it wrote.
fn write_if_changed(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)?;
    Ok(true)
}

/// Installs or refreshes the menu entry and icon. Silent on failure: the app must
/// start even on a read-only home. Opt out with `POLARIS_NO_DESKTOP_ENTRY=1`.
#[cfg(target_os = "linux")]
pub fn ensure() {
    use std::path::PathBuf;
    if std::env::var_os("POLARIS_NO_DESKTOP_ENTRY").is_some() {
        return;
    }
    let Some(exe) = polaris_core::platform::this_program() else { return };
    // `cargo run` builds live in `target/`; they come and go, so do not point the menu at them.
    if exe.components().any(|c| c.as_os_str() == "target") {
        return;
    }
    let Some(exe) = exe.to_str() else { return };
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let Some(data) = data else { return };
    let icon = data.join(format!("icons/hicolor/256x256/apps/{APP_ID}.png"));
    let entry = data.join(format!("applications/{APP_ID}.desktop"));
    let _ = write_if_changed(&icon, ICON_PNG);
    if write_if_changed(&entry, entry_text(exe).as_bytes()).unwrap_or(false) {
        let _ = polaris_core::platform::cmd("update-desktop-database")
            .arg(data.join("applications"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(not(target_os = "linux"))]
pub fn ensure() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_names_app_id_and_quotes_exec() {
        let t = entry_text("/home/a b/.cargo/bin/polaris");
        assert!(t.contains("Exec=\"/home/a b/.cargo/bin/polaris\" %U"));
        assert!(t.contains("StartupWMClass=polaris-rust"));
        assert!(t.contains("Icon=polaris-rust"));
    }

    #[test]
    fn entry_escapes_percent_and_dollar() {
        let t = entry_text("/x/50%/$p");
        assert!(t.contains("Exec=\"/x/50%%/\\\\$p\" %U"));
    }

    #[test]
    fn embedded_icon_sizes() {
        assert_eq!(ICON_RGBA_64.len(), 64 * 64 * 4);
        assert!(ICON_PNG.starts_with(b"\x89PNG"));
    }
}
