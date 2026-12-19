//! The sidebar, after the Electron app's: header artwork, the inbox of threads
//! with a Settle button on hover, snoozed and settled sections, and the footer.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, mouse_area, row, space, stack, text_input};
use iced::{Alignment, Background, Border, Color, Length, Padding, Shadow, Vector};
use polaris_core::model::*;
use polaris_core::settle::{self, Place};
use polaris_core::model::now_secs;

/// The blueprint header, captured from the Electron app for every theme.
fn header_art(theme: &str, dark: bool) -> &'static [u8] {
    macro_rules! art {
        ($($name:literal),*) => {{
            const ALL: &[(&str, &[u8])] = &[$(($name, include_bytes!(concat!("../assets/header/", $name, ".webp")).as_slice())),*];
            ALL
        }};
    }
    let all = art!("polaris-dark", "polaris-light", "t3-chat-dark", "t3-chat-light", "grove-dark", "grove-light", "ocean-dark", "ocean-light", "ember-dark", "ember-light", "iris-dark", "iris-light");
    let want = format!("{theme}-{}", if dark { "dark" } else { "light" });
    all.iter().find(|(n, _)| *n == want).unwrap_or(&all[if dark { 0 } else { 1 }]).1
}

fn divider<'a>(t: Tokens) -> El<'a> {
    container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)).into()
}

impl App {
    pub fn sidebar(&self, t: Tokens) -> El<'_> {
        let st = self.settings();
        let art = st.sidebar_artwork && !st.calm;
        let ink = if art { Color::WHITE } else { t.foreground };
        let head = mouse_area(
            container(
                row![
                    button(icon("panel-left-close", t.s(16.0), ink)).padding(4).on_press(Msg::GoHome).flat(None, Color { a: 0.12, ..Color::WHITE }, ink, 6.0),
                    row![crate::icons::sparkle(t.s(14.0), ink), text("Polaris").size(t.s(14.0)).color(ink)].spacing(6).align_y(Alignment::Center),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .padding(Padding { top: 11.0, right: 14.0, bottom: 11.0, left: 12.0 })
            .width(Length::Fill),
        )
        .on_press(Msg::DragWindow);

        let tool = |name: &'static str, msg: Msg| -> El<'_> {
            button(icon(name, t.s(15.0), t.muted_foreground)).on_press(msg).padding(5).flat(None, t.accent, t.muted_foreground, 6.0).into()
        };
        let new_thread = self.active_project_id().map(Msg::NewThread).unwrap_or(Msg::TogglePathInput);
        let search = row![
            icon("search", t.s(15.0), t.muted_foreground),
            crate::fields::input("Search", &self.search, Msg::Search, |i| i
                .font(crate::uifont::current())
                .size(t.s(13.0))
                .padding(0)
                .style(move |_, _| text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: t.muted_foreground,
                    placeholder: t.muted_foreground,
                    value: t.foreground,
                    selection: t.primary_subtle,
                })
                .width(Length::Fill)),
            tool("folder", Msg::OpenAdd),
            tool("folder-plus", Msg::OpenAdd),
            tool("square-pen", new_thread),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        // A rounded field, like the composer and the cards.
        let field_bg = Color { a: (t.sidebar_control.a * 1.6).min(1.0), ..t.sidebar_control };
        let search = container(container(search).padding(Padding { top: 4.0, right: 4.0, bottom: 4.0, left: 11.0 }).style(move |_| container::Style {
            background: Some(Background::Color(field_bg)),
            border: Border { color: crate::theme::edge(field_bg, t.border), width: 1.0, radius: 12.0.into() },
            ..Default::default()
        }))
        .padding([0, 10]);

        let now = now_secs();
        let q = self.search.to_lowercase();
        let mut threads: Vec<&Thread> = self
            .store
            .state
            .threads
            .iter()
            // Agents added to a thread show as its tabs, not as threads of their own.
            .filter(|th| th.lead.is_none() && self.project(&th.project_id).is_some_and(|p| !p.hidden))
            .filter(|th| q.is_empty() || th.title.to_lowercase().contains(&q) || self.project(&th.project_id).is_some_and(|p| p.name.to_lowercase().contains(&q)))
            .collect();
        threads.sort_by_key(|th| std::cmp::Reverse(th.updated_at));
        let (mut inbox, mut snoozed, mut settled) = (vec![], vec![], vec![]);
        for th in threads {
            match self.place(th, now) {
                Place::Active => inbox.push(th),
                Place::Snoozed => snoozed.push(th),
                Place::Settled => settled.push(th),
            }
        }
        snoozed.sort_by_key(|th| th.snoozed_until);

        let mut cards = Column::new().spacing(5).padding([0, 10]);
        if self.path_open {
            cards = cards.push(
                crate::fields::input("Project folder path, then Enter", &self.path_input, Msg::PathInput, |i| {
                    i.font(crate::uifont::current()).on_submit(Msg::AddProject).size(t.s(13.0)).padding(8).style(move |_, s| input_style(t, s))
                }),
            );
        }
        for th in &inbox {
            cards = cards.push(self.thread_card(t, th));
        }
        // Projects with no thread yet still need a row to reach their menu.
        for p in self.store.state.projects.iter().filter(|p| !p.hidden && q.is_empty()) {
            if !self.store.state.threads.iter().any(|th| th.project_id == p.id) {
                cards = cards.push(
                    mouse_area(
                        button(
                            row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground), space::horizontal(), text("New thread").size(t.s(11.0)).color(t.primary_text)]
                                .spacing(8)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::NewThread(p.id.clone()))
                        .width(Length::Fill)
                        .padding(10)
                        .flat(None, t.row_hover, t.foreground, 10.0),
                    )
                    .on_right_press(Msg::OpenMenu(p.id.clone())),
                );
            }
        }
        // A search looks through everything.
        let searching = !q.is_empty();
        if self.show_snoozed || searching {
            for th in &snoozed {
                cards = cards.push(self.thread_line(t, th, Place::Snoozed, now));
            }
        }
        if self.show_settled || searching {
            for th in &settled {
                cards = cards.push(self.thread_line(t, th, Place::Settled, now));
            }
        }

        let section = |label: String, open: bool, msg: Msg| -> El<'_> {
            button(
                row![text(label).size(t.s(12.0)).color(t.muted_foreground), divider(t), icon(if open { "chevron-up" } else { "chevron-down" }, t.s(13.0), t.muted_foreground)]
                    .spacing(10)
                    .align_y(Alignment::Center),
            )
            .on_press(msg)
            .width(Length::Fill)
            .padding([6, 12])
            .flat(None, t.row_hover, t.muted_foreground, 12.0)
            .into()
        };
        let mut bottom = Column::new().spacing(1);
        let hidden: Vec<&Project> = self.store.state.projects.iter().filter(|p| p.hidden).collect();
        if !hidden.is_empty() {
            bottom = bottom.push(section(format!("Hidden ({})", hidden.len()), self.show_hidden, Msg::ToggleHiddenSection));
            if self.show_hidden {
                for p in hidden {
                    bottom = bottom.push(
                        mouse_area(container(row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground)].spacing(8).align_y(Alignment::Center)).padding([6, 18]).width(Length::Fill))
                            .on_right_press(Msg::OpenMenu(p.id.clone())),
                    );
                }
            }
        }
        if !snoozed.is_empty() {
            bottom = bottom.push(section(format!("Snoozed ({})", snoozed.len()), self.show_snoozed, Msg::ToggleSnoozed));
        }
        bottom = bottom.push(section(format!("Settled ({})", settled.len()), self.show_settled, Msg::ToggleSettled));
        if let Some(n) = &self.notice {
            // Import progress and results are news, not failures.
            let news = n.starts_with("Found") || n.starts_with("Importing");
            let ink = if news { t.muted_foreground } else { t.error };
            bottom = bottom.push(container(text(n.clone()).size(t.s(11.0)).color(ink)).padding([4, 16]));
        }

        let foot = |name: &'static str, msg: Msg, on: bool| -> El<'_> {
            button(icon(name, t.s(16.0), if on { t.foreground } else { t.muted_foreground })).on_press(msg).padding(8).flat(on.then_some(t.accent), t.accent, t.muted_foreground, 12.0)
        };
        // Tool pages swap the footer for a way back, as in the web app.
        let footer: El<'_> = if matches!(self.page, Page::Skills | Page::Usage | Page::Import | Page::PullRequests) {
            back_button(t, Msg::GoTools)
        } else {
            row![
                foot("settings", Msg::OpenSettings, false),
                foot("layout-dashboard", Msg::GoHome, self.page == Page::Dashboard),
                foot("notebook", Msg::GoWorkspace, self.page == Page::Workspace),
                foot("git-pull-request", Msg::GoPulls, false),
                foot("wrench", Msg::GoTools, self.page == Page::Tools),
                space::horizontal(),
                foot("refresh-cw", Msg::RefreshGit, false),
            ]
            .spacing(2)
            .align_y(Alignment::Center)
            .into()
        };

        // The footer sits in a rounded tray, like the cards above it.
        let tray_bg = Color { a: (t.sidebar_control.a * 1.3).min(1.0), ..t.sidebar_control };
        let footer = container(footer).padding(3).style(move |_| container::Style {
            background: Some(Background::Color(tray_bg)),
            border: Border { color: crate::theme::edge(tray_bg, t.border), width: 1.0, radius: 16.0.into() },
            ..Default::default()
        });
        let body = column![container(smooth(t, cards, 7, false)).height(Length::Fill), bottom, container(footer).padding(Padding { top: 0.0, right: 10.0, bottom: 10.0, left: 10.0 })].spacing(6);
        sidebar_frame(self, t, row![container(head).width(Length::Fill)].padding([0, 8]).align_y(Alignment::Center).into(), column![search, body].spacing(10).into())
    }

    /// The thread on screen, as the sidebar lists it (an added agent's lead).
    pub fn active_lead(&self) -> Option<&str> {
        self.active_thread.as_deref().map(|id| self.store.state.lead_of(id))
    }

    /// The agents of a thread as small marks, one per kind, with a count past one agent.
    fn crew_glyphs<'a>(&'a self, t: Tokens, crew: &[&'a Thread]) -> El<'a> {
        let mut kinds: Vec<ProviderKind> = vec![];
        for a in crew {
            if !kinds.contains(&a.provider) {
                kinds.push(a.provider);
            }
        }
        let mut r = iced::widget::Row::new().spacing(3).align_y(Alignment::Center);
        if crew.len() > 1 {
            r = r.push(text(format!("{}", crew.len())).size(t.s(10.0)).color(t.muted_foreground));
        }
        for k in kinds {
            r = r.push(provider_glyph(t, k));
        }
        r.into()
    }

    pub fn active_project_id(&self) -> Option<String> {
        self.active_thread
            .as_deref()
            .and_then(|id| self.thread(id))
            .map(|t| t.project_id.clone())
            .or_else(|| self.store.state.projects.iter().find(|p| !p.hidden).map(|p| p.id.clone()))
    }

    /// An inbox card: project and age (a Settle button under the pointer), title, branch and agent.
    fn thread_card<'a>(&'a self, t: Tokens, th: &'a Thread) -> El<'a> {
        let pname = self.project(&th.project_id).map(|p| p.name.as_str()).unwrap_or("?");
        let active = self.page == Page::Chat && self.active_lead() == Some(th.id.as_str());
        let crew = self.store.state.crew(&th.id);
        let busy = crew.iter().any(|a| self.running.contains_key(&a.id));
        let hovered = self.hover_thread.as_deref() == Some(th.id.as_str());
        let branch = th.worktree.as_ref().map(|w| w.branch.clone()).or_else(|| self.git.get(&th.project_id).and_then(|g| g.branch.clone())).unwrap_or_default();
        let corner: El<'a> = if hovered && !busy {
            button(row![icon("check", t.s(11.0), t.foreground), text("Settle").size(t.s(11.0))].spacing(4).align_y(Alignment::Center))
                .on_press(Msg::Settle(th.id.clone(), true))
                .padding([1, 6])
                .flat(Some(t.accent), t.primary_subtle, t.foreground, 6.0)
                .into()
        } else if busy {
            let n = crew.iter().filter(|a| self.running.contains_key(&a.id)).count();
            text(if n > 1 { format!("{n} working") } else { "Working".into() }).size(t.s(11.0)).color(t.primary_text).into()
        } else {
            text(ago(th.updated_at)).size(t.s(11.0)).color(t.muted_foreground).into()
        };
        let card = column![
            row![
                project_bot(t, pname, t.s(18.0), mood_for(busy, th.updated_at), busy && !self.settings().calm),
                text(pname).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
                container(corner).height(t.s(18.0)).center_y(t.s(18.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(ellipsize(&th.title, 31)).size(t.s(14.0)).color(t.foreground).wrapping(Wrapping::None),
            row![icon("git-branch", t.s(12.0), t.muted_foreground), space().width(5), text(branch).size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None), self.crew_glyphs(t, &crew)].align_y(Alignment::Center),
        ]
        .spacing(5);
        let btn = button(card)
            .on_press(Msg::SelectThread(th.id.clone()))
            .width(Length::Fill)
            .padding(Padding { top: 9.0, right: 11.0, bottom: 9.0, left: 11.0 })
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Pressed).then_some(Background::Color(Color { a: t.row_hover.a * 0.7, ..t.row_hover })),
                text_color: t.foreground,
                border: Border { radius: 9.0.into(), ..Default::default() },
                snap: false,
                ..button::Style::default()
            });
        let card = container(crate::anim::hover(btn, t.row_hover, 9.0).selected(active, t.accent, None)).style(move |_| container::Style {
            border: Border { color: if active { crate::theme::edge(t.sidebar, Color { a: 0.14, ..t.foreground }) } else { Color::TRANSPARENT }, width: 1.0, radius: 9.0.into() },
            ..Default::default()
        });
        mouse_area(card)
            .on_enter(Msg::Hover(th.id.clone()))
            .on_exit(Msg::Unhover(th.id.clone()))
            .on_right_press(Msg::OpenThreadMenu(th.id.clone()))
            .into()
    }

    /// A one-line row for a snoozed or settled thread.
    fn thread_line<'a>(&'a self, t: Tokens, th: &'a Thread, place: Place, now: u64) -> El<'a> {
        let pname = self.project(&th.project_id).map(|p| p.name.as_str()).unwrap_or("?");
        let hovered = self.hover_thread.as_deref() == Some(th.id.as_str());
        let snoozed = place == Place::Snoozed;
        let corner: El<'a> = if hovered {
            let (name, msg) = if snoozed { ("alarm-clock-off", Msg::Wake(th.id.clone())) } else { ("undo-2", Msg::Settle(th.id.clone(), false)) };
            button(icon(name, t.s(12.0), t.foreground)).on_press(msg).padding(3).flat(Some(t.accent), t.primary_subtle, t.foreground, 6.0).into()
        } else {
            let label = match (snoozed, th.snoozed_until) {
                (true, Some(until)) => settle::wake_label(until, now),
                _ => ago(th.updated_at),
            };
            text(label).size(t.s(11.0)).color(t.muted_foreground).into()
        };
        let line = row![
            container(project_bot(t, pname, t.s(14.0), mood_for(false, th.updated_at), false)),
            text(ellipsize(&th.title, 28)).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(Wrapping::None),
            container(corner).height(t.s(20.0)).center_y(t.s(20.0)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let active = self.page == Page::Chat && self.active_lead() == Some(th.id.as_str());
        let btn = button(line).on_press(Msg::SelectThread(th.id.clone())).width(Length::Fill).padding([4, 10]).flat(active.then_some(t.accent), t.row_hover, t.foreground, 8.0);
        mouse_area(btn)
            .on_enter(Msg::Hover(th.id.clone()))
            .on_exit(Msg::Unhover(th.id.clone()))
            .on_right_press(Msg::OpenThreadMenu(th.id.clone()))
            .into()
    }

    /// Right-click on a thread: settle, snooze, and the rest.
    pub fn thread_menu_overlay<'a>(&'a self, t: Tokens, menu: &'a ThreadMenu) -> El<'a> {
        let Some(th) = self.thread(&menu.thread_id) else { return space().into() };
        let id = th.id.clone();
        let now = now_secs();
        let place = self.place(th, now);
        let item = |name: &'static str, label: &'static str, note: String, msg: Msg, danger: bool| -> El<'a> {
            let fg = if danger { t.error } else { t.foreground };
            button(row![icon(name, t.s(14.0), if danger { t.error } else { t.muted_foreground }), text(label).size(t.s(13.0)).color(fg).width(Length::Fill), text(note).size(t.s(11.0)).color(t.muted_foreground)].spacing(9).align_y(Alignment::Center))
                .on_press(msg)
                .width(Length::Fill)
                .padding([6, 9])
                .flat(None, if danger { t.error_surface } else { t.accent }, fg, 6.0)
                .into()
        };
        let mut list = Column::new().spacing(1);
        list = list.push(match place {
            Place::Settled => item("undo-2", "Un-settle", String::new(), Msg::Settle(id.clone(), false), false),
            _ => item("check", "Settle", String::new(), Msg::Settle(id.clone(), true), false),
        });
        if place == Place::Snoozed {
            list = list.push(item("alarm-clock-off", "Wake now", String::new(), Msg::Wake(id.clone()), false));
        } else {
            list = list.push(item("alarm-clock", "Snooze", if menu.snoozing { "▴".into() } else { "▾".into() }, Msg::ThreadSnoozeList, false));
            if menu.snoozing {
                for p in settle::presets(now, self.utc_offset) {
                    list = list.push(item("clock", p.label, settle::when_label(p.until, now, self.utc_offset), Msg::Snooze(id.clone(), p.until), false));
                }
            }
        }
        list = list.push(divider(t));
        if !menu.snoozing && self.project(&th.project_id).is_some_and(|p| p.remote.is_none()) {
            list = list.push(item("terminal", "Open terminal", String::new(), Msg::Terminal(id.clone()), false));
            if self.store.state.movable_draft(&id) {
                list = list.push(item("git-branch", "Create worktree", String::new(), Msg::CreateWorktree(id.clone()), false));
            }
            if menu.restoring {
                list = list.push(item("undo-2", "Replace files and index?", String::new(), Msg::RestoreCheckpoint(id.clone()), true));
                list = list.push(item("check", "Cancel", String::new(), Msg::CloseThreadMenu, false));
            } else {
                list = list.push(item("check", "Save checkpoint", String::new(), Msg::SaveCheckpoint(id.clone()), false));
                list = list.push(item("undo-2", "Restore checkpoint…", String::new(), Msg::ConfirmRestore, false));
            }
        }
        list = list.push(item("square-pen", "New thread here", String::new(), Msg::NewThread(th.project_id.clone()), false));
        list = list.push(item("folder", "Project…", String::new(), Msg::ProjectMenuFromThread(th.project_id.clone()), false));
        list = list.push(item("trash", "Delete thread", String::new(), Msg::DeleteThread(id), true));

        let bg = popup_bg(t);
        let popup = container(list.width(Length::Fixed(250.0))).padding(4).style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border { color: crate::theme::edge(bg, t.input), width: 1.0, radius: 12.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.3), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
            ..Default::default()
        });
        let height = if menu.snoozing { 360.0 } else { 340.0 };
        let placed = container(crate::anim::reveal(crate::view::solid(popup), bg, 12.0)).padding(Padding {
            top: menu.at.y.min((self.window.height - height).max(0.0)),
            left: menu.at.x.min((self.window.width - 270.0).max(0.0)),
            right: 0.0,
            bottom: 0.0,
        });
        stack![mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::CloseThreadMenu).on_right_press(Msg::CloseThreadMenu), placed].into()
    }
}

pub fn back_button<'a>(t: Tokens, msg: Msg) -> El<'a> {
    button(row![icon("arrow-left", t.s(15.0), t.muted_foreground), text("Back").size(t.s(13.0)).color(t.muted_foreground)].spacing(9).align_y(Alignment::Center))
        .on_press(msg)
        .width(Length::Fill)
        .padding([8, 10])
        .flat(None, t.accent, t.muted_foreground, 8.0)
        .into()
}

/// How tall the banner is; the lower part fades into the sidebar.
const BANNER: f32 = 132.0;

/// Header over body, with the artwork behind the header and the search row.
pub fn sidebar_frame<'a>(app: &App, t: Tokens, head: El<'a>, body: El<'a>) -> El<'a> {
    let st = app.settings();
    let col = column![container(head).height(50), body].spacing(2);
    if !st.sidebar_artwork || st.calm {
        return col.into();
    }
    let source = match app.banner_path() {
        Some(path) => crate::cover::Source::File(path),
        None => crate::cover::Source::Bytes(header_art(&st.theme, t.dark)),
    };
    // Rounded in its pixels to follow the window's corner, 1 px inside its border.
    let picture = crate::cover::cover(source, BANNER, crate::cover::WINDOW_RADIUS - 1.0);
    if app.glass().is_some() {
        // No solid color to fade into: the picture itself thins out.
        return stack![col].push_under(column![picture.fading()].width(Length::Fill).height(Length::Fill)).into();
    }
    let picture: El<'a> = picture.into();
    // A long fade from the picture into the sidebar, so it has no hard edge.
    let bg = app.sidebar_bg(t);
    let fade = iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
        .add_stop(0.0, Color { a: 0.0, ..bg })
        .add_stop(0.35, Color { a: 0.15, ..bg })
        .add_stop(0.75, Color { a: 0.75, ..bg })
        .add_stop(1.0, bg);
    let veil = container(space()).width(Length::Fill).height(Length::Fixed(BANNER)).style(move |_| container::Style { background: Some(Background::Gradient(fade.into())), ..Default::default() });
    // The column is the base layer so it sets the size; the art sits under it.
    stack![col].push_under(column![stack![picture, veil]].width(Length::Fill).height(Length::Fill)).into()
}
