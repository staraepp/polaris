// A window app: no console behind it on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod composer_lists;
mod acp_view;
mod frog_view;
mod mascot;
mod pet;
mod connections;
mod activity;
mod add_project;
mod anim;
mod app;
mod beam;
mod orb;
mod orb_view;
mod pages;
mod crew;
mod panel;
mod palette;
mod palettes;
mod bot;
mod star;
mod companion;
mod cover;
mod dashboard;
mod desktop_entry;
mod fields;
mod fx;
mod hubs;
mod icons;
mod looks;
mod new_pull;
mod popups;
mod providers_view;
mod pulls_view;
mod settings_view;
mod shot;
mod sidebar;
mod skills_view;
mod snapshots;
mod tasks;
mod tune;
mod theme;
mod uifont;
mod update_view;
mod usage_view;
mod view;

/// The vendored winit receives dropped files on Wayland (see `vendor/winit`), so native
/// Wayland is the default. `POLARIS_X11=1` forces the window through XWayland on Wayland
/// sessions, for compositors without `wl_data_device_manager`; `POLARIS_WAYLAND=1` opts out.
fn prefer_x11_for_file_drops() {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty());
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    let want_x11 = std::env::var_os("POLARIS_X11").is_some();
    let want_wayland = std::env::var_os("POLARIS_WAYLAND").is_some();
    if should_force_x11(wayland, has_x11, want_x11, want_wayland) {
        // SAFETY: called first in main, before any other thread exists.
        unsafe {
            // Kept for `wl-paste`, which reads the clipboard for pasted files and images.
            if let Some(d) = std::env::var_os("WAYLAND_DISPLAY") {
                std::env::set_var("POLARIS_WAYLAND_DISPLAY", d);
            }
            std::env::remove_var("WAYLAND_DISPLAY");
        }
    }
}

fn should_force_x11(wayland: bool, has_x11: bool, want_x11: bool, want_wayland: bool) -> bool {
    wayland && has_x11 && want_x11 && !want_wayland
}

fn main() -> iced::Result {
    polaris_core::platform::repair_path();
    // A desktop shortcut runs this: capture and leave, without a window.
    if let Some(code) = snapshots::command_line(&std::env::args().skip(1).collect::<Vec<_>>()) {
        std::process::exit(code);
    }
    match polaris_core::instance::claim(std::env::args_os().nth(1).as_deref().map(std::path::Path::new)) {
        Ok(true) => {}
        Ok(false) => {
            println!("Polaris is already running: see its window.");
            return Ok(());
        }
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
    }
    prefer_x11_for_file_drops();
    desktop_entry::ensure();
    app::run()
}

#[cfg(test)]
mod tests {
    use super::should_force_x11;

    #[test]
    fn wayland_is_the_default() {
        assert!(!should_force_x11(true, true, false, false));
        assert!(!should_force_x11(true, true, false, true));
    }

    #[test]
    fn x11_is_forced_only_when_asked_and_available() {
        assert!(should_force_x11(true, true, true, false));
        assert!(!should_force_x11(true, true, true, true));
        assert!(!should_force_x11(true, false, true, false));
        assert!(!should_force_x11(false, true, true, false));
    }
}
