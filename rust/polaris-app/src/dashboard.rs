//! The home dashboard (`/dashboard` in the Electron app): Orbie's greeting and
//! bento tiles (Start, Threads, Activity). Pull requests and Usage need
//! services this build does not have yet.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Background, Border, Color, Length, Padding};
use polaris_core::model::*;

pub fn greeting_for(hour: u32) -> &'static str {
    match hour {
        0..=4 => "Up late",
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        _ => "Good evening",
    }
}

pub fn pulse_sentence(working: usize) -> String {
    match working {
        0 => "All quiet. Start something new below.".into(),
        1 => "1 thread is working.".into(),
        n => format!("{n} threads are working."),
    }
}

/// Days since the unix epoch of `ts`, local time approximated by the local hour offset.
fn day_of(ts: u64) -> u64 {
    ts / 86400
}

/// How many threads were last touched on each of the last `weeks * 7` days (oldest first).
pub fn activity(threads: &[Thread], today: u64, weeks: usize) -> Vec<u32> {
    let n = weeks * 7;
    let mut days = vec![0u32; n];
    for t in threads {
        let d = day_of(t.updated_at);
        if d <= today && today - d < n as u64 {
            days[n - 1 - (today - d) as usize] += 1;
        }
    }
    days
}

fn tile<'a>(t: Tokens, title: &str, body: El<'a>) -> El<'a> {
    container(column![text(title.to_owned()).size(t.s(12.0)).color(t.muted_foreground), body].spacing(12))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Shrink)
        .style(move |_| surface(t.card, t.border, 16.0))
        .into()
}

impl App {
    pub fn dashboard_page(&self, t: Tokens) -> El<'_> {
        let working = self.running.len();
        let greeting = row![
            crate::view::orbie(t, t.s(56.0), if working > 0 { crate::bot::Mood::Working } else { crate::bot::Mood::Idle }, !self.settings().calm),
            column![
                text(greeting_for(self.hour)).size(t.s(18.0)),
                text(pulse_sentence(working)).size(t.s(14.0)).color(t.muted_foreground),
            ]
            .spacing(2),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        // Start: new thread per project.
        let projects: Vec<&Project> = self.store.state.projects.iter().filter(|p| !p.hidden).collect();
        let mut start = Column::new().spacing(4);
        match projects.split_first() {
            None => {
                start = start.push(text("Add a project from the sidebar to start a thread.").size(t.s(13.0)).color(t.muted_foreground));
                start = start.push(
                    button(text("Add project").size(t.s(12.0)))
                        .on_press(Msg::OpenAdd)
                        .padding([6, 10])
                        .flat(Some(t.accent), t.border, t.foreground, 8.0),
                );
                start = start.push(
                    button(text("Import from Polaris (Electron)").size(t.s(12.0)))
                        .on_press(Msg::ImportElectron)
                        .padding([6, 10])
                        .flat(Some(t.accent), t.border, t.foreground, 8.0),
                );
            }
            Some((first, rest)) => {
                start = start.push(
                    button(
                        row![icon("square-pen", t.s(14.0), t.primary_foreground), text(format!("New thread in {}", first.name)).size(t.s(13.0)).color(t.primary_foreground)]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    )
                    .on_press(Msg::NewThread(first.id.clone()))
                    .width(Length::Fill)
                    .padding([8, 12])
                    .style(move |_, status| iced::widget::button::Style {
                        background: Some(Background::Color(if matches!(status, iced::widget::button::Status::Hovered) { t.primary_hover } else { t.primary })),
                        text_color: t.primary_foreground,
                        border: Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
                );
                for p in rest.iter().take(5) {
                    start = start.push(
                        button(
                            row![icon("square-pen", t.s(13.0), t.muted_foreground), text(&p.name).size(t.s(13.0))]
                                .spacing(8)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::NewThread(p.id.clone()))
                        .width(Length::Fill)
                        .padding([6, 10])
                        .flat(None, t.accent, t.foreground, 8.0),
                    );
                }
            }
        }
        let start_tile = tile(t, "Start", start.into());

        // Threads: most recent first.
        let mut recent: Vec<&Thread> = self.store.state.threads.iter().filter(|th| self.project(&th.project_id).is_some_and(|p| !p.hidden)).collect();
        recent.sort_by_key(|th| std::cmp::Reverse(th.updated_at));
        let mut list = Column::new().spacing(2);
        for th in recent.iter().take(8) {
            let pname = self.project(&th.project_id).map(|p| p.name.as_str()).unwrap_or("?");
            let busy = self.running.contains_key(&th.id);
            list = list.push(
                button(
                    row![
                        project_bot(t, pname, t.s(18.0), if busy { crate::bot::Mood::Working } else { crate::bot::Mood::Idle }, busy && !self.settings().calm),
                        text(&th.title).size(t.s(13.0)).width(Length::Fill).wrapping(text::Wrapping::None),
                        text(pname).size(t.s(12.0)).color(t.muted_foreground),
                        text(if busy { "Working".to_owned() } else { ago(th.updated_at) }).size(t.s(12.0)).color(if busy { t.primary_text } else { t.muted_foreground }),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .on_press(Msg::SelectThread(th.id.clone()))
                .width(Length::Fill)
                .padding([7, 10])
                .flat(None, t.accent, t.foreground, 8.0),
            );
        }
        if recent.is_empty() {
            list = list.push(text("No threads yet.").size(t.s(13.0)).color(t.muted_foreground));
        }
        let threads_tile = tile(t, "Threads", list.into());

        // Activity heatmap: threads touched per day, 18 weeks.
        let today = day_of(now_secs());
        let days = activity(&self.store.state.threads, today, 18);
        let max = days.iter().copied().max().unwrap_or(0).max(1);
        let mut cols = row![].spacing(3);
        for w in 0..18 {
            let mut c = Column::new().spacing(3);
            for d in 0..7 {
                let v = days[w * 7 + d];
                let a = if v == 0 { 0.0 } else { 0.25 + 0.75 * (v as f32 / max as f32) };
                let col = if v == 0 { t.accent } else { Color { a, ..t.primary } };
                c = c.push(container(space().width(13).height(13)).style(move |_| surface(col, Color::TRANSPARENT, 3.0)));
            }
            cols = cols.push(c);
        }
        let total: u32 = days.iter().sum();
        let activity_tile = tile(
            t,
            "Activity",
            column![
                row![text(total.to_string()).size(t.s(20.0)), text("threads touched in the last 18 weeks").size(t.s(12.0)).color(t.muted_foreground)]
                    .spacing(10)
                    .align_y(Alignment::End),
                cols,
            ]
            .spacing(12)
            .into(),
        );

        let grid = column![
            row![container(start_tile).width(Length::FillPortion(2)), container(threads_tile).width(Length::FillPortion(4))].spacing(14),
            activity_tile,
        ]
        .spacing(14);
        let page = column![greeting, grid].spacing(22).padding(Padding { top: 32.0, right: 28.0, bottom: 40.0, left: 28.0 });
        smooth(t, container(container(page).max_width(1040)).center_x(Length::Fill), 3, false)
    }
}
