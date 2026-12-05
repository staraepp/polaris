//! Tools → Skills: the list by where each skill lives, and a reader beside it,
//! after the Electron app's skill studio. Polaris's own templates come last.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::{Column, button, column, container, markdown, row, space, text_input};
use iced::{Alignment, Background, Border, Color, Length, Padding};
use polaris_core::skills::Skill;
use std::path::{Path, PathBuf};

const TEMPLATES: [(&str, &str); 4] = [
    ("frontend-design-review.md", include_str!("../assets/skills/frontend-design-review.md")),
    ("accessible-components.md", include_str!("../assets/skills/accessible-components.md")),
    ("motion-polish.md", include_str!("../assets/skills/motion-polish.md")),
    ("ui-states.md", include_str!("../assets/skills/ui-states.md")),
];
const TEMPLATE_ROOT: &str = "polaris-template:";

fn templates() -> Vec<Skill> {
    TEMPLATES
        .iter()
        .filter_map(|(file, body)| {
            let (name, description) = polaris_core::skills::parse_frontmatter(body)?;
            Some(Skill { name, description, path: PathBuf::from(format!("{TEMPLATE_ROOT}{file}")) })
        })
        .collect()
}

/// Which list a skill belongs in.
fn group(path: &Path, home: &Path) -> &'static str {
    let p = path.to_string_lossy();
    if p.starts_with(TEMPLATE_ROOT) {
        "TEMPLATES FROM POLARIS"
    } else if path.starts_with(home.join(".claude")) {
        "CLAUDE CODE"
    } else if path.starts_with(home.join(".agents")) {
        "PERSONAL"
    } else if path.starts_with(home.join(".codex")) {
        "CODEX"
    } else if path.starts_with(home.join(".config/opencode")) {
        "OPENCODE"
    } else {
        "REPOSITORY"
    }
}

/// The text of a skill and its body without the frontmatter.
fn read(path: &Path) -> String {
    let p = path.to_string_lossy();
    match p.strip_prefix(TEMPLATE_ROOT) {
        Some(file) => TEMPLATES.iter().find(|(f, _)| *f == file).map(|(_, b)| (*b).to_owned()).unwrap_or_default(),
        None => std::fs::read_to_string(path).unwrap_or_else(|e| format!("Could not read this skill: {e}")),
    }
}

fn body_of(source: &str) -> &str {
    match source.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")) {
        Some((_, body)) => body.trim_start(),
        None => source,
    }
}

/// The skill being read.
pub struct Reading {
    pub skill: Skill,
    pub source: String,
    pub preview: markdown::Content,
}

impl Reading {
    pub fn open(skill: Skill) -> Reading {
        let source = read(&skill.path);
        let preview = markdown::Content::parse(body_of(&source));
        Reading { skill, source, preview }
    }
}

impl App {
    pub fn load_skills(&mut self) {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let projects: Vec<PathBuf> = self.store.state.projects.iter().map(|p| p.path.clone()).collect();
        self.skills = polaris_core::skills::list(&home, &projects);
        self.skills.extend(templates());
        if self.reading.is_none() {
            self.reading = self.skills.first().cloned().map(Reading::open);
        }
    }

    pub fn skills_page(&self, t: Tokens) -> El<'_> {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let q = self.skill_filter.to_lowercase();
        let filter = text_input("Filter skills", &self.skill_filter)
            .font(crate::uifont::current())
            .on_input(Msg::SkillFilter)
            .size(t.s(13.0))
            .padding([7, 10])
            .style(move |_, s| input_style(t, s));
        let mut list = Column::new().spacing(2);
        for name in ["REPOSITORY", "PERSONAL", "CLAUDE CODE", "CODEX", "OPENCODE", "TEMPLATES FROM POLARIS"] {
            let found: Vec<&Skill> = self
                .skills
                .iter()
                .filter(|s| group(&s.path, &home) == name)
                .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q) || s.description.to_lowercase().contains(&q))
                .collect();
            if found.is_empty() {
                continue;
            }
            list = list.push(
                row![text(name).size(t.s(11.0)).color(t.muted_foreground).width(Length::Fill), text(found.len().to_string()).size(t.s(11.0)).color(t.muted_foreground)]
                    .padding(Padding { top: 14.0, right: 10.0, bottom: 4.0, left: 10.0 }),
            );
            for s in found {
                let on = self.reading.as_ref().is_some_and(|r| r.skill.path == s.path);
                let line = column![
                    text(s.name.clone()).size(t.s(13.5)).wrapping(Wrapping::None),
                    text(ellipsize(&s.description, 42)).size(t.s(12.0)).color(t.muted_foreground).wrapping(Wrapping::None),
                ]
                .spacing(2);
                list = list.push(button(line).on_press(Msg::SkillOpen(s.clone())).width(Length::Fill).padding([7, 10]).flat(on.then_some(t.accent), t.accent, t.foreground, 8.0));
            }
        }
        let left = container(column![container(filter).padding([0, 2]), container(smooth(t, list, 23, false)).height(Length::Fill)].spacing(4))
            .padding(Padding { top: 6.0, right: 10.0, bottom: 10.0, left: 10.0 })
            .width(t.s(290.0))
            .height(Length::Fill);

        let right: El<'_> = match &self.reading {
            None => container(text("Pick a skill to read it.").size(t.s(14.0)).color(t.muted_foreground)).center(Length::Fill).into(),
            Some(r) => {
                let template = r.skill.path.to_string_lossy().starts_with(TEMPLATE_ROOT);
                let slug = r.skill.name.clone();
                let where_ = if template { "Polaris template".to_owned() } else { r.skill.path.display().to_string() };
                let copy = if template {
                    ("Copy template", r.source.clone())
                } else {
                    ("Copy /name", format!("/{slug}"))
                };
                let done = self.copied.as_deref() == Some(copy.1.as_str());
                let copy_button = button(row![icon(if done { "check" } else { "copy" }, t.s(13.0), t.foreground), text(if done { "Copied" } else { copy.0 }).size(t.s(13.0))].spacing(7).align_y(Alignment::Center))
                    .on_press(Msg::CopyText(copy.1))
                    .padding([6, 11])
                    .flat(Some(t.accent), t.border, t.foreground, 8.0);
                let head = row![
                    column![
                        text(slug).size(t.s(19.0)),
                        text(where_).size(t.s(11.0)).color(t.muted_foreground).font(iced::Font::MONOSPACE),
                        text(r.skill.description.clone()).size(t.s(13.5)).color(t.muted_foreground),
                    ]
                    .spacing(8)
                    .width(Length::Fill),
                    copy_button,
                ]
                .spacing(20);
                let tabs = row![space::horizontal(), crate::pages::segmented(t, vec![("Preview".into(), !self.skill_source, Msg::SkillSource(false)), ("Source".into(), self.skill_source, Msg::SkillSource(true))])];
                let body: El<'_> = if self.skill_source {
                    text(r.source.clone()).size(t.s(12.5)).font(iced::Font::MONOSPACE).into()
                } else {
                    markdown::view_with(r.preview.items(), markdown::Settings::with_text_size(t.s(14.0), md_style(t)), &CopyViewer { t, copied: self.copied.as_deref() })
                };
                let sheet = container(body).padding(24).width(Length::Fill).style(move |_| container::Style {
                    background: Some(Background::Color(Color::TRANSPARENT)),
                    border: Border { color: crate::theme::edge(t.background, t.border), width: 1.0, radius: 14.0.into() },
                    ..Default::default()
                });
                let page = column![head, tabs, sheet].spacing(14);
                smooth(t, container(container(page).max_width(860)).padding(Padding { top: 18.0, right: 24.0, bottom: 30.0, left: 24.0 }), key_of(&r.skill.path), false)
            }
        };
        let rule = container(space().width(1).height(Length::Fill)).style(move |_| surface(crate::theme::edge(t.background, t.border), Color::TRANSPARENT, 0.0));
        row![left, rule, container(right).width(Length::Fill).height(Length::Fill)].into()
    }
}
