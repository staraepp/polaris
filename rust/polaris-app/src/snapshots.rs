//! SnapShots: the settings page, the composer's camera button, the
//! `--snapshot` command a desktop shortcut runs, and picking captures up.

use crate::app::*;
use crate::settings_view::{card, setting_row, small_button, sw};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, column, container, row};
use iced::{Alignment, Length, Task};
use polaris_core::snapshot::{self, Mode};
use polaris_core::store::{Store, home_dir};
use std::time::Duration;

/// Captures older than this are thrown away instead of attached.
const KEEP: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub enum SnapMsg {
    Enable(bool),
    Sound(bool),
    Take(Mode),
    Taken(Result<(), String>),
    /// Looks for captures made by the shortcut.
    Poll,
}

/// `polaris --snapshot [window|region|screen]`: capture, leave it for the
/// running app, exit. Returns `None` when the arguments ask for something else.
pub fn command_line(args: &[String]) -> Option<i32> {
    let at = args.iter().position(|a| a == "--snapshot")?;
    let run = || -> anyhow::Result<()> {
        let mode = match args.get(at + 1) {
            Some(m) => Mode::parse(m).ok_or_else(|| anyhow::anyhow!("Use --snapshot window, region or screen."))?,
            None => Mode::Window,
        };
        let state = Store::open_default()?.state;
        anyhow::ensure!(state.settings.snapshots, "SnapShots are off. Turn them on in Polaris under Settings, SnapShots.");
        snapshot::capture(&home_dir(), mode)?;
        if state.settings.snapshot_sound {
            snapshot::play_sound();
        }
        Ok(())
    };
    Some(match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e:#}");
            // A shortcut has no terminal: say it on screen too, if we can.
            polaris_core::platform::cmd("notify-send").args(["Polaris SnapShots", &format!("{e:#}")]).status().ok();
            1
        }
    })
}

/// The command to bind to a key.
fn bind_command(mode: Mode) -> String {
    let exe = polaris_core::platform::this_program().map(|p| p.display().to_string()).unwrap_or_else(|| "polaris-rust".into());
    let exe = if exe.contains(' ') { format!("\"{exe}\"") } else { exe };
    format!("{exe} --snapshot {}", mode.name())
}

fn bind_help() -> &'static str {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
    if cfg!(target_os = "macos") {
        "In the Shortcuts app, make a shortcut with Run Shell Script and give it a key."
    } else if cfg!(windows) {
        "Make a Windows shortcut to this command and set its Shortcut key in Properties."
    } else if desktop.contains("hyprland") {
        "Add it to your Hyprland keybinds as an exec bind."
    } else if desktop.contains("kde") {
        "In System Settings, Keyboard, Shortcuts, add a new command and give it a key."
    } else if desktop.contains("gnome") {
        "In Settings, Keyboard, View and Customize Shortcuts, add a custom shortcut."
    } else {
        "Bind it to a key in your desktop's keyboard settings."
    }
}

impl App {
    pub fn snap_update(&mut self, msg: SnapMsg) -> Task<Msg> {
        match msg {
            SnapMsg::Enable(on) => {
                self.store.state.settings.snapshots = on;
                self.persist();
            }
            SnapMsg::Sound(on) => {
                self.store.state.settings.snapshot_sound = on;
                self.persist();
            }
            SnapMsg::Take(mode) => {
                let sound = self.settings().snapshot_sound;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            snapshot::capture(&home_dir(), mode).map_err(|e| format!("{e:#}"))?;
                            if sound {
                                snapshot::play_sound();
                            }
                            Ok(())
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Msg::Snap(SnapMsg::Taken(r)),
                );
            }
            SnapMsg::Taken(Ok(())) => return self.snap_update(SnapMsg::Poll),
            SnapMsg::Taken(Err(e)) => self.notice = Some(e),
            SnapMsg::Poll => {
                let found = snapshot::waiting(&home_dir(), KEEP);
                if found.is_empty() {
                    return Task::none();
                }
                if self.page != Page::Chat || self.active_thread.is_none() {
                    self.notice = Some("A SnapShot is waiting. Open a thread to attach it.".into());
                    return Task::none();
                }
                for path in found {
                    match polaris_core::attachment::import(&path) {
                        Ok(a) => self.attachments.push(a),
                        Err(e) => self.notice = Some(format!("{e:#}")),
                    }
                    std::fs::remove_file(path).ok();
                }
            }
        }
        Task::none()
    }

    pub fn s_snapshots(&self, t: Tokens) -> Column<'_, Msg> {
        let st = self.settings();
        let tool = snapshot::detect();
        let status = match tool {
            Some(tool) => format!("Capturing with {}.", tool.label()),
            None => "No screenshot tool found. Install grim and slurp, Spectacle or GNOME Screenshot.".into(),
        };
        let mut rows: Vec<El<'_>> = vec![setting_row(
            t,
            "SnapShots",
            &format!("Capture a window or part of the screen and attach it to the open thread. {status}"),
            sw(t, st.snapshots, |on| Msg::Snap(SnapMsg::Enable(on))),
        )];
        if st.snapshots {
            rows.push(setting_row(t, "Capture sound", "A camera click when a capture is taken.", sw(t, st.snapshot_sound, |on| Msg::Snap(SnapMsg::Sound(on)))));
        }
        let mut page = column![card(t, None, rows)];
        if st.snapshots
            && let Some(tool) = tool
        {
            let commands = tool.modes().iter().map(|mode| {
                let command = bind_command(*mode);
                let label = match mode {
                    Mode::Window => "Active window",
                    Mode::Region => "Part of the screen",
                    Mode::Screen => "Whole screen",
                };
                let copy = small_button(t, "Copy", Msg::CopyText(command.clone()), false);
                container(
                    row![column![text(label).size(t.s(13.5)), text(command).size(t.s(11.5)).font(crate::uifont::code_font()).color(t.muted_foreground)].spacing(4).width(Length::Fill), copy]
                        .spacing(12)
                        .align_y(Alignment::Center),
                )
                .padding([14, 16])
                .into()
            });
            let mut rows: Vec<El<'_>> = vec![
                container(text(format!("Polaris does not take over keys on its own. {} Captures go to the thread that is open.", bind_help())).size(t.s(12.0)).color(t.muted_foreground))
                    .padding([14, 16])
                    .into(),
            ];
            rows.extend(commands);
            page = page.push(card(t, Some("Shortcut"), rows));
        }
        page
    }
}
