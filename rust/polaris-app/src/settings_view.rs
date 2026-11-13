//! Settings: a nav sidebar (same sections as the web app) and section cards.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space};
use crate::uifont::text;
use iced::{Alignment, Background, Border, Color, Length, Padding};
use polaris_core::model::*;

fn section_icon(s: Section) -> &'static str {
    match s {
        Section::Project => "folder",
        Section::General => "settings",
        Section::Appearance => "sun",
        Section::Keybindings => "keyboard",
        Section::SnapShots => "camera",
        Section::Providers => "sparkle",
        Section::Integrations => "plug",
        Section::ScheduledTasks => "clock",
        Section::SourceControl => "git-branch",
        Section::Storage => "database",
        Section::Connections => "globe",
        Section::Archive => "archive",
    }
}

impl App {
    pub fn settings_sidebar(&self, t: Tokens, current: Section) -> El<'_> {
        let back = button(
            row![icon("arrow-left", t.s(14.0), t.muted_foreground), text("Back").size(t.s(13.0))]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .on_press(Msg::CloseSettings)
        .width(Length::Fill)
        .padding([8, 12])
        .flat(None, t.accent, t.foreground, 8.0);

        let mut nav = Column::new().spacing(2);
        for s in Section::ALL {
            let active = s == current;
            nav = nav.push(
                button(
                    row![
                        icon(section_icon(s), t.s(14.0), if active { t.foreground } else { t.muted_foreground }),
                        text(s.label()).size(t.s(13.0))
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .on_press(Msg::GoSection(s))
                .width(Length::Fill)
                .padding([7, 12])
                .flat(active.then_some(t.accent), t.accent, t.foreground, 8.0),
            );
        }
        column![back, nav].spacing(12).padding(10).into()
    }

    pub fn settings_page(&self, t: Tokens, s: Section) -> El<'_> {
        let body: Column<'_, Msg> = match s {
            Section::Project => self.s_projects(t),
            Section::General => self.s_general(t),
            Section::Appearance => self.s_appearance(t),
            Section::Keybindings => self.s_keybindings(t),
            Section::Providers => self.s_providers(t),
            Section::SourceControl => self.s_source_control(t),
            Section::Storage => self.s_storage(t),
            Section::Archive => self.s_archive(t),
            Section::Integrations => self.s_integrations(t),
            Section::SnapShots | Section::ScheduledTasks | Section::Connections => column![card(
                t,
                None,
                vec![setting_row(
                    t,
                    "Not in the Rust build yet",
                    "This page exists in the Electron app. It has not been ported.",
                    space().into()
                )]
            )],
        };
        let page = column![text(s.label()).size(t.s(20.0)), body.spacing(22)].spacing(20).padding(Padding { top: 28.0, right: 24.0, bottom: 40.0, left: 24.0 });
        smooth(t, container(container(page).max_width(720)).center_x(Length::Fill), key_of(&s.label()), false)
    }

    // -- sections -----------------------------------------------------------

    fn s_general(&self, t: Tokens) -> Column<'_, Msg> {
        let st = self.settings();
        let providers: Vec<ProviderKind> = ProviderKind::ALL.to_vec();
        let toggle = |label: &'static str, desc: &'static str, on: bool, f: Flag| {
            setting_row(t, label, desc, sw(t, on, move |_| Msg::Toggle(f)))
        };
        column![
            card(
                t,
                Some("Projects & threads"),
                vec![
                    setting_row(
                        t,
                        "Default provider",
                        "Used for new threads.",
                        ghost_pick(t, providers, Some(st.default_provider), Msg::SetDefaultProvider).into(),
                    ),
                    setting_row(t, "Isolate new projects", "Run agents in a sandbox that can only write to the project folder.", coming_soon_chip(t)),
                    toggle("Open last thread on launch", "Otherwise the app opens empty.", st.open_last_thread, Flag::OpenLastThread),
                ]
            ),
            card(
                t,
                Some("Confirmations"),
                vec![toggle("Confirm before deleting a project", "Ask before removing a project and its threads.", st.confirm_delete, Flag::ConfirmDelete)]
            ),
            card(
                t,
                Some("About"),
                vec![setting_row(t, "Polaris (Rust)", concat!("Version ", env!("CARGO_PKG_VERSION")), space().into())]
            ),
        ]
    }

    fn s_appearance(&self, t: Tokens) -> Column<'_, Msg> {
        let seg = |label: &'static str, on: bool, msg: Msg| -> El<'_> {
            button(text(label).size(t.s(12.0)).color(if on { t.primary_foreground } else { t.foreground }))
                .on_press(msg)
                .padding([5, 14])
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(if on {
                        t.primary
                    } else if matches!(status, button::Status::Hovered) {
                        t.border
                    } else {
                        t.accent
                    })),
                    text_color: t.foreground,
                    border: Border { radius: 8.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let pct = format!("{}%", (self.settings().text_scale * 100.0).round());
        let stepper = row![
            seg("−", false, Msg::Scale(-0.05)),
            container(text(pct).size(t.s(12.0))).width(48).center_x(48),
            seg("+", false, Msg::Scale(0.05)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        column![
            card(
                t,
                Some("Colors & themes"),
                vec![setting_row(
                    t,
                    "Theme",
                    "Dark or light. The green brand color is the same in both.",
                    row![seg("Dark", t.dark, Msg::SetDark(true)), seg("Light", !t.dark, Msg::SetDark(false))].spacing(6).into(),
                )]
            ),
            card(
                t,
                Some("Effects"),
                vec![
                    setting_row(t, "Calm mode", "No beams, orbs or hopping bots.", sw(t, self.settings().calm, |_| Msg::Toggle(Flag::Calm))),
                    setting_row(t, "Composer beam", "A moving border around the composer while the agent works.", sw(t, self.settings().composer_beam, |_| Msg::Toggle(Flag::ComposerBeam))),
                    setting_row(t, "Idle beam", "A faint beam even when nothing is running.", sw(t, self.settings().idle_beam, |_| Msg::Toggle(Flag::IdleBeam))),
                    setting_row(t, "Always show usage left", "The composer shows the percent of usage left in place of the usage button once under 20 %. On shows it all the time.", sw(t, self.settings().usage_always_show, |_| Msg::Toggle(Flag::UsageAlways))),
                ]
            ),
            card(t, Some("Interface"), vec![setting_row(t, "Text size", "Scales all text in the app.", stepper.into())]),
            card(
                t,
                Some("Typography"),
                vec![self.font_row(t, &seg)]
            ),
        ]
    }

    fn font_row(&self, t: Tokens, seg: &dyn Fn(&'static str, bool, Msg) -> El<'_>) -> El<'_> {
        let st = self.settings();
        let uploaded = st.custom_font.as_ref().map(|f| f.family.clone());
        let desc = match (&uploaded, &st.font_family) {
            (Some(f), _) => format!("{f} (uploaded). Changes show right away. Code and file changes keep their monospace font."),
            (None, Some(f)) => format!("{f}. Changes show right away. Code and file changes keep their monospace font."),
            _ => "Pick an installed font, or upload a .ttf or .otf file. Code and file changes keep their monospace font.".into(),
        };
        let mut options = vec![DEFAULT_FONT_LABEL.to_owned()];
        options.extend(self.font_families.iter().cloned());
        // An uploaded family is not in fontconfig's list; show it as the current entry anyway.
        if let Some(u) = &uploaded {
            options.insert(1, u.clone());
        }
        let selected = uploaded.or_else(|| st.font_family.clone()).unwrap_or_else(|| DEFAULT_FONT_LABEL.to_owned());
        let picker = ghost_pick(t, options, Some(selected), Msg::SetFont).width(190);
        let mut ctl = row![picker, seg("Upload…", false, Msg::PickFont)].spacing(6).align_y(Alignment::Center);
        if st.custom_font.is_some() || st.font_family.is_some() {
            ctl = ctl.push(seg("Reset", false, Msg::ResetFont));
        }
        let preview = text("The quick brown fox jumps over the lazy dog. 0123456789").size(t.s(13.0)).color(t.muted_foreground);
        column![setting_row(t, "Interface font", &desc, ctl.into()), container(preview).padding(Padding { top: 0.0, right: 16.0, bottom: 12.0, left: 16.0 })].into()
    }

    fn s_integrations(&self, t: Tokens) -> Column<'_, Msg> {
        let st = self.settings();
        column![card(
            t,
            Some("Discord"),
            vec![
                setting_row(
                    t,
                    "Rich Presence",
                    "Shows on your Discord profile that you are using Polaris: status, model, tool, tokens, usage and cost. Needs the Discord desktop app; it connects by itself whenever Discord is running, and pauses claude-rpc's card while Polaris is open.",
                    sw(t, st.discord, |_| Msg::Toggle(Flag::Discord)),
                ),
                setting_row(
                    t,
                    "Show project and file names",
                    "Off keeps repo, project and file names, and the GitHub button, off the card.",
                    sw(t, st.discord_show_project, |_| Msg::Toggle(Flag::DiscordProject)),
                ),
            ]
        )]
    }

    fn s_projects(&self, t: Tokens) -> Column<'_, Msg> {
        let mut rows = vec![];
        for p in self.store.state.projects.iter().filter(|p| !p.hidden) {
            let ctl = row![
                small_button(t, "Hide", Msg::SetHidden(p.id.clone(), true), false),
                small_button(t, "Remove", Msg::DeleteProject(p.id.clone()), true),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            rows.push(setting_row(t, &p.name, &p.path.to_string_lossy(), ctl.into()));
        }
        if rows.is_empty() {
            rows.push(setting_row(t, "No projects", "Add one from the sidebar.", space().into()));
        }
        column![card(t, Some("Projects"), rows)]
    }

    fn s_archive(&self, t: Tokens) -> Column<'_, Msg> {
        let mut rows = vec![];
        for p in self.store.state.projects.iter().filter(|p| p.hidden) {
            let ctl = row![
                small_button(t, "Show", Msg::SetHidden(p.id.clone(), false), false),
                small_button(t, "Remove", Msg::DeleteProject(p.id.clone()), true),
            ]
            .spacing(8);
            rows.push(setting_row(t, &p.name, &p.path.to_string_lossy(), ctl.into()));
        }
        if rows.is_empty() {
            rows.push(setting_row(t, "Nothing hidden", "Projects you hide from the sidebar show up here.", space().into()));
        }
        column![card(t, Some("Hidden projects"), rows)]
    }

    fn s_providers(&self, t: Tokens) -> Column<'_, Msg> {
        let mut rows = vec![];
        for p in ProviderKind::ALL {
            let found = self.providers.iter().find(|(k, _)| *k == p).and_then(|(_, f)| f.as_ref());
            let (desc, chip) = match found {
                Some((path, v)) => (format!("{}  {v}", path.display()), chip(t, "Installed", t.primary_text, t.primary_subtle)),
                None => ("Not found on PATH.".to_owned(), chip(t, "Missing", t.warning, t.accent)),
            };
            rows.push(setting_row(t, p.label(), &desc, chip));
        }
        let bw = if self.bwrap { chip(t, "Available", t.primary_text, t.primary_subtle) } else { chip(t, "Missing", t.warning, t.accent) };
        column![
            card(t, Some("Agents"), rows),
            card(t, Some("Isolation"), vec![setting_row(t, "bubblewrap", "Isolated runs are coming soon. Until then agents use the access you pick in the composer.", row![bw, coming_soon_chip(t)].spacing(6).into())]),
        ]
    }

    fn s_keybindings(&self, t: Tokens) -> Column<'_, Msg> {
        let k = |label: &'static str, keys: &'static str| setting_row(t, label, "", chip(t, keys, t.foreground, t.accent));
        column![card(
            t,
            None,
            vec![k("Send message", "Enter"), k("New line", "Shift + Enter"), k("Project menu", "Right click")]
        )]
    }

    fn s_source_control(&self, t: Tokens) -> Column<'_, Msg> {
        column![card(
            t,
            None,
            vec![setting_row(
                t,
                "Project panel",
                "Shows branch and uncommitted changes (from the local git CLI) at the top right of a thread.",
                sw(t, self.settings().show_right_panel, |_| Msg::Toggle(Flag::RightPanel)),
            )]
        )]
    }

    fn s_storage(&self, t: Tokens) -> Column<'_, Msg> {
        let dir = polaris_core::store::home_dir();
        let file = dir.join("rust-state.json");
        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        column![card(
            t,
            None,
            vec![setting_row(
                t,
                "Data folder",
                &format!("{}  ·  state {} KB", dir.display(), size / 1024),
                small_button(t, "Open", Msg::OpenPath(dir), false),
            ),
            setting_row(
                t,
                "Import all projects from Polaris (Electron)",
                "Finds every project in ~/.polaris/userdata and copies it with its threads. Read-only; running it again only adds what is new.",
                small_button(t, "Import", Msg::ImportElectron, false),
            )]
        )]
    }
}

/// The animated switch used by every toggle on these pages.
fn sw<'a>(t: Tokens, on: bool, f: impl Fn(bool) -> Msg + 'static) -> El<'a> {
    crate::anim::switch(on, f, t.primary, if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.14) } else { Color::from_rgb8(0xd4, 0xd4, 0xd8) }, Color::WHITE).into()
}

fn coming_soon_chip<'a>(t: Tokens) -> El<'a> {
    button(text("Coming soon").size(t.s(11.0)).color(t.muted_foreground))
        .on_press(Msg::ComingSoon("Isolated runs".into()))
        .padding([3, 9])
        .flat(Some(t.accent), t.border, t.muted_foreground, 99.0)
}

fn chip<'a>(t: Tokens, label: &str, fg: Color, bg: Color) -> El<'a> {
    container(text(label.to_owned()).size(t.s(11.0)).color(fg))
        .padding([3, 8])
        .style(move |_| surface(bg, Color::TRANSPARENT, 99.0))
        .into()
}

fn small_button<'a>(t: Tokens, label: &str, msg: Msg, danger: bool) -> El<'a> {
    let fg = if danger { t.error } else { t.foreground };
    button(text(label.to_owned()).size(t.s(12.0)).color(fg))
        .on_press(msg)
        .padding([5, 12])
        .flat(Some(t.accent), if danger { t.error_surface } else { t.border }, fg, 8.0)
        .into()
}

/// A titled card holding rows separated by thin lines.
fn card<'a>(t: Tokens, title: Option<&str>, rows: Vec<El<'a>>) -> El<'a> {
    let mut inner = Column::new();
    let n = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        inner = inner.push(r);
        if i + 1 < n {
            inner = inner.push(container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)));
        }
    }
    let boxed = container(inner).width(Length::Fill).style(move |_| surface(t.card, t.border, 14.0));
    match title {
        Some(title) => column![text(title.to_owned()).size(t.s(12.0)).color(t.muted_foreground), boxed].spacing(8).into(),
        None => boxed.into(),
    }
}

fn setting_row<'a>(t: Tokens, label: &str, desc: &str, control: El<'a>) -> El<'a> {
    let mut left = column![text(label.to_owned()).size(t.s(13.0))].spacing(3).width(Length::Fill);
    if !desc.is_empty() {
        left = left.push(text(desc.to_owned()).size(t.s(12.0)).color(t.muted_foreground));
    }
    container(row![left, control].spacing(16).align_y(Alignment::Center)).padding([12, 16]).into()
}
