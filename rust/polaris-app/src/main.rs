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
mod fx;
mod hubs;
mod icons;
mod looks;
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

/// winit 0.30 cannot receive dropped files on Wayland (only on X11), so on a
/// Wayland session the window runs through XWayland. `POLARIS_WAYLAND=1` keeps native Wayland.
fn prefer_x11_for_file_drops() {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_x11 = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    if wayland && has_x11 && std::env::var_os("POLARIS_WAYLAND").is_none() {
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

fn main() -> iced::Result {
    polaris_core::platform::repair_path();
    // A desktop shortcut runs this: capture and leave, without a window.
    if let Some(code) = snapshots::command_line(&std::env::args().skip(1).collect::<Vec<_>>()) {
        std::process::exit(code);
    }
    prefer_x11_for_file_drops();
    desktop_entry::ensure();
    app::run()
}
