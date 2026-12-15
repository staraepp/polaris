//! The command palette (Ctrl+K): every page, projects and threads, by name.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, mouse_area, row, space, stack, text_input};
use iced::{Alignment, Length, Task};

pub const INPUT_ID: &str = "palette";
const ROWS: usize = 9;

#[derive(Debug, Clone)]
pub enum PaletteMsg {
    Toggle,
    Close,
    Query(String),
    Move(i32),
    Run,
    Pick(usize),
}

#[derive(Default)]
pub struct Palette {
    pub query: String,
    pub at: usize,
}

struct Command {
    icon: &'static str,
    label: String,
    hint: &'static str,
    msg: Msg,
}

impl App {
    fn commands(&self, query: &str) -> Vec<Command> {
        let c = |icon, label: String, hint, msg| Command { icon, label, hint, msg };
        let mut all = vec![
            c("layout-dashboard", "Home".into(), "Page", Msg::GoHome),
            c("git-pull-request", "Pull requests".into(), "Page", Msg::GoPulls),
            c("gauge", "Usage".into(), "Page", Msg::GoUsage),
            c("book-open", "Skills".into(), "Page", Msg::GoSkills),
            c("archive", "Import".into(), "Page", Msg::GoImport),
            c("notebook", "Workspace".into(), "Page", Msg::GoWorkspace),
            c("folder-plus", "Add project".into(), "Action", Msg::OpenAdd),
            c("monitor", "New computer thread".into(), "Action", Msg::NewComputerThread),
            c("palette", "Switch between light and dark".into(), "Action", Msg::SetScheme(if self.tokens().dark { Scheme::Light } else { Scheme::Dark })),
        ];
        all.extend(Section::ALL.map(|s| c("settings", format!("Settings: {}", s.label()), "Settings", Msg::GoSection(s))));
        let projects = self.store.state.projects.iter().filter(|p| !p.hidden);
        all.extend(projects.map(|p| c("square-pen", format!("New thread in {}", p.name), "Project", Msg::NewThread(p.id.clone()))));
        let mut threads: Vec<_> = self.store.state.threads.iter().filter(|th| th.lead.is_none() && self.project(&th.project_id).is_some_and(|p| !p.hidden)).collect();
        threads.sort_by_key(|th| std::cmp::Reverse(th.updated_at));
        all.extend(threads.into_iter().map(|th| c("message-square", th.title.clone(), "Thread", Msg::SelectThread(th.id.clone()))));
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_owned).collect();
        all.into_iter().filter(|c| words.iter().all(|w| c.label.to_lowercase().contains(w))).take(ROWS).collect()
    }

    pub fn palette_update(&mut self, msg: PaletteMsg) -> Task<Msg> {
        match msg {
            PaletteMsg::Toggle => {
                if self.palette.take().is_some() {
                    return Task::none();
                }
                self.palette = Some(Palette::default());
                if !self.store.state.settings.palette_opened {
                    self.store.state.settings.palette_opened = true;
                    self.persist();
                }
                return iced::widget::operation::focus(INPUT_ID);
            }
            PaletteMsg::Close => self.palette = None,
            PaletteMsg::Query(q) => self.palette = Some(Palette { query: q, at: 0 }),
            PaletteMsg::Move(by) => {
                let n = self.palette.as_ref().map(|p| self.commands(&p.query).len()).unwrap_or(0);
                if let Some(p) = &mut self.palette
                    && n > 0
                {
                    p.at = (p.at as i32 + by).rem_euclid(n as i32) as usize;
                }
            }
            PaletteMsg::Run => {
                let at = self.palette.as_ref().map(|p| p.at).unwrap_or(0);
                return self.palette_update(PaletteMsg::Pick(at));
            }
            PaletteMsg::Pick(i) => {
                let Some(p) = self.palette.take() else { return Task::none() };
                if let Some(c) = self.commands(&p.query).into_iter().nth(i) {
                    return Task::done(c.msg);
                }
            }
        }
        Task::none()
    }

    pub fn palette_overlay<'a>(&'a self, t: Tokens, p: &'a Palette) -> El<'a> {
        let input = text_input("Search commands, projects and threads", &p.query)
            .id(INPUT_ID)
            .font(crate::uifont::current())
            .on_input(|q| Msg::Palette(PaletteMsg::Query(q)))
            .on_submit(Msg::Palette(PaletteMsg::Run))
            .size(t.s(14.0))
            .padding([10, 12])
            .style(move |_, s| input_style(t, s));
        let mut list = Column::new().spacing(2);
        let found = self.commands(&p.query);
        if found.is_empty() {
            list = list.push(container(text("Nothing matches.").size(t.s(13.0)).color(t.muted_foreground)).padding(10));
        }
        for (i, c) in found.into_iter().enumerate() {
            let line = row![
                icon(c.icon, t.s(15.0), t.muted_foreground),
                text(ellipsize(&c.label, 62)).size(t.s(13.5)).width(Length::Fill).wrapping(Wrapping::None),
                text(c.hint).size(t.s(11.0)).color(t.muted_foreground),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            list = list.push(button(line).on_press(Msg::Palette(PaletteMsg::Pick(i))).width(Length::Fill).padding([8, 10]).flat((i == p.at).then_some(t.accent), t.accent, t.foreground, 8.0));
        }
        let card = container(column![input, list].spacing(8)).padding(10).width(560).style(move |_| surface(t.card, t.input, 14.0));
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill)).on_press(Msg::Palette(PaletteMsg::Close)),
            container(crate::anim::reveal(mouse_area(card).on_press(Msg::Nothing), t.card, 14.0).pop()).center_x(Length::Fill).padding(iced::Padding { top: 90.0, right: 0.0, bottom: 0.0, left: 0.0 })
        ]
        .into()
    }
}
