//! Drawing. Colors come from `Tokens` (copied from the web UI's CSS tokens).
//! Layout follows the Electron app: gradient sidebar header, thread cards,
//! centered chat column, floating composer card, floating project panel.

use crate::app::*;
use crate::beam::{Beam, Orb, Orbie};
use crate::fx::{self, Layer};
use crate::icons::icon;
use crate::theme::{Tokens, oklch};
use iced::widget::{
    Column, button, canvas, column, container, markdown, mouse_area, pick_list, row, space, stack, text,
    text_editor, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Font, Gradient, Length, Padding, Shadow, Theme, Vector};
use polaris_core::model::*;

pub const SIDEBAR_WIDTH: f32 = 270.0;
const CONTENT_WIDTH: f32 = 730.0;

pub type El<'a> = Element<'a, Msg>;

pub fn surface(bg: Color, border: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border { color: border, width: 1.0, radius: radius.into() },
        ..Default::default()
    }
}

pub fn flat_button(
    bg: Option<Color>,
    hover: Color,
    fg: Color,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: match (hovered, bg) {
                (true, _) => Some(Background::Color(hover)),
                (false, Some(b)) => Some(Background::Color(b)),
                _ => None,
            },
            text_color: fg,
            border: Border { radius: radius.into(), ..Default::default() },
            ..button::Style::default()
        }
    }
}

pub fn input_style(t: Tokens, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(t.sidebar_control),
        border: Border { color: if focused { t.primary } else { t.input }, width: 1.0, radius: 8.0.into() },
        icon: t.muted_foreground,
        placeholder: t.muted_foreground,
        value: t.foreground,
        selection: t.primary_subtle,
    }
}

pub fn ghost_pick<'a, T, L, V>(
    t: Tokens,
    options: L,
    selected: Option<V>,
    on: impl Fn(T) -> Msg + 'a,
) -> pick_list::PickList<'a, T, L, V, Msg>
where
    T: ToString + PartialEq + Clone + 'a,
    L: std::borrow::Borrow<[T]> + 'a,
    V: std::borrow::Borrow<T> + 'a,
{
    pick_list(options, selected, on)
        .text_size(t.s(13.0))
        .padding([5, 8])
        .style(move |_, status| pick_list::Style {
            text_color: t.foreground,
            placeholder_color: t.muted_foreground,
            handle_color: t.muted_foreground,
            background: Background::Color(if matches!(status, pick_list::Status::Hovered | pick_list::Status::Opened { .. }) {
                t.accent
            } else {
                Color::TRANSPARENT
            }),
            border: Border { radius: 8.0.into(), ..Default::default() },
        })
        .menu_style(move |_| iced::overlay::menu::Style {
            background: Background::Color(if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE }),
            border: Border { color: t.input, width: 1.0, radius: 10.0.into() },
            text_color: t.foreground,
            selected_text_color: t.foreground,
            selected_background: Background::Color(t.accent),
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.3), offset: Vector::new(0.0, 6.0), blur_radius: 18.0 },
        })
}

/// Eased wheel scrolling with a fading scrollbar (`anim::SmoothScroll`).
pub fn smooth<'a>(t: Tokens, content: impl Into<El<'a>>, key: u64, bottom: bool) -> El<'a> {
    crate::anim::smooth_scroll(content, key, bottom, Color { a: 0.5, ..t.muted_foreground })
}

pub fn key_of<K: std::hash::Hash>(k: &K) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}

pub fn ago(ts: u64) -> String {
    let d = now_secs().saturating_sub(ts);
    match d {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", d / 60),
        3600..=86399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

/// Small square avatar with the project's initial and a color from its name.
pub fn avatar<'a>(t: Tokens, name: &str, size: f32) -> El<'a> {
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let bg = oklch(if t.dark { 0.55 } else { 0.6 }, 0.12, hue as f32);
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    container(text(initial).size((size * 0.58).round()).color(Color::WHITE))
        .center_x(size)
        .center_y(size)
        .style(move |_| surface(bg, Color::TRANSPARENT, 5.0))
        .into()
}

/// Orbie, animated: hops while `working`, sleeps when `asleep`.
pub fn orbie<'a>(size: f32, working: bool, asleep: bool) -> El<'a> {
    canvas(Orbie { shape: 0, working, asleep, body: Color::from_rgb8(0xf0, 0x60, 0x7a) })
        .width(size)
        .height(size)
        .into()
}

/// A project's own bot: its shape and color come from the project name.
pub fn project_bot<'a>(t: Tokens, name: &str, size: f32, working: bool) -> El<'a> {
    let hue = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 360;
    let body = oklch(if t.dark { 0.62 } else { 0.66 }, 0.14, hue as f32);
    canvas(Orbie { shape: crate::beam::shape_for(name), working, asleep: false, body })
        .width(size)
        .height(size)
        .into()
}

fn provider_glyph<'a>(t: Tokens, p: ProviderKind) -> El<'a> {
    match p {
        ProviderKind::Claude => text("✳").size(t.s(13.0)).color(Color::from_rgb8(0xd9, 0x77, 0x57)).into(),
        ProviderKind::Codex => text("◎").size(t.s(13.0)).color(t.muted_foreground).into(),
    }
}

/// Thin invisible handles around the window so a borderless window can still be resized.
fn resize_edges<'a>() -> El<'a> {
    use iced::mouse::Interaction as I;
    use iced::window::Direction as D;
    let h = |dir: D, w: Length, hh: Length, i: I| -> El<'a> {
        mouse_area(space().width(w).height(hh)).on_press(Msg::ResizeEdge(dir)).interaction(i).into()
    };
    let e = 6.0;
    column![
        row![h(D::NorthWest, e.into(), e.into(), I::ResizingDiagonallyDown), h(D::North, Length::Fill, e.into(), I::ResizingVertically), h(D::NorthEast, e.into(), e.into(), I::ResizingDiagonallyUp)].height(e),
        row![h(D::West, e.into(), Length::Fill, I::ResizingHorizontally), space().width(Length::Fill), h(D::East, e.into(), Length::Fill, I::ResizingHorizontally)].height(Length::Fill),
        row![h(D::SouthWest, e.into(), e.into(), I::ResizingDiagonallyUp), h(D::South, Length::Fill, e.into(), I::ResizingVertically), h(D::SouthEast, e.into(), e.into(), I::ResizingDiagonallyDown)].height(e),
    ]
    .into()
}

impl App {
    pub fn view(&self) -> El<'_> {
        let t = self.tokens();
        let side = match self.page {
            Page::Chat | Page::Dashboard | Page::Workspace | Page::Tools | Page::Skills => self.sidebar(t),
            Page::Settings(s) => self.settings_sidebar(t, s),
        };
        let main = match self.page {
            Page::Dashboard => self.with_bar(t, "Home", self.dashboard_page(t)),
            Page::Workspace => self.with_bar(t, "Workspace", self.workspace_page(t)),
            Page::Tools => self.with_bar(t, "Tools", self.tools_page(t)),
            Page::Skills => self.with_bar(t, "Skills", self.skills_page(t)),
            Page::Chat => self.chat_pane(t),
            Page::Settings(s) => self.with_bar(t, "Settings", self.settings_page(t, s)),
        };
        let panel = move |bg: Color| {
            move |_: &Theme| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: t.border, width: 1.0, radius: 12.0.into() },
                text_color: Some(t.foreground),
                ..Default::default()
            }
        };
        let side_panel = container(side).width(SIDEBAR_WIDTH).height(Length::Fill).style(panel(t.sidebar));
        let main_panel = container(main).width(Length::Fill).height(Length::Fill).style(panel(t.background));
        let frame_bg = if t.dark { Color::from_rgb8(0x07, 0x07, 0x0a) } else { Color::from_rgb8(0xe9, 0xe9, 0xec) };
        let base = container(row![side_panel, main_panel].spacing(8))
            .padding(8)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(frame_bg)),
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: 14.0.into() },
                text_color: Some(t.foreground),
                ..Default::default()
            });
        let mut layers = stack![base];
        if let Some(menu) = &self.menu {
            layers = layers.push(self.menu_overlay(t, menu));
        }
        if let Some(a) = &self.add {
            layers = layers.push(self.add_project_overlay(t, a));
        }
        if let Some(pop) = &self.popup {
            layers = layers.push(self.popup_overlay(t, pop));
        }
        if let Some(d) = &self.diff {
            layers = layers.push(self.diff_overlay(t, d));
        }
        layers.push(resize_edges()).into()
    }

    /// The title bar: left content, right content and the window buttons. Drags the window.
    pub fn bar<'a>(&self, t: Tokens, left: El<'a>, right: El<'a>) -> El<'a> {
        let ctl = |name: &'static str, msg: Msg, close: bool| -> El<'a> {
            button(icon(name, t.s(13.0), t.muted_foreground))
                .on_press(msg)
                .padding([6, 9])
                .style(flat_button(None, if close { t.error_surface } else { t.accent }, t.muted_foreground, 6.0))
                .into()
        };
        let controls = row![ctl("minus", Msg::Minimize, false), ctl("square", Msg::ToggleMaximize, false), ctl("x", Msg::CloseWindow, true)].spacing(2);
        mouse_area(
            container(row![left, space::horizontal(), right, controls].spacing(8).align_y(Alignment::Center))
                .padding([8, 12])
                .width(Length::Fill),
        )
        .on_press(Msg::DragWindow)
        .on_double_click(Msg::ToggleMaximize)
        .into()
    }

    fn with_bar<'a>(&self, t: Tokens, title: &str, body: El<'a>) -> El<'a> {
        let left = text(title.to_owned()).size(t.s(13.0)).color(t.muted_foreground).into();
        column![self.bar(t, left, space().into()), body].into()
    }

    fn diff_overlay<'a>(&'a self, t: Tokens, diff: &'a str) -> El<'a> {
        let mut lines = Column::new().spacing(0);
        for l in diff.lines().take(4000) {
            let color = if l.starts_with('+') && !l.starts_with("+++") {
                t.success
            } else if l.starts_with('-') && !l.starts_with("---") {
                t.error
            } else if l.starts_with("@@") || l.starts_with("diff ") {
                t.primary_text
            } else {
                t.muted_foreground
            };
            lines = lines.push(text(l.to_owned()).size(t.s(12.0)).font(Font::MONOSPACE).color(color));
        }
        let card = container(
            column![
                row![text("Changes").size(t.s(14.0)), space::horizontal(), button(icon("x", t.s(14.0), t.muted_foreground)).on_press(Msg::CloseDiff).padding(6).style(flat_button(None, t.accent, t.muted_foreground, 6.0))]
                    .align_y(Alignment::Center),
                container(smooth(t, lines.padding(Padding { right: 12.0, ..Padding::ZERO }), 1, false)).height(Length::Fill),
            ]
            .spacing(10),
        )
        .padding(16)
        .max_width(980)
        .max_height(680)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.card)),
            border: Border { color: t.input, width: 1.0, radius: 14.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.4), offset: Vector::new(0.0, 12.0), blur_radius: 40.0 },
            ..Default::default()
        });
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill).style(move |_| surface(Color::from_rgba(0.0, 0.0, 0.0, 0.5), Color::TRANSPARENT, 0.0))).on_press(Msg::CloseDiff),
            container(crate::anim::reveal(card, t.card, 14.0)).center(Length::Fill).padding(40)
        ]
        .into()
    }

    // ---------------------------------------------------------------- sidebar

    fn sidebar(&self, t: Tokens) -> El<'_> {
        let glow = Gradient::Linear(
            iced::gradient::Linear::new(std::f32::consts::PI)
                .add_stop(0.0, Color { a: if t.dark { 0.35 } else { 0.18 }, ..t.primary_text })
                .add_stop(1.0, Color { a: 0.0, ..t.primary_text }),
        );
        let top = mouse_area(
            container(
                row![
                    icon("panel-left", t.s(15.0), t.muted_foreground),
                    row![icon("sparkle", t.s(11.0), t.foreground), text("Polaris").size(t.s(13.0))].spacing(5).align_y(Alignment::Center),
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .padding([14, 16])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Gradient(glow)),
                border: Border { radius: iced::border::top(12.0), ..Default::default() },
                ..Default::default()
            }),
        )
        .on_press(Msg::DragWindow);

        let tool = |name: &'static str, msg: Msg| -> El<'_> {
            button(icon(name, t.s(15.0), t.muted_foreground))
                .on_press(msg)
                .padding(5)
                .style(flat_button(None, t.accent, t.muted_foreground, 6.0))
                .into()
        };
        let new_thread = self
            .active_project_id()
            .map(Msg::NewThread)
            .unwrap_or(Msg::TogglePathInput);
        let search = row![
            icon("search", t.s(14.0), t.muted_foreground),
            text_input("Search", &self.search)
                .on_input(Msg::Search)
                .size(t.s(13.0))
                .padding(0)
                .style(move |_, _| text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: t.muted_foreground,
                    placeholder: t.foreground,
                    value: t.foreground,
                    selection: t.primary_subtle,
                })
                .width(Length::Fill),
            tool("folder", Msg::OpenAdd),
            tool("folder-plus", Msg::OpenAdd),
            tool("square-pen", new_thread),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0, 12]);

        let mut cards = Column::new().spacing(6).padding([0, 10]);
        if self.path_open {
            cards = cards.push(
                text_input("Project folder path, then Enter", &self.path_input)
                    .on_input(Msg::PathInput)
                    .on_submit(Msg::AddProject)
                    .size(t.s(13.0))
                    .padding(8)
                    .style(move |_, s| input_style(t, s)),
            );
        }
        let q = self.search.to_lowercase();
        let mut threads: Vec<&Thread> = self
            .store
            .state
            .threads
            .iter()
            .filter(|th| self.project(&th.project_id).is_some_and(|p| !p.hidden))
            .filter(|th| {
                q.is_empty()
                    || th.title.to_lowercase().contains(&q)
                    || self.project(&th.project_id).is_some_and(|p| p.name.to_lowercase().contains(&q))
            })
            .collect();
        threads.sort_by_key(|th| std::cmp::Reverse(th.updated_at));
        // One card per project (its latest thread); searching lists every match.
        let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for th in &self.store.state.threads {
            *count.entry(th.project_id.as_str()).or_default() += 1;
        }
        let mut seen = std::collections::HashSet::new();
        for th in threads {
            if q.is_empty() && !seen.insert(th.project_id.as_str()) {
                continue;
            }
            let n = if q.is_empty() { count.get(th.project_id.as_str()).copied().unwrap_or(1) } else { 1 };
            cards = cards.push(self.thread_card(t, th, n));
        }
        // Projects with no thread yet still need a row to reach their menu.
        for p in self.store.state.projects.iter().filter(|p| !p.hidden) {
            if !self.store.state.threads.iter().any(|th| th.project_id == p.id) && q.is_empty() {
                cards = cards.push(
                    mouse_area(
                        button(
                            row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground), space::horizontal(),
                                 text("New thread").size(t.s(11.0)).color(t.primary_text)]
                                .spacing(8)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::NewThread(p.id.clone()))
                        .width(Length::Fill)
                        .padding(10)
                        .style(flat_button(None, t.row_hover, t.foreground, 10.0)),
                    )
                    .on_right_press(Msg::OpenMenu(p.id.clone())),
                );
            }
        }

        let hidden_n = self.store.state.projects.iter().filter(|p| p.hidden).count();
        let mut bottom = Column::new().spacing(2);
        if hidden_n > 0 {
            bottom = bottom.push(
                button(
                    row![
                        text(format!("Hidden ({hidden_n})")).size(t.s(12.0)).color(t.muted_foreground),
                        space::horizontal(),
                        icon(if self.show_hidden { "chevron-down" } else { "chevron-right" }, t.s(13.0), t.muted_foreground),
                    ]
                    .align_y(Alignment::Center),
                )
                .on_press(Msg::ToggleHiddenSection)
                .width(Length::Fill)
                .padding([6, 14])
                .style(flat_button(None, t.row_hover, t.muted_foreground, 8.0)),
            );
            if self.show_hidden {
                let mut hl = Column::new().spacing(2).padding([0, 10]);
                for p in self.store.state.projects.iter().filter(|p| p.hidden) {
                    hl = hl.push(
                        mouse_area(
                            container(
                                row![avatar(t, &p.name, t.s(16.0)), text(&p.name).size(t.s(12.0)).color(t.muted_foreground)]
                                    .spacing(8)
                                    .align_y(Alignment::Center),
                            )
                            .padding([6, 10])
                            .width(Length::Fill),
                        )
                        .on_right_press(Msg::OpenMenu(p.id.clone())),
                    );
                }
                bottom = bottom.push(hl);
            }
        }
        if let Some(n) = &self.notice {
            bottom = bottom.push(container(text(n.clone()).size(t.s(11.0)).color(t.error)).padding([4, 14]));
        }
        let foot = |name: &'static str, msg: Msg| -> El<'_> {
            button(icon(name, t.s(15.0), t.muted_foreground)).on_press(msg).padding(6).style(flat_button(None, t.accent, t.muted_foreground, 6.0)).into()
        };
        let footer = row![
            foot("settings", Msg::OpenSettings),
            foot("home", Msg::GoHome),
            foot("file-diff", Msg::GoWorkspace),
            foot("wrench", Msg::GoTools),
            foot(if t.dark { "sun" } else { "moon" }, Msg::SetDark(!t.dark)),
            foot("panel-right", Msg::Toggle(Flag::RightPanel)),
        ]
        .spacing(4)
        .padding([6, 14]);

        let col = column![top, search, container(smooth(t, cards, 7, false)).height(Length::Fill), bottom, footer].spacing(10);
        col.into()
    }

    fn active_project_id(&self) -> Option<String> {
        self.active_thread
            .as_deref()
            .and_then(|id| self.thread(id))
            .map(|t| t.project_id.clone())
            .or_else(|| self.store.state.projects.iter().find(|p| !p.hidden).map(|p| p.id.clone()))
    }

    fn thread_card<'a>(&'a self, t: Tokens, th: &'a Thread, n: usize) -> El<'a> {
        let project = self.project(&th.project_id);
        let pname = project.map(|p| p.name.as_str()).unwrap_or("?");
        let active = self.active_thread.as_deref().and_then(|a| self.thread(a)).is_some_and(|a| a.project_id == th.project_id) && (n > 1 || self.active_thread.as_deref() == Some(th.id.as_str()));
        let busy = self.running.contains_key(&th.id);
        let mut branch = self.git.get(&th.project_id).and_then(|g| g.branch.clone()).unwrap_or_default();
        if n > 1 {
            branch = if branch.is_empty() { format!("{n} threads") } else { format!("{branch} · {n} threads") };
        }
        let card = column![
            row![
                project_bot(t, pname, t.s(18.0), busy && !self.settings().calm),
                text(pname).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill).wrapping(text::Wrapping::None),
                text(if busy { "●".to_owned() } else { ago(th.updated_at) }).size(t.s(11.0)).color(if busy { t.primary_text } else { t.muted_foreground }),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            text(&th.title).size(t.s(13.0)).color(t.foreground),
            row![
                text(branch).size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill).wrapping(text::Wrapping::None),
                provider_glyph(t, th.provider),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(6);
        let bg = active.then_some(t.accent);
        mouse_area(
            button(card)
                .on_press(Msg::SelectThread(th.id.clone()))
                .width(Length::Fill)
                .padding(Padding { top: 10.0, right: 12.0, bottom: 8.0, left: 12.0 })
                .style(move |theme, status| {
                    let mut s = flat_button(bg, t.row_hover, t.foreground, 12.0)(theme, status);
                    if active {
                        s.border = Border { color: t.border, width: 1.0, radius: 12.0.into() };
                    }
                    s
                }),
        )
        .on_right_press(Msg::OpenMenu(th.project_id.clone()))
        .into()
    }

    // ------------------------------------------------------------ context menu

    fn menu_overlay<'a>(&'a self, t: Tokens, menu: &'a ProjectMenu) -> El<'a> {
        let Some(p) = self.project(&menu.project_id) else { return space().into() };
        let id = p.id.clone();
        let item = |label: String, msg: Msg, danger: bool| -> El<'a> {
            let fg = if danger { t.error } else { t.foreground };
            button(text(label).size(t.s(13.0)).color(fg))
                .on_press(msg)
                .width(Length::Fill)
                .padding([6, 10])
                .style(flat_button(None, if danger { t.error_surface } else { t.accent }, fg, 6.0))
                .into()
        };
        let sep = || -> El<'a> {
            container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)).into()
        };
        let delete_msg = if self.settings().confirm_delete { Msg::MenuMode(Menu::ConfirmDelete) } else { Msg::DeleteProject(id.clone()) };

        let content: Column<'a, Msg> = match &menu.mode {
            Menu::Main => column![
                item("New thread".into(), Msg::NewThread(id.clone()), false),
                item("Rename…".into(), Msg::MenuMode(Menu::Rename(p.name.clone())), false),
                sep(),
                item(
                    if p.sandbox { "Turn isolation off".into() } else { "Turn isolation on".into() },
                    Msg::SetSandbox(id.clone(), !p.sandbox),
                    false,
                ),
                item("Copy path".into(), Msg::CopyPath(id.clone()), false),
                item("Open folder".into(), Msg::OpenFolder(id.clone()), false),
                sep(),
                item(if p.hidden { "Show".into() } else { "Hide".into() }, Msg::SetHidden(id.clone(), !p.hidden), false),
                item("Delete…".into(), delete_msg, true),
            ],
            Menu::ConfirmDelete => column![
                text(format!("Delete “{}”?", p.name)).size(t.s(13.0)),
                text("Removes the project and its threads from Polaris. Files on disk are not touched.")
                    .size(t.s(11.0))
                    .color(t.muted_foreground),
                item("Delete project".into(), Msg::DeleteProject(id.clone()), true),
                item("Cancel".into(), Msg::CloseMenu, false),
            ]
            .spacing(6)
            .padding([4, 8]),
            Menu::Rename(name) => column![
                text_input("Project name", name)
                    .on_input(Msg::RenameInput)
                    .on_submit(Msg::RenameSubmit)
                    .size(t.s(13.0))
                    .padding(6)
                    .style(move |_, s| input_style(t, s)),
                item("Save".into(), Msg::RenameSubmit, false),
            ]
            .spacing(6)
            .padding([4, 4]),
        };

        let veil = if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE };
        let popup = container(content.spacing(1).width(Length::Fixed(230.0))).padding(4).style(move |_| container::Style {
            background: Some(Background::Color(if t.dark { Color::from_rgb8(0x17, 0x17, 0x17) } else { Color::WHITE })),
            border: Border { color: if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.1) } else { t.border }, width: 1.0, radius: 10.0.into() },
            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.25), offset: Vector::new(0.0, 8.0), blur_radius: 24.0 },
            ..Default::default()
        });
        let placed = container(crate::anim::reveal(popup, veil, 10.0)).padding(Padding {
            top: menu.at.y.min((self.window.height - 330.0).max(0.0)),
            left: menu.at.x.min((self.window.width - 250.0).max(0.0)),
            right: 0.0,
            bottom: 0.0,
        });
        stack![
            mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Msg::CloseMenu).on_right_press(Msg::CloseMenu),
            placed
        ]
        .into()
    }

    // --------------------------------------------------------------- chat pane

    fn chat_pane(&self, t: Tokens) -> El<'_> {
        let Some(thread) = self.active_thread.as_deref().and_then(|id| self.thread(id)) else {
            let empty = column![
                row![icon("sparkle", t.s(20.0), t.primary_text), text("Polaris").size(t.s(24.0))].spacing(8).align_y(Alignment::Center),
                text("Choose a folder or pick a thread to start.").size(t.s(14.0)).color(t.muted_foreground),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            return container(empty).center(Length::Fill).into();
        };
        let project = self.project(&thread.project_id);
        let running = self.running.contains_key(&thread.id);
        let pname = project.map(|p| p.name.as_str()).unwrap_or("?");

        let left: El<'_> = row![
            project_bot(t, pname, t.s(20.0), running && !self.settings().calm),
            text(pname).size(t.s(13.0)).color(t.muted_foreground),
            text("/").size(t.s(13.0)).color(t.muted_foreground),
            text(&thread.title).size(t.s(13.0)).wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into();
        let right: El<'_> = row![
            button(icon("panel-right", t.s(15.0), t.muted_foreground))
                .on_press(Msg::Toggle(Flag::RightPanel))
                .padding(6)
                .style(flat_button(None, t.accent, t.muted_foreground, 6.0)),
            button(icon("trash", t.s(15.0), t.muted_foreground))
                .on_press(Msg::DeleteThread(thread.id.clone()))
                .padding(6)
                .style(flat_button(None, t.error_surface, t.muted_foreground, 6.0)),
        ]
        .into();
        let top = self.bar(t, left, right);

        let mut msgs = Column::new().spacing(16).width(Length::Fill);
        // The timeline only rebuilds when it changes, not on every animation frame.
        let last_len = thread
            .messages
            .last()
            .map(|m| match m {
                Message::User { text } | Message::Assistant { text } | Message::Thinking { text } | Message::Error { text } => text.len(),
                Message::Tool { output, .. } => output.as_ref().map_or(1, |o| o.len() + 2),
                Message::Changes { files } => files.len(),
                Message::Worked { secs } => *secs as usize,
            })
            .unwrap_or(0);
        let dep = (
            thread.id.clone(),
            thread.messages.len(),
            last_len,
            self.expanded.len(),
            t.dark,
            (t.scale * 100.0) as u32,
            self.limits.get(&thread.id).copied(),
        );
        let _ = dep;
        msgs = self.timeline(t, thread, msgs);
        if running && !self.settings().calm {
            let thinking = matches!(thread.messages.last(), Some(Message::Thinking { .. }));
            let tier = fx::tier_for(Some(thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL)));
            let ink = fx::look(tier, t.dark)
                .and_then(|l| if l.rainbow { Some(fx::hsl(300.0, 0.95, 0.62)) } else { l.palette.first().copied() })
                .unwrap_or(t.primary_text);
            msgs = msgs.push(
                row![
                    canvas(Orb { color: ink, thinking }).width(t.s(20.0)).height(t.s(20.0)),
                    text(if thinking { "Thinking" } else { "Working" }).size(t.s(13.0)).color(t.muted_foreground),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        if thread.messages.is_empty() {
            msgs = msgs.push(text("Ask anything. The agent works inside this project's folder.").size(t.s(14.0)).color(t.muted_foreground));
        }
        let feed = container(smooth(
            t,
            container(container(msgs.padding([20, 20])).max_width(CONTENT_WIDTH)).center_x(Length::Fill),
            key_of(&thread.id),
            true,
        ))
        .height(Length::Fill);

        let body = column![top, feed, self.composer(t, thread, project, running)];
        let mut layers = stack![container(body).width(Length::Fill).height(Length::Fill)];
        if self.settings().show_right_panel {
            if let Some(p) = project {
                layers = layers.push(
                    container(self.project_panel(t, p))
                        .align_right(Length::Fill)
                        .padding(Padding { top: 52.0, right: 16.0, bottom: 0.0, left: 0.0 }),
                );
            }
        }
        layers.into()
    }

    /// The floating card at the top right: project, branch and changes.
    fn project_panel<'a>(&'a self, t: Tokens, p: &'a Project) -> El<'a> {
        let rowi = |ic: &'static str, label: String, msg: Option<Msg>, extra: Option<El<'a>>| -> El<'a> {
            let mut r = row![icon(ic, t.s(14.0), t.muted_foreground), text(label).size(t.s(12.0)).width(Length::Fill)]
                .spacing(10)
                .align_y(Alignment::Center);
            if let Some(e) = extra {
                r = r.push(e);
            }
            button(r)
                .on_press_maybe(msg)
                .width(Length::Fill)
                .padding([6, 10])
                .style(flat_button(None, t.accent, t.foreground, 8.0))
                .into()
        };
        let sep = || -> El<'a> {
            container(space().height(1)).width(Length::Fill).style(move |_| surface(Color { a: 0.0, ..t.border }, Color::TRANSPARENT, 0.0)).into()
        };
        let mut col = column![
            rowi("folder", p.name.clone(), None, None),
            rowi("folder", "Open folder".into(), Some(Msg::OpenFolder(p.id.clone())), None),
        ]
        .spacing(2);
        if let Some(g) = self.git.get(&p.id) {
            col = col.push(sep());
            col = col.push(rowi("git-branch", g.branch.clone().unwrap_or_default(), None, None));
            let diff: El<'a> = row![
                text(format!("+{}", g.added)).size(t.s(10.0)).color(t.success),
                text(format!("-{}", g.removed)).size(t.s(10.0)).color(t.error)
            ]
            .spacing(4)
            .into();
            col = col.push(rowi("file-diff", format!("Changes · {}", g.files), None, Some(diff)));
        }
        container(col.width(Length::Fixed(220.0)))
            .padding(6)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.card)),
                border: Border { color: t.border, width: 1.0, radius: 16.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.2), offset: Vector::new(0.0, 6.0), blur_radius: 20.0 },
                ..Default::default()
            })
            .into()
    }

    /// The message list: older turns' tool calls fold under "Worked for …", file changes get a card.
    fn timeline<'a>(&'a self, t: Tokens, thread: &'a Thread, mut msgs: Column<'a, Msg>) -> Column<'a, Msg> {
        let cache = self.md.get(&thread.id);
        let n = thread.messages.len();
        let limit = self.limits.get(&thread.id).copied().unwrap_or(60);
        let start = n.saturating_sub(limit);
        if start > 0 {
            msgs = msgs.push(
                button(text(format!("Show {} earlier messages", start.min(60))).size(t.s(12.0)).color(t.muted_foreground))
                    .on_press(Msg::ShowEarlier(thread.id.clone()))
                    .padding([6, 12])
                    .style(flat_button(Some(t.accent), t.border, t.muted_foreground, 8.0)),
            );
        }
        let is_work = |m: &Message| matches!(m, Message::Tool { .. } | Message::Thinking { .. });
        let mut i = start;
        while i < n {
            let m = &thread.messages[i];
            if is_work(m) {
                let mut j = i;
                while j < n && is_work(&thread.messages[j]) {
                    j += 1;
                }
                // The turn's "Worked for" marker, if the turn has finished.
                let secs = thread.messages[j..]
                    .iter()
                    .take_while(|m| !matches!(m, Message::User { .. }))
                    .find_map(|m| if let Message::Worked { secs } = m { Some(*secs) } else { None });
                let open = secs.is_none() || self.expanded.contains(&(thread.id.clone(), i));
                if let Some(secs) = secs {
                    let label = if secs >= 60 { format!("Worked for {}m {}s", secs / 60, secs % 60) } else { format!("Worked for {secs}s") };
                    msgs = msgs.push(
                        button(
                            row![text(label).size(t.s(12.0)).color(t.muted_foreground), icon(if open { "chevron-down" } else { "chevron-right" }, t.s(12.0), t.muted_foreground)]
                                .spacing(4)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::ToggleWork(thread.id.clone(), i))
                        .padding([2, 0])
                        .style(flat_button(None, Color::TRANSPARENT, t.muted_foreground, 4.0)),
                    );
                }
                if open {
                    let mut group = Column::new().spacing(6);
                    for k in i..j {
                        group = group.push(self.message(t, &thread.id, &thread.messages[k], None));
                    }
                    msgs = msgs.push(group);
                }
                i = j;
                continue;
            }
            if !matches!(m, Message::Worked { .. }) {
                msgs = msgs.push(self.message(t, &thread.id, m, cache.and_then(|c| c.get(i)).and_then(|c| c.as_ref())));
            }
            i += 1;
        }
        msgs
    }

    fn message<'a>(&'a self, t: Tokens, thread_id: &str, m: &'a Message, md: Option<&'a markdown::Content>) -> El<'a> {
        match m {
            Message::Changes { files } => {
                let (a, r) = files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
                let head = row![
                    text(format!("{} changed file{}", files.len(), if files.len() == 1 { "" } else { "s" })).size(t.s(12.0)),
                    text(format!("+{a}")).size(t.s(12.0)).color(t.success),
                    text(format!("−{r}")).size(t.s(12.0)).color(t.error),
                    space::horizontal(),
                    button(row![icon("file-diff", t.s(12.0), t.muted_foreground), text("Open diff").size(t.s(12.0)).color(t.muted_foreground)].spacing(6).align_y(Alignment::Center))
                        .on_press(Msg::ShowDiff(thread_id.to_owned(), files.clone()))
                        .padding([3, 8])
                        .style(flat_button(None, t.accent, t.muted_foreground, 6.0)),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                let mut list = Column::new().spacing(2);
                for f in files.iter().take(10) {
                    list = list.push(
                        row![
                            icon("file-diff", t.s(12.0), t.muted_foreground),
                            text(f.path.clone()).size(t.s(12.0)).font(Font::MONOSPACE).color(t.muted_foreground).width(Length::Fill).wrapping(text::Wrapping::None),
                            text(format!("+{}", f.added)).size(t.s(11.0)).color(t.success),
                            text(format!("−{}", f.removed)).size(t.s(11.0)).color(t.error),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                }
                if files.len() > 10 {
                    list = list.push(text(format!("+{} more", files.len() - 10)).size(t.s(11.0)).color(t.muted_foreground));
                }
                return container(column![head, list].spacing(10))
                    .padding([12, 14])
                    .width(Length::Fill)
                    .style(move |_| surface(t.muted, t.border, 12.0))
                    .into();
            }
            Message::User { text: s } => row![
                space::horizontal(),
                container(text(s.as_str()).size(t.s(14.0)))
                    .padding([10, 14])
                    .max_width(520)
                    .style(move |_| surface(if t.dark { Color::from_rgb8(0x16, 0x16, 0x16) } else { t.accent }, t.border, 14.0)),
            ]
            .into(),
            Message::Assistant { text: s } => {
                let working = false;
                let body: El<'a> = match md {
                    Some(c) => markdown::view(
                        c.items(),
                        markdown::Settings::with_text_size(t.s(14.0), markdown::Style::from(&t.iced_theme())),
                    )
                    .map(Msg::LinkClicked),
                    None => text(s.as_str()).size(t.s(14.0)).into(),
                };
                column![
                    row![orbie(t.s(18.0), working, false), text("Orbie").size(t.s(12.0)).color(t.muted_foreground)].spacing(6).align_y(Alignment::Center),
                    body
                ]
                .spacing(6)
                .into()
            }
            Message::Thinking { text: s } => {
                let shown: String = s.chars().rev().take(240).collect::<Vec<_>>().into_iter().rev().collect();
                text(format!("Thinking · {}", shown.trim())).size(t.s(12.0)).color(t.muted_foreground).into()
            }
            Message::Tool { name, summary, output, is_error, .. } => {
                let status = match (output, is_error) {
                    (None, _) => text("…").size(t.s(12.0)).color(t.muted_foreground),
                    (Some(_), true) => text("failed").size(t.s(11.0)).color(t.error),
                    (Some(_), false) => text("✓").size(t.s(12.0)).color(t.primary_text),
                };
                container(
                    row![
                        text(name.as_str()).size(t.s(12.0)).font(Font::MONOSPACE),
                        text(summary.as_str()).size(t.s(12.0)).font(Font::MONOSPACE).color(t.muted_foreground).width(Length::Fill).wrapping(text::Wrapping::None),
                        status
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([7, 12])
                .width(Length::Fill)
                .style(move |_| surface(t.muted, t.border, 10.0))
                .into()
            }
            Message::Error { text: s } => container(text(s.as_str()).size(t.s(13.0)).color(t.error))
                .padding([10, 14])
                .width(Length::Fill)
                .style(move |_| surface(t.error_surface, Color::TRANSPARENT, 12.0))
                .into(),
            Message::Worked { secs } => {
                let label = if *secs >= 60 { format!("Worked for {}m {}s", secs / 60, secs % 60) } else { format!("Worked for {secs}s") };
                column![
                    container(space().height(1)).width(Length::Fill).style(move |_| surface(t.border, Color::TRANSPARENT, 0.0)),
                    row![text(label).size(t.s(12.0)).color(t.muted_foreground), icon("chevron-right", t.s(12.0), t.muted_foreground)]
                        .spacing(4)
                        .align_y(Alignment::Center),
                ]
                .spacing(8)
                .into()
            }
        }
    }

    fn composer<'a>(&'a self, t: Tokens, thread: &'a Thread, project: Option<&'a Project>, running: bool) -> El<'a> {
        let editor = text_editor(&self.editor)
            .placeholder("Ask anything, @tag files/folders, $use skills, or / for commands")
            .on_action(Msg::Editor)
            .height(iced::Length::Shrink)
            .min_height(48)
            .max_height(220)
            .size(t.s(14.0))
            .padding(2)
            .key_binding(|kp| {
                use iced::keyboard::{Key, key::Named};
                if matches!(kp.key, Key::Named(Named::Enter)) && !kp.modifiers.shift() && matches!(kp.status, text_editor::Status::Focused { .. }) {
                    return Some(text_editor::Binding::Custom(Msg::Send));
                }
                text_editor::Binding::from_key_press(kp)
            })
            .style(move |_, _| text_editor::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                placeholder: t.muted_foreground,
                value: t.foreground,
                selection: t.primary_subtle,
            });

        let model_pill = crate::popups::pill(
            t,
            crate::popups::provider_mark(t, thread.provider),
            polaris_core::catalog::model_name(thread.provider, thread.model.as_deref()),
            PopupKind::Model,
            false,
        );
        let level = thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL);
        let effort_pill = crate::popups::pill(
            t,
            icon("brain", t.s(14.0), t.muted_foreground).into(),
            polaris_core::catalog::level_label(level).to_owned(),
            PopupKind::Effort,
            false,
        );
        let access_pill = crate::popups::pill(
            t,
            icon(crate::popups::access_icon_name(thread.access), t.s(14.0), t.muted_foreground).into(),
            thread.access.label().to_owned(),
            PopupKind::Access,
            false,
        );
        let isolated = project.is_some_and(|p| p.sandbox);
        let isolation: El<'a> = button(
            row![
                icon("shield", t.s(13.0), if isolated { t.primary_text } else { t.muted_foreground }),
                text(if isolated { "Isolated" } else { "Not isolated" }).size(t.s(12.0)).color(if isolated { t.primary_text } else { t.muted_foreground }),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .on_press_maybe(project.map(|p| Msg::SetSandbox(p.id.clone(), !p.sandbox)))
        .padding([6, 10])
        .style(flat_button(isolated.then_some(t.primary_subtle), t.accent, t.foreground, 10.0))
        .into();

        let ready = !self.editor.text().trim().is_empty();
        let send: El<'a> = if running {
            button(icon("x", t.s(15.0), t.foreground))
                .on_press(Msg::Stop)
                .padding(9)
                .style(flat_button(Some(t.accent), t.border, t.foreground, 99.0))
                .into()
        } else {
            button(icon("arrow-up", t.s(16.0), t.primary_foreground))
                .on_press_maybe(ready.then_some(Msg::Send))
                .padding(9)
                .style(move |_, status| button::Style {
                    background: Some(Background::Color(match status {
                        button::Status::Disabled => t.primary_subtle,
                        button::Status::Hovered | button::Status::Pressed => t.primary_hover,
                        _ => t.primary,
                    })),
                    text_color: t.primary_foreground,
                    border: Border { radius: 99.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };

        let controls = row![
            model_pill,
            effort_pill,
            access_pill,
            isolation,
            space::horizontal(),
            icon("paperclip", t.s(15.0), t.muted_foreground),
            send,
        ]
        .spacing(2)
        .align_y(Alignment::Center);

        let mut card: El<'a> = container(column![editor, controls].spacing(10))
            .padding(14)
            .style(move |_| surface(t.card, t.input, 20.0))
            .into();
        let tier = fx::tier_for(Some(thread.effort.as_deref().unwrap_or(polaris_core::catalog::DEFAULT_LEVEL)));
        let st = self.settings();
        let look = match fx::resolve_layer(running && st.composer_beam, tier, st.calm) {
            Layer::Beam => fx::look(tier, t.dark),
            Layer::None if st.idle_beam && !st.calm && !running => Some(fx::idle_look(t.dark)),
            Layer::None => None,
        };
        if let Some(look) = look {
            let beam = canvas(Beam { look, radius: 20.0 }).width(Length::Fill).height(Length::Fill);
            card = stack![card, beam].into();
        }
        container(container(card).max_width(CONTENT_WIDTH))
            .center_x(Length::Fill)
            .padding(Padding { top: 8.0, right: 20.0, bottom: 20.0, left: 20.0 })
            .into()
    }
}
