//! The "Add project" dialog: open a folder, create one, or clone from a host.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use iced::widget::{button, column, container, mouse_area, row, space, stack};
use crate::uifont::text;
use iced::{Alignment, Background, Border, Color, Length, Shadow, Vector};
use polaris_core::clone::Host;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddSource {
    Folder,
    New,
    Clone(Host),
}

impl AddSource {
    pub fn title(self) -> String {
        match self {
            AddSource::Folder => "Open a folder".into(),
            AddSource::New => "Create a new folder".into(),
            AddSource::Clone(h) => format!("Clone from {}", h.label()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AddProject {
    pub source: Option<AddSource>,
    pub input: String,
    pub dest: String,
    pub busy: bool,
    pub error: Option<String>,
}

impl AddProject {
    pub fn new() -> Self {
        let home = polaris_core::platform::home().to_string_lossy().into_owned();
        let polaris = format!("{home}/polaris");
        let dest = if std::path::Path::new(&polaris).is_dir() { polaris } else { home };
        Self { source: None, input: String::new(), dest, busy: false, error: None }
    }
}

fn field<'a>(
    t: Tokens,
    placeholder: &str,
    value: &str,
    on: impl Fn(String) -> Msg + 'a,
    more: impl FnOnce(iced::widget::TextInput<'a, Msg>) -> iced::widget::TextInput<'a, Msg>,
) -> El<'a> {
    crate::fields::input(placeholder, value, on, |i| more(i.font(crate::uifont::current()).size(t.s(13.0)).padding(10).style(move |_, s| input_style(t, s))))
}

/// A clone URL as a short label: no scheme, no `.git`.
fn clone_label(url: &str) -> &str {
    let s = url.split_once("://").map_or(url, |(_, rest)| rest);
    s.strip_suffix(".git").unwrap_or(s)
}

impl App {
    /// The repositories cloned last; a click puts one in the box. Hidden once it is typed in.
    fn recent_clones<'a>(&'a self, t: Tokens, host: Host, input: &str) -> El<'a> {
        let typed = polaris_core::clone::clone_url(host, input).ok();
        let picks: Vec<&String> = self.store.state.recent_clones.iter().filter(|u| typed.as_deref() != Some(u.as_str())).collect();
        if picks.is_empty() {
            return space().height(0).into();
        }
        let mut col = column![text("Recent").size(t.s(11.0)).color(t.muted_foreground)].spacing(2);
        for url in picks {
            col = col.push(
                button(row![icon("history", t.s(12.0), t.muted_foreground), text(clone_label(url).to_owned()).size(t.s(12.0)).color(t.foreground)].spacing(8).align_y(Alignment::Center))
                    .on_press(Msg::AddInput(url.clone()))
                    .width(Length::Fill)
                    .padding([5, 8])
                    .flat(None, t.accent, t.foreground, 8.0),
            );
        }
        col.into()
    }

    pub fn add_project_overlay<'a>(&'a self, t: Tokens, a: &'a AddProject) -> El<'a> {
        let head_left: El<'a> = match a.source {
            Some(src) => row![
                button(icon("arrow-left", t.s(14.0), t.muted_foreground)).on_press(Msg::AddPick(None)).padding(6).flat(None, t.accent, t.muted_foreground, 6.0),
                text(src.title()).size(t.s(15.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
            None => text("Add project").size(t.s(15.0)).into(),
        };
        let close = button(icon("x", t.s(14.0), t.muted_foreground)).on_press(Msg::CloseAdd).padding(6).flat(None, t.accent, t.muted_foreground, 6.0);

        let source_row = |ic: &'static str, title: &str, hint: &str, src: AddSource| -> El<'a> {
            button(
                row![
                    container(icon(ic, t.s(15.0), t.primary_text)).padding(8).style(move |_| surface(t.primary_subtle, Color::TRANSPARENT, 8.0)),
                    column![text(title.to_owned()).size(t.s(13.0)), text(hint.to_owned()).size(t.s(11.0)).color(t.muted_foreground)].spacing(2).width(Length::Fill),
                    icon("chevron-right", t.s(13.0), t.muted_foreground),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .on_press(Msg::AddPick(Some(src)))
            .width(Length::Fill)
            .padding([8, 10])
            .flat(None, t.accent, t.foreground, 10.0)
            .into()
        };
        let label = |s: &str| -> El<'a> { text(s.to_owned()).size(t.s(11.0)).color(t.muted_foreground).into() };

        let body: El<'a> = match a.source {
            None => {
                let mut col = column![
                    label("On this computer"),
                    source_row("folder", "Open a folder", "Pick a folder that already exists", AddSource::Folder),
                    source_row("folder-plus", "Create a new folder", "Start an empty project", AddSource::New),
                    container(space().height(4)),
                    label("Clone a repository"),
                ]
                .spacing(4);
                for h in [Host::GitHub, Host::GitLab, Host::Bitbucket, Host::Forgejo, Host::Azure, Host::Url] {
                    col = col.push(source_row("git-branch", h.label(), h.hint(), AddSource::Clone(h)));
                }
                col.into()
            }
            Some(src) => {
                let (prompt, placeholder) = match src {
                    AddSource::Folder => ("Folder", "/path/to/project".to_owned()),
                    AddSource::New => ("Name", "my-project".to_owned()),
                    AddSource::Clone(h) => ("Repository", h.hint().to_owned()),
                };
                let mut col = column![label(prompt), field(t, &placeholder, &a.input, Msg::AddInput, |i| i.on_submit(Msg::AddSubmit))].spacing(6);
                if let AddSource::Clone(host) = src {
                    col = col.push(self.recent_clones(t, host, &a.input));
                }
                if src == AddSource::Folder {
                    col = col.push(
                        button(row![icon("folder", t.s(13.0), t.foreground), text("Browse…").size(t.s(12.0))].spacing(6).align_y(Alignment::Center))
                            .on_press(Msg::AddBrowse)
                            .padding([6, 12])
                            .flat(Some(t.accent), t.border, t.foreground, 8.0),
                    );
                } else {
                    col = col.push(label(if matches!(src, AddSource::New) { "Create in" } else { "Clone into" }));
                    col = col.push(
                        row![
                            field(t, "~/projects", &a.dest, Msg::AddDest, |i| i.width(Length::Fill)),
                            button(text("Browse…").size(t.s(12.0))).on_press(Msg::AddBrowse).padding([9, 12]).flat(Some(t.accent), t.border, t.foreground, 8.0),
                        ]
                        .spacing(8),
                    );
                }
                if let Some(e) = &a.error {
                    col = col.push(text(e.clone()).size(t.s(12.0)).color(t.error));
                }
                let go_label = match (a.busy, src) {
                    (true, AddSource::Clone(_)) => "Cloning…",
                    (true, _) => "Working…",
                    (false, AddSource::Clone(_)) => "Clone",
                    (false, AddSource::New) => "Create",
                    (false, AddSource::Folder) => "Add",
                };
                let go = button(text(go_label).size(t.s(13.0)).color(t.primary_foreground))
                    .on_press_maybe((!a.busy).then_some(Msg::AddSubmit))
                    .padding([8, 18])
                    .style(move |_, status| iced::widget::button::Style {
                        background: Some(Background::Color(match status {
                            iced::widget::button::Status::Disabled => t.primary_subtle,
                            iced::widget::button::Status::Hovered => t.primary_hover,
                            _ => t.primary,
                        })),
                        text_color: t.primary_foreground,
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                col.push(row![space::horizontal(), go]).spacing(8).into()
            }
        };

        let card = container(column![row![head_left, space::horizontal(), close].align_y(Alignment::Center), body].spacing(14))
            .padding(18)
            .width(520)
            .style(move |_| container::Style {
                background: Some(Background::Color(t.card)),
                border: Border { color: crate::theme::edge(t.card, t.input), width: 1.0, radius: 16.0.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.4), offset: Vector::new(0.0, 14.0), blur_radius: 44.0 },
                ..Default::default()
            });
        stack![
            mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
                .on_press(Msg::CloseAdd),
            container(crate::anim::reveal(crate::view::solid(card), t.card, 16.0).pop()).center(Length::Fill)
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clone_labels_are_short() {
        assert_eq!(super::clone_label("https://github.com/o/r.git"), "github.com/o/r");
        assert_eq!(super::clone_label("git@host:o/r.git"), "git@host:o/r");
    }
}
