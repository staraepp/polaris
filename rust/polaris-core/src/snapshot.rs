//! SnapShots: screen captures made by the desktop's own tools, handed to the
//! running app through a folder. `polaris --snapshot` captures at the moment
//! the shortcut is pressed, so the window you were using is still in front.

use crate::sandbox::find_in_path;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Window,
    Region,
    Screen,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Window, Mode::Region, Mode::Screen];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Window => "window",
            Mode::Region => "region",
            Mode::Screen => "screen",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        Self::ALL.into_iter().find(|m| m.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// grim and slurp on Hyprland, where `hyprctl` also knows the active window.
    Hyprland,
    /// grim and slurp on another wlroots compositor: no active window.
    Wlroots,
    Spectacle,
    GnomeScreenshot,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Tool::Hyprland => "grim and slurp (Hyprland)",
            Tool::Wlroots => "grim and slurp",
            Tool::Spectacle => "Spectacle",
            Tool::GnomeScreenshot => "GNOME Screenshot",
        }
    }

    pub fn modes(self) -> &'static [Mode] {
        match self {
            Tool::Wlroots => &[Mode::Region, Mode::Screen],
            _ => &Mode::ALL,
        }
    }
}

/// Which tool fits this desktop. `has` says whether a program is installed.
pub fn choose(desktop: &str, hyprland: bool, has: impl Fn(&str) -> bool) -> Option<Tool> {
    let desktop = desktop.to_ascii_lowercase();
    let grim = has("grim") && has("slurp");
    if (hyprland || desktop.contains("hyprland")) && grim && has("hyprctl") {
        Some(Tool::Hyprland)
    } else if desktop.contains("kde") && has("spectacle") {
        Some(Tool::Spectacle)
    } else if desktop.contains("gnome") && has("gnome-screenshot") {
        Some(Tool::GnomeScreenshot)
    } else if grim && ["sway", "wlroots", "river", "niri", "wayfire", "labwc"].iter().any(|d| desktop.contains(d)) {
        Some(Tool::Wlroots)
    } else if has("spectacle") {
        Some(Tool::Spectacle)
    } else if has("gnome-screenshot") {
        Some(Tool::GnomeScreenshot)
    } else {
        grim.then_some(Tool::Wlroots)
    }
}

pub fn detect() -> Option<Tool> {
    let path = std::env::var("PATH").unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    choose(&desktop, std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(), |p| find_in_path(p, &path).is_some())
}

/// A program that talks to the compositor. The app itself runs through
/// XWayland and keeps the real Wayland display under another name.
fn tool(program: &str) -> Command {
    let mut c = Command::new(program);
    if std::env::var_os("WAYLAND_DISPLAY").is_none()
        && let Some(d) = std::env::var_os("POLARIS_WAYLAND_DISPLAY")
    {
        c.env("WAYLAND_DISPLAY", d);
    }
    c
}

/// `x,y WxH` for grim from `hyprctl -j activewindow`.
pub fn window_geometry(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let pair = |k: &str| Some((v[k][0].as_i64()?, v[k][1].as_i64()?));
    let ((x, y), (w, h)) = (pair("at")?, pair("size")?);
    (w > 0 && h > 0).then(|| format!("{x},{y} {w}x{h}"))
}

fn run(mut c: Command) -> Result<()> {
    let program = c.get_program().to_string_lossy().into_owned();
    let out = c.output().with_context(|| format!("could not run {program}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        bail!("{program} failed{}{err}", if err.is_empty() { "" } else { ": " });
    }
    Ok(())
}

fn shoot(with: Tool, mode: Mode, to: &Path) -> Result<()> {
    match with {
        Tool::Hyprland | Tool::Wlroots => {
            let area = match mode {
                Mode::Screen => None,
                Mode::Window if with == Tool::Hyprland => {
                    let out = tool("hyprctl").args(["-j", "activewindow"]).output().context("could not run hyprctl")?;
                    Some(window_geometry(&String::from_utf8_lossy(&out.stdout)).context("No active window to capture.")?)
                }
                _ => {
                    let out = tool("slurp").output().context("could not run slurp")?;
                    if !out.status.success() {
                        bail!("Capture cancelled.");
                    }
                    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
                }
            };
            let mut c = tool("grim");
            if let Some(area) = area {
                c.arg("-g").arg(area);
            }
            c.arg(to);
            run(c)
        }
        Tool::Spectacle => {
            let flag = match mode {
                Mode::Window => "-a",
                Mode::Region => "-r",
                Mode::Screen => "-f",
            };
            let mut c = tool("spectacle");
            c.args(["-b", "-n", flag, "-o"]).arg(to);
            run(c)
        }
        Tool::GnomeScreenshot => {
            let mut c = tool("gnome-screenshot");
            match mode {
                Mode::Window => drop(c.arg("-w")),
                Mode::Region => drop(c.arg("-a")),
                Mode::Screen => {}
            }
            c.arg("-f").arg(to);
            run(c)
        }
    }
}

pub fn inbox(home: &Path) -> PathBuf {
    home.join("snapshots")
}

/// Takes a capture into the inbox. The file appears under its final name only
/// once complete, readable by the owner alone.
pub fn capture(home: &Path, mode: Mode) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let with = detect().context("No screenshot tool found. Install grim and slurp, Spectacle or GNOME Screenshot.")?;
    let dir = inbox(home);
    crate::store::private_dir(home)?;
    crate::store::private_dir(&dir)?;
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
    let part = dir.join(format!(".{stamp}.png"));
    let done = dir.join(format!("SnapShot-{stamp}.png"));
    let result = shoot(with, mode, &part).and_then(|()| {
        if std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) == 0 {
            bail!("Capture cancelled.");
        }
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&part, &done)?;
        Ok(done)
    });
    if result.is_err() {
        std::fs::remove_file(&part).ok();
    }
    result
}

/// Finished captures waiting for the app, oldest first. Ones older than
/// `keep` are deleted: a forgotten capture should not turn up days later.
pub fn waiting(home: &Path, keep: Duration) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(inbox(home)) else { return vec![] };
    let mut found = vec![];
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).unwrap_or_default();
        if age > keep {
            std::fs::remove_file(e.path()).ok();
        } else if name.starts_with("SnapShot-") && name.ends_with(".png") {
            found.push(e.path());
        }
    }
    found.sort();
    found
}

/// The camera click, through whichever player the desktop has.
pub fn play_sound() {
    let file = "/usr/share/sounds/freedesktop/stereo/camera-shutter.oga";
    if !Path::new(file).exists() {
        return;
    }
    for player in ["pw-play", "paplay"] {
        if tool(player).arg(file).status().is_ok() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_desktops_tool() {
        let all = |_: &str| true;
        assert_eq!(choose("Hyprland", false, all), Some(Tool::Hyprland));
        assert_eq!(choose("KDE", false, all), Some(Tool::Spectacle));
        assert_eq!(choose("ubuntu:GNOME", false, all), Some(Tool::GnomeScreenshot));
        assert_eq!(choose("sway", false, all), Some(Tool::Wlroots));
        assert_eq!(choose("KDE", false, |p| p == "grim" || p == "slurp"), Some(Tool::Wlroots));
        assert_eq!(choose("KDE", false, |_| false), None);
    }

    #[test]
    fn reads_the_active_window() {
        assert_eq!(window_geometry(r#"{"at":[20,37],"size":[1892,964]}"#).as_deref(), Some("20,37 1892x964"));
        assert_eq!(window_geometry("{}"), None);
    }

    #[test]
    fn inbox_lists_finished_captures_and_drops_old_ones() {
        let home = std::env::temp_dir().join(format!("polaris-snap-{}", std::process::id()));
        std::fs::create_dir_all(inbox(&home)).unwrap();
        for n in ["SnapShot-2.png", "SnapShot-1.png", ".3.png"] {
            std::fs::write(inbox(&home).join(n), "x").unwrap();
        }
        let names: Vec<_> = waiting(&home, Duration::from_secs(600)).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["SnapShot-1.png", "SnapShot-2.png"]);
        std::thread::sleep(Duration::from_millis(20));
        assert!(waiting(&home, Duration::ZERO).is_empty());
        assert_eq!(std::fs::read_dir(inbox(&home)).unwrap().count(), 0);
        std::fs::remove_dir_all(home).ok();
    }
}
