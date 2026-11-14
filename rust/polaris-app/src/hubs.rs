//! Workspace (documents), the Tools hub and the Skills list.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use polaris_core::model::Doc;
use iced::widget::{Column, button, column, container, row, space, text_editor, text_input};
use crate::uifont::{Wrapping, text};
use iced::{Alignment, Background, Border, Color, Length, Padding};

fn page<'a>(t: Tokens, title: &str, subtitle: &str, body: El<'a>) -> El<'a> {
    let head = column![text(title.to_owned()).size(t.s(20.0)), text(subtitle.to_owned()).size(t.s(13.0)).color(t.muted_foreground)].spacing(4);
    let col = column![head, body].spacing(22).padding(Padding { top: 32.0, right: 28.0, bottom: 40.0, left: 28.0 });
    smooth(t, container(container(col).max_width(900)).center_x(Length::Fill), key_of(&title), false)
}

fn tool_card<'a>(t: Tokens, ic: &'static str, title: &str, desc: &str, msg: Option<Msg>) -> El<'a> {
    let inner = row![
        container(icon(ic, t.s(18.0), t.primary_text)).padding(10).style(move |_| surface(t.primary_subtle, Color::TRANSPARENT, 10.0)),
        column![text(title.to_owned()).size(t.s(14.0)), text(desc.to_owned()).size(t.s(12.0)).color(t.muted_foreground)].spacing(3).width(Length::Fill),
        if msg.is_some() { icon("chevron-right", t.s(14.0), t.muted_foreground) } else { icon("x", 0.0, Color::TRANSPARENT) },
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    button(inner)
        .on_press_maybe(msg)
        .width(Length::Fill)
        .padding(16)
        .style(move |_, status| iced::widget::button::Style {
            background: Some(Background::Color(if matches!(status, iced::widget::button::Status::Hovered) { t.accent } else { t.card })),
            text_color: t.foreground,
            border: Border { color: crate::theme::edge(t.card, t.border), width: 1.0, radius: 14.0.into() },
            ..Default::default()
        })
        .into()
}

impl App {
    pub fn tools_page(&self, t: Tokens) -> El<'_> {
        let body = column![
            tool_card(t, "sparkle", "Skills", "Browse the SKILL.md files Claude Code, Codex and OpenCode can use.", Some(Msg::GoSkills)),
            tool_card(t, "archive", "Import", "Bring in every project and thread from the Electron app.", Some(Msg::ImportElectron)),
            tool_card(t, "gauge", "Usage", "Token and cost history. Not in the Rust build yet.", None),
            tool_card(t, "git-branch", "Pull requests", "Not in the Rust build yet.", None),
        ]
        .spacing(10);
        let notice: El<'_> = match &self.notice {
            Some(n) => text(n.clone()).size(t.s(12.0)).color(t.muted_foreground).into(),
            None => space().into(),
        };
        page(t, "Tools", "Things that help around your threads.", column![body, notice].spacing(12).into())
    }

    pub fn skills_page(&self, t: Tokens) -> El<'_> {
        let mut list = Column::new().spacing(8);
        if self.skills.is_empty() {
            list = list.push(text("No skills found in ~/.claude/skills, ~/.codex/skills or your projects.").size(t.s(13.0)).color(t.muted_foreground));
        }
        for s in &self.skills {
            list = list.push(
                container(
                    column![
                        row![text(&s.name).size(t.s(14.0)), space::horizontal(), text(s.path.parent().map(|p| p.display().to_string()).unwrap_or_default()).size(t.s(11.0)).color(t.muted_foreground)],
                        text(&s.description).size(t.s(12.0)).color(t.muted_foreground),
                    ]
                    .spacing(4),
                )
                .padding(14)
                .width(Length::Fill)
                .style(move |_| surface(t.card, t.border, 12.0)),
            );
        }
        let back = button(text("← Tools").size(t.s(12.0))).on_press(Msg::GoTools).padding([4, 10]).flat(None, t.accent, t.muted_foreground, 8.0);
        page(t, "Skills", "Skill folders found on this machine.", column![back, list].spacing(14).into())
    }

    pub fn workspace_page(&self, t: Tokens) -> El<'_> {
        let mut docs = Column::new().spacing(4);
        let mut sorted: Vec<&Doc> = self.store.state.docs.iter().collect();
        sorted.sort_by_key(|d| std::cmp::Reverse(d.updated_at));
        for d in sorted {
            let active = self.active_doc.as_deref() == Some(d.id.as_str());
            docs = docs.push(
                button(row![text(&d.title).size(t.s(13.0)).width(Length::Fill).wrapping(Wrapping::None), text(ago(d.updated_at)).size(t.s(11.0)).color(t.muted_foreground)])
                    .on_press(Msg::OpenDoc(d.id.clone()))
                    .width(Length::Fill)
                    .padding([7, 10])
                    .flat(active.then_some(t.accent), t.accent, t.foreground, 8.0),
            );
        }
        let new = button(row![icon("square-pen", t.s(13.0), t.primary_foreground), text("New document").size(t.s(12.0)).color(t.primary_foreground)].spacing(6).align_y(Alignment::Center))
            .on_press(Msg::NewDoc)
            .padding([7, 12])
            .style(move |_, status| iced::widget::button::Style {
                background: Some(Background::Color(if matches!(status, iced::widget::button::Status::Hovered) { t.primary_hover } else { t.primary })),
                text_color: t.primary_foreground,
                border: Border { radius: 10.0.into(), ..Default::default() },
                ..Default::default()
            });
        let left = container(column![new, docs].spacing(12)).width(240).padding(12);

        let editor: El<'_> = match self.active_doc.as_deref().and_then(|id| self.store.state.docs.iter().find(|d| d.id == id)) {
            Some(d) => column![
                row![
                    text_input("Title", &d.title).font(crate::uifont::current()).on_input(Msg::DocTitle).size(t.s(20.0)).padding(0).style(move |_, _| iced::widget::text_input::Style {
                        background: Background::Color(Color::TRANSPARENT),
                        border: Border::default(),
                        icon: t.muted_foreground,
                        placeholder: t.muted_foreground,
                        value: t.foreground,
                        selection: t.primary_subtle,
                    }),
                    button(icon("trash", t.s(15.0), t.muted_foreground)).on_press(Msg::DeleteDoc(d.id.clone())).padding(6).flat(None, t.error_surface, t.muted_foreground, 6.0),
                ]
                .align_y(Alignment::Center),
                text_editor(&self.doc_editor).font(crate::uifont::current())
                    .placeholder("Write here…")
                    .on_action(Msg::DocEditor)
                    .size(t.s(14.0))
                    .height(Length::Fill)
                    .style(move |_, _| text_editor::Style {
                        background: Background::Color(Color::TRANSPARENT),
                        border: Border::default(),
                        placeholder: t.muted_foreground,
                        value: t.foreground,
                        selection: t.primary_subtle,
                    }),
            ]
            .spacing(12)
            .into(),
            None => container(text("Create a document or pick one.").size(t.s(14.0)).color(t.muted_foreground)).center(Length::Fill).into(),
        };
        let right = container(editor).padding(Padding { top: 28.0, right: 32.0, bottom: 24.0, left: 24.0 }).width(Length::Fill).height(Length::Fill);
        row![
            container(left).height(Length::Fill).style(move |_| iced::widget::container::Style { border: Border { color: t.border, width: 1.0, radius: 0.0.into() }, ..Default::default() }),
            right
        ]
        .into()
    }
}
