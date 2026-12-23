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
        Section::General => "sliders-horizontal",
        Section::Appearance => "palette",
        Section::Keybindings => "keyboard",
        Section::SnapShots => "camera",
        Section::Providers => "bot",
        Section::AcpAgents => "plug",
        Section::Integrations => "blocks",
        Section::ScheduledTasks => "calendar-clock",
        Section::SourceControl => "git-branch",
        Section::Storage => "hard-drive",
        Section::Connections => "link",
        Section::Archive => "archive",
        Section::Updates => "download",
    }
}

/// Quiet days after which a thread settles.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Days(pub u32);

impl std::fmt::Display for Days {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            0 => f.write_str("Never"),
            1 => f.write_str("After 1 day"),
            n => write!(f, "After {n} days"),
        }
    }
}

impl App {
    pub fn settings_sidebar(&self, t: Tokens, current: Section) -> El<'_> {
        let st = self.settings();
        let ink = if st.sidebar_artwork && !st.calm { Color::WHITE } else { t.foreground };
        let head = iced::widget::mouse_area(
            container(row![crate::icons::sparkle(t.s(14.0), ink), text("Polaris").size(t.s(14.0)).color(ink)].spacing(6).align_y(Alignment::Center))
                .padding(Padding { top: 15.0, right: 14.0, bottom: 11.0, left: 16.0 })
                .width(Length::Fill),
        )
        .on_press(Msg::DragWindow);
        let mut nav = Column::new().spacing(2);
        for s in Section::ALL {
            let active = s == current;
            let ink = if active { t.foreground } else { t.muted_foreground };
            nav = nav.push(
                button(row![icon(section_icon(s), t.s(15.0), ink), text(s.label()).size(t.s(13.0)).color(ink)].spacing(10).align_y(Alignment::Center))
                    .on_press(Msg::GoSection(s))
                    .width(Length::Fill)
                    .padding([7, 10])
                    .flat(active.then_some(t.accent), t.accent, ink, 8.0),
            );
        }
        let body = column![container(smooth(t, nav, 3, false)).height(Length::Fill), crate::sidebar::back_button(t, Msg::CloseSettings)]
            .spacing(8)
            .padding(Padding { top: 8.0, right: 10.0, bottom: 10.0, left: 10.0 });
        crate::sidebar::sidebar_frame(self, t, head.into(), body.into())
    }

    pub fn settings_page(&self, t: Tokens, s: Section) -> El<'_> {
        let body: Column<'_, Msg> = match s {
            Section::Project => self.s_projects(t),
            Section::General => self.s_general(t),
            Section::Appearance => self.s_appearance(t),
            Section::Keybindings => self.s_keybindings(t),
            Section::Providers => self.s_providers(t),
            Section::AcpAgents => self.s_acp(t),
            Section::SourceControl => self.s_source_control(t),
            Section::Storage => self.s_storage(t),
            Section::Archive => self.s_archive(t),
            Section::Integrations => self.s_integrations(t),
            Section::ScheduledTasks => self.s_tasks(t),
            Section::SnapShots => self.s_snapshots(t),
            Section::Connections => self.s_connections(t),
            Section::Updates => self.s_updates(t),
        };
        let page = container(body.spacing(26)).padding(Padding { top: 22.0, right: 24.0, bottom: 40.0, left: 24.0 });
        smooth(t, container(container(page).max_width(896)).center_x(Length::Fill), key_of(&s.label()), false)
    }

    // -- sections -----------------------------------------------------------

    fn s_general(&self, t: Tokens) -> Column<'_, Msg> {
        let st = self.settings();
        let providers: Vec<ProviderKind> = ProviderKind::ALL.to_vec();
        let toggle = |label: &'static str, desc: &'static str, on: bool, f: Flag| setting_row(t, label, desc, sw(t, on, move |_| Msg::Toggle(f)));
        let days: Vec<Days> = [0, 1, 3, 7, 14, 30, 90].map(Days).to_vec();
        column![
            card(
                t,
                Some("New threads"),
                vec![
                    setting_row(
                        t,
                        "Agent",
                        "Used for new threads.",
                        row![provider_glyph(t, st.default_provider), ghost_pick(t, providers, Some(st.default_provider), Msg::SetDefaultProvider)].spacing(4).align_y(Alignment::Center).into(),
                    ),
                    toggle("Isolate new projects", "Run agents in a sandbox that can only write to the project folder.", st.isolate_new_projects, Flag::IsolateNew),
                ]
            ),
            card(
                t,
                Some("Organization"),
                vec![
                    setting_row(
                        t,
                        "Settle quiet threads",
                        "Threads with nothing new move under Settled in the sidebar. You can always settle, un-settle or snooze one by right-clicking it.",
                        ghost_pick(t, days, Some(Days(st.auto_settle_days)), |d: Days| Msg::SetAutoSettle(d.0)).into(),
                    ),
                    toggle("Open last thread on launch", "Otherwise the app opens on the dashboard.", st.open_last_thread, Flag::OpenLastThread),
                ]
            ),
            card(t, Some("Confirmations"), vec![toggle("Confirm before deleting a project", "Ask before removing a project and its threads.", st.confirm_delete, Flag::ConfirmDelete)]),
            card(t, Some("About"), vec![setting_row(t, "Polaris Rust", concat!("Version ", env!("CARGO_PKG_VERSION")), space().into())]),
        ]
    }

    /// The three color schemes, each drawn as a miniature of the app.
    fn schemes(&self, t: Tokens) -> El<'_> {
        let st = self.settings();
        let current = if st.follow_system { Scheme::System } else if self.dark { Scheme::Dark } else { Scheme::Light };
        let mut cards = iced::widget::Row::new().spacing(14);
        for (scheme, label) in [(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")] {
            let preview: El<'_> = match scheme {
                Scheme::Light => miniature(Tokens::themed(&st.theme, false)),
                Scheme::Dark => miniature(Tokens::themed(&st.theme, true)),
                Scheme::System => row![miniature(Tokens::themed(&st.theme, false)), miniature(Tokens::themed(&st.theme, true))].into(),
            };
            let on = scheme == current;
            cards = cards.push(
                button(column![preview, container(text(label).size(t.s(12.0)).color(if on { t.foreground } else { t.muted_foreground })).center_x(Length::Fill)].spacing(7))
                    .on_press(Msg::SetScheme(scheme))
                    .width(Length::FillPortion(1))
                    .padding(8)
                    .style(move |_, status| button::Style {
                        background: Some(Background::Color(if matches!(status, button::Status::Hovered) { t.accent } else { t.card })),
                        text_color: t.foreground,
                        border: Border { color: if on { t.primary } else { crate::theme::edge(t.card, t.input) }, width: if on { 1.5 } else { 1.0 }, radius: 14.0.into() },
                        ..Default::default()
                    }),
            );
        }
        titled(t, "Color scheme", cards.into())
    }

    /// The theme library: each card shows its light and dark colors.
    fn themes(&self, t: Tokens) -> El<'_> {
        let chosen = self.settings().theme.clone();
        let mut ids = vec![("polaris", "Polaris")];
        if self.looks.matugen.is_some() || chosen == crate::looks::MATUGEN_THEME_ID {
            ids.push((crate::looks::MATUGEN_THEME_ID, "Matugen (live)"));
        }
        ids.extend(crate::palettes::THEMES.iter().map(|p| (p.0, p.1)));
        ids.extend(self.store.state.themes.iter().map(|x| (x.id.as_str(), x.label.as_str())));
        let orb = |look: Tokens| -> El<'_> {
            let fill = iced::Gradient::Linear(iced::gradient::Linear::new(std::f32::consts::PI * 1.15).add_stop(0.05, look.primary_text).add_stop(0.75, look.background).add_stop(1.0, look.sidebar));
            container(space().width(52).height(52))
                .style(move |_| container::Style { background: Some(Background::Gradient(fill)), border: Border { color: Color::from_rgba(0.5, 0.5, 0.5, 0.35), width: 1.0, radius: 26.0.into() }, ..Default::default() })
                .into()
        };
        let mut grid = Column::new().spacing(10);
        for line in ids.chunks(3) {
            let mut r = iced::widget::Row::new().spacing(10);
            for (id, label) in line {
                let on = chosen == *id;
                let mark: El<'_> = if on { icon("circle-check", t.s(15.0), t.primary_text).into() } else { space().width(t.s(15.0)).into() };
                let body = column![
                    container(row![orb(self.theme_tokens(id, false)), orb(self.theme_tokens(id, true))].spacing(18)).center_x(Length::Fill),
                    row![text(*label).size(t.s(13.0)).width(Length::Fill), mark].align_y(Alignment::Center),
                ]
                .spacing(16);
                r = r.push(
                    button(body)
                        .on_press(Msg::SetTheme((*id).to_owned()))
                        .width(Length::FillPortion(1))
                        .padding(Padding { top: 18.0, right: 14.0, bottom: 12.0, left: 14.0 })
                        .style(move |_, status| button::Style {
                            background: Some(Background::Color(if matches!(status, button::Status::Hovered) { t.accent } else { t.card })),
                            text_color: t.foreground,
                            border: Border { color: if on { t.primary } else { crate::theme::edge(t.card, t.input) }, width: if on { 1.5 } else { 1.0 }, radius: 14.0.into() },
                            ..Default::default()
                        }),
                );
            }
            for _ in line.len()..3 {
                r = r.push(space().width(Length::FillPortion(1)));
            }
            grid = grid.push(r);
        }
        titled(t, "Themes", grid.into())
    }

    fn s_appearance(&self, t: Tokens) -> Column<'_, Msg> {
        let st = self.settings();
        let seg = |label: &'static str, _on: bool, msg: Msg| -> El<'_> { small_button(t, label, msg, false) };
        let pct = format!("{}%", (st.text_scale * 100.0).round());
        let stepper = row![seg("−", false, Msg::Scale(-0.05)), container(text(pct).size(t.s(12.0))).center_x(48), seg("+", false, Msg::Scale(0.05))]
            .spacing(6)
            .align_y(Alignment::Center);
        column![
            card(t, Some("Calm"), vec![setting_row(t, "Calm mode", "Less movement: no beams, orbs, art or hopping bots. Your theme and effects come back when you turn it off.", sw(t, st.calm, |_| Msg::Toggle(Flag::Calm)))]),
            self.s_mascot(t),
            self.schemes(t),
            self.themes(t),
            self.s_custom_themes(t),
            self.s_transparency(t),
            self.s_background(t),
            self.s_banner(t),
            self.s_orbs(t),
            card(
                t,
                Some("Interface"),
                vec![
                    setting_row(t, "Sidebar artwork", "The blueprint artwork behind “Polaris” at the top of the sidebar.", sw(t, st.sidebar_artwork, |_| Msg::Toggle(Flag::SidebarArtwork))),
                    setting_row(t, "Composer beam", "A moving border around the composer while the agent works.", sw(t, st.composer_beam, |_| Msg::Toggle(Flag::ComposerBeam))),
                    setting_row(t, "Idle beam", "A faint beam even when nothing is running.", sw(t, st.idle_beam, |_| Msg::Toggle(Flag::IdleBeam))),
                    setting_row(t, "Always show usage left", "The composer shows the percent of usage left in place of the usage button once under 20 %. On shows it all the time.", sw(t, st.usage_always_show, |_| Msg::Toggle(Flag::UsageAlways))),
                ]
            ),
            card(
                t,
                Some("Typography"),
                vec![
                    setting_row(t, "Text size", "Scales all text in the app.", stepper.into()),
                    self.font_row(t, &seg),
                    setting_row(t, "Font smoothing", "Draws text a little heavier, as macOS and the Electron app do, so it reads crisp instead of thin. Takes effect after a restart.", sw(t, st.font_smoothing, |_| Msg::Toggle(Flag::FontSmoothing))),
                ]
            ),
        ]
    }

    fn font_row(&self, t: Tokens, seg: &dyn Fn(&'static str, bool, Msg) -> El<'_>) -> El<'_> {
        let st = self.settings();
        let uploaded = st.custom_font.as_ref().map(|f| f.family.clone());
        let desc = match (&uploaded, &st.font_family) {
            (Some(f), _) => format!("{f} (uploaded). Changes show right away. Code has its own font below."),
            (None, Some(f)) => format!("{f}. Changes show right away. Code has its own font below."),
            _ => "Pick an installed font, or upload a .ttf or .otf file. Code has its own setting below.".into(),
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
        column![
            setting_row(t, "Interface font", &desc, ctl.into()),
            container(preview).padding(Padding { top: 0.0, right: 16.0, bottom: 12.0, left: 16.0 }),
            self.code_font_row(t),
        ]
        .into()
    }

    fn code_font_row(&self, t: Tokens) -> El<'_> {
        let st = self.settings();
        let desc = match &st.code_font_family {
            Some(f) => format!("{f}. Changes show right away."),
            None => "System monospace, unless you pick an installed family.".into(),
        };
        let mut options = vec![DEFAULT_FONT_LABEL.to_owned()];
        options.extend(self.font_families.iter().cloned());
        let selected = st.code_font_family.clone().unwrap_or_else(|| DEFAULT_FONT_LABEL.to_owned());
        let picker = ghost_pick(t, options, Some(selected), Msg::SetCodeFont).width(190);
        let preview = text("The quick brown fox jumps over the lazy dog. 0123456789")
            .size(t.s(13.0))
            .color(t.muted_foreground)
            .font(crate::uifont::code_font());
        column![
            setting_row(t, "Code font", &desc, picker.into()),
            container(preview).padding(Padding { top: 0.0, right: 16.0, bottom: 12.0, left: 16.0 }),
        ]
        .into()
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
                    "Shows \"Working with <model>\" and the Polaris star on your Discord profile. Needs the Discord desktop app; it connects by itself whenever Discord is running, and pauses claude-rpc's card while Polaris is open.",
                    sw(t, st.discord, |_| Msg::Toggle(Flag::Discord)),
                ),
                setting_row(
                    t,
                    "Show the project",
                    "The card says \"In <project>\" instead of \"In a project\", with a button to its GitHub repository when it has one. Anyone who can see your Discord profile sees the name.",
                    sw(t, st.discord_show_project, |_| Msg::Toggle(Flag::DiscordProject)),
                ),
                setting_row(
                    t,
                    "Show the thread too",
                    "The card says \"In <project> / <thread>\", with the thread's title.",
                    sw(t, st.discord_show_names, |_| Msg::Toggle(Flag::DiscordNames)),
                ),
            ]
        )]
    }

    fn s_projects(&self, t: Tokens) -> Column<'_, Msg> {
        let mut rows = vec![];
        for p in self.store.state.projects.iter().filter(|p| !p.hidden) {
            let id = p.id.clone();
            let ctl = row![
                text("Isolated").size(t.s(12.0)).color(t.muted_foreground),
                sw(t, p.isolated, move |on| Msg::Isolate(id.clone(), on)),
                small_button(t, "Hide", Msg::SetHidden(p.id.clone(), true), false),
                small_button(t, "Remove", Msg::DeleteProject(p.id.clone()), true),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            rows.push(setting_row(t, &p.name, &self.location(p), ctl.into()));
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
            rows.push(setting_row(t, &p.name, &self.location(p), ctl.into()));
        }
        if rows.is_empty() {
            rows.push(setting_row(t, "Nothing hidden", "Projects you hide from the sidebar show up here.", space().into()));
        }
        column![card(t, Some("Hidden projects"), rows)]
    }

    fn s_keybindings(&self, t: Tokens) -> Column<'_, Msg> {
        let k = |label: &'static str, keys: &'static str| setting_row(t, label, "", chip(t, keys, t.foreground, t.accent));
        column![card(
            t,
            None,
            vec![k("Send message", "Enter"), k("New line", "Shift + Enter"), k("Command palette", "Ctrl + K"), k("Project and thread menus", "Right click")]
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
                "Import",
                "Bring in projects and threads from other Polaris instances, T3 Code and OpenCode.",
                small_button(t, "Open", Msg::GoImport, false),
            )]
        )]
    }
}

/// The animated switch used by every toggle on these pages.
pub fn sw<'a>(t: Tokens, on: bool, f: impl Fn(bool) -> Msg + 'static) -> El<'a> {
    crate::anim::switch(on, f, t.primary, if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.14) } else { Color::from_rgb8(0xd4, 0xd4, 0xd8) }, Color::WHITE).into()
}

fn chip<'a>(t: Tokens, label: &str, fg: Color, bg: Color) -> El<'a> {
    container(text(label.to_owned()).size(t.s(11.0)).color(fg))
        .padding([3, 8])
        .style(move |_| surface(bg, Color::TRANSPARENT, 99.0))
        .into()
}

pub fn small_button<'a>(t: Tokens, label: &str, msg: Msg, danger: bool) -> El<'a> {
    let fg = if danger { t.error } else { t.foreground };
    button(text(label.to_owned()).size(t.s(12.0)).color(fg))
        .on_press(msg)
        .padding([5, 12])
        .flat(Some(t.accent), if danger { t.error_surface } else { t.border }, fg, 8.0)
        .into()
}

/// A small mock of the app in a theme's colors.
fn miniature<'a>(look: Tokens) -> El<'a> {
    let pill = |w: f32, h: f32, c: Color| -> El<'a> { container(space().width(w).height(h)).style(move |_| surface(c, Color::TRANSPARENT, h / 2.0)).into() };
    let faint = Color { a: 0.14, ..look.foreground };
    let side = container(column![pill(30.0, 7.0, faint), pill(30.0, 7.0, faint), pill(30.0, 7.0, faint)].spacing(6))
        .padding(7)
        .height(Length::Fill)
        .style(move |_| surface(look.sidebar, Color::TRANSPARENT, 0.0));
    let chat = column![
        row![space::horizontal(), pill(44.0, 11.0, faint)],
        pill(70.0, 6.0, faint),
        pill(52.0, 6.0, faint),
        space().height(Length::Fill),
        row![space::horizontal(), pill(12.0, 12.0, look.primary)],
    ]
    .spacing(7)
    .padding(8)
    .width(Length::Fill);
    container(row![side, chat])
        .width(Length::Fill)
        .height(96)
        .clip(true)
        .style(move |_| surface(look.background, Color { a: 0.12, ..look.foreground }, 8.0))
        .padding(1)
        .into()
}

fn titled<'a>(t: Tokens, title: &str, body: El<'a>) -> El<'a> {
    column![container(text(title.to_owned()).size(t.s(13.0)).color(t.muted_foreground)).padding([0, 16]), body].spacing(10).into()
}

/// A titled card holding rows separated by thin lines.
pub fn card<'a>(t: Tokens, title: Option<&str>, rows: Vec<El<'a>>) -> El<'a> {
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
        Some(title) => titled(t, title, boxed.into()),
        None => boxed.into(),
    }
}

pub fn setting_row<'a>(t: Tokens, label: &str, desc: &str, control: El<'a>) -> El<'a> {
    let mut left = column![text(label.to_owned()).size(t.s(13.5))].spacing(4).width(Length::Fill);
    if !desc.is_empty() {
        left = left.push(text(desc.to_owned()).size(t.s(12.0)).color(t.muted_foreground));
    }
    container(row![left, control].spacing(24).align_y(Alignment::Center)).padding([14, 16]).into()
}
