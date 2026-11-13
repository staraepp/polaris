//! The home dashboard (`/dashboard` in the Electron app): Orbie's greeting, spend
//! and usage limits, the models used (overall and per project), Start, Threads
//! and Activity. Every row of tiles has one fixed height so the edges line up.

use crate::app::*;
use crate::icons::icon;
use crate::theme::Tokens;
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space};
use std::collections::HashMap;
use crate::uifont::{Wrapping, text};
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


/// Spend and model use, summed from the usage log.
#[derive(Debug, Default, PartialEq)]
pub struct Stats {
    pub total: f64,
    pub today: f64,
    pub week: f64,
    pub tokens: u64,
    pub turns: usize,
    /// (model id, provider, turns, cost), most turns first.
    pub models: Vec<(String, ProviderKind, usize, f64)>,
    /// (project id, cost, [(model id, turns)] most turns first), most spent first.
    pub projects: Vec<(String, f64, Vec<(String, usize)>)>,
}

impl Stats {
    pub fn compute(log: &[UsageRecord], now: u64) -> Stats {
        let day = now - now % 86_400;
        let mut st = Stats::default();
        let mut models: HashMap<&str, (ProviderKind, usize, f64)> = HashMap::new();
        let mut projects: HashMap<&str, (f64, HashMap<&str, usize>)> = HashMap::new();
        for r in log {
            st.total += r.cost_usd;
            if r.at >= day {
                st.today += r.cost_usd;
            }
            if r.at + 7 * 86_400 > now {
                st.week += r.cost_usd;
            }
            st.tokens += r.input_tokens + r.output_tokens;
            st.turns += 1;
            let m = models.entry(&r.model).or_insert((r.provider, 0, 0.0));
            m.1 += 1;
            m.2 += r.cost_usd;
            let p = projects.entry(&r.project_id).or_default();
            p.0 += r.cost_usd;
            *p.1.entry(&r.model).or_default() += 1;
        }
        st.models = models.into_iter().map(|(k, (p, n, c))| (k.to_owned(), p, n, c)).collect();
        st.models.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        st.projects = projects
            .into_iter()
            .map(|(k, (c, m))| {
                let mut m: Vec<(String, usize)> = m.into_iter().map(|(k, n)| (k.to_owned(), n)).collect();
                m.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                (k.to_owned(), c, m)
            })
            .collect();
        st.projects.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.len().cmp(&a.2.len())).then(a.0.cmp(&b.0)));
        st
    }
}

const GAP: f32 = 14.0;
const ROW_STATS: f32 = 86.0;
const ROW_MID: f32 = 206.0;
const ROW_LOW: f32 = 250.0;

/// A titled card. `height` fixes it so every card in a row ends on the same line.
fn tile<'a>(t: Tokens, title: &str, body: El<'a>, height: f32) -> El<'a> {
    container(column![text(title.to_owned()).size(t.s(12.0)).color(t.muted_foreground), body].spacing(12))
        .padding(16)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .clip(true)
        .style(move |_| surface(t.card, t.border, 16.0))
        .into()
}

/// A number with a label under it.
fn stat<'a>(t: Tokens, label: &str, value: String, note: String, accent: Color) -> El<'a> {
    container(
        column![
            text(label.to_owned()).size(t.s(12.0)).color(t.muted_foreground),
            text(value).size(t.s(22.0)).color(accent),
            text(note).size(t.s(11.0)).color(t.muted_foreground),
        ]
        .spacing(3),
    )
    .padding(Padding { top: 13.0, right: 16.0, bottom: 12.0, left: 16.0 })
    .width(Length::FillPortion(1))
    .height(Length::Fixed(ROW_STATS))
    .style(move |_| surface(t.card, t.border, 16.0))
    .into()
}

/// A thin bar `frac` (0..=1) full.
fn bar<'a>(t: Tokens, frac: f32, color: Color, height: f32) -> El<'a> {
    let filled = ((frac.clamp(0.0, 1.0)) * 100.0).round() as u16;
    container(row![
        container(space()).width(Length::FillPortion(filled.max(1))).height(height).style(move |_| surface(color, Color::TRANSPARENT, height / 2.0)),
        space().width(Length::FillPortion((100 - filled.min(99)).max(1))),
    ])
    .width(Length::Fill)
    .style(move |_| surface(if t.dark { Color::from_rgba(1.0, 1.0, 1.0, 0.08) } else { t.accent }, Color::TRANSPARENT, height / 2.0))
    .into()
}

fn model_label(provider: ProviderKind, id: &str) -> String {
    polaris_core::catalog::model_name(provider, Some(id))
}

impl App {
    fn usage_tile(&self, t: Tokens) -> El<'_> {
        let mut col = Column::new().spacing(14);
        match (&self.usage, &self.usage_error) {
            (Some(u), _) => {
                for w in &u.windows {
                    let left = (100.0 - w.used).max(0.0);
                    let color = crate::popups::usage_color(t, w.used);
                    let reset = match w.resets_at {
                        Some(at) if at > now_secs() => format!("resets in {}", crate::popups::ago_long(at - now_secs())),
                        _ => String::new(),
                    };
                    col = col.push(
                        column![
                            row![text(w.label.clone()).size(t.s(12.0)), space::horizontal(), text(format!("{left:.0}% left")).size(t.s(12.0)).color(color)],
                            bar(t, w.used / 100.0, color, 6.0),
                            text(format!("{:.0}% used{}{}", w.used, if reset.is_empty() { "" } else { " · " }, reset)).size(t.s(11.0)).color(t.muted_foreground),
                        ]
                        .spacing(5),
                    );
                }
            }
            (None, Some(e)) => col = col.push(text(e.clone()).size(t.s(12.0)).color(t.muted_foreground)),
            (None, None) => col = col.push(text("Reading usage…").size(t.s(12.0)).color(t.muted_foreground)),
        }
        let title = match self.usage.as_ref().and_then(|u| u.plan.as_deref()) {
            Some(p) => format!("Usage limits · Claude {}", p.to_uppercase()),
            None => "Usage limits".to_owned(),
        };
        tile(t, &title, smooth(t, col, 11, false), ROW_MID)
    }

    fn models_tile(&self, t: Tokens, stats: &Stats) -> El<'_> {
        let mut col = Column::new().spacing(11);
        let max = stats.models.first().map(|m| m.2).unwrap_or(1).max(1);
        for (id, provider, turns, cost) in &stats.models {
            let name = model_label(*provider, id);
            let right = if *cost > 0.0 { format!("{turns} turns · {}", polaris_core::discord::fmt_cost(*cost)) } else { format!("{turns} turns") };
            col = col.push(
                column![
                    row![text(name).size(t.s(12.0)), space::horizontal(), text(right).size(t.s(11.0)).color(t.muted_foreground)],
                    bar(t, *turns as f32 / max as f32, t.primary, 4.0),
                ]
                .spacing(4),
            );
        }
        if stats.models.is_empty() {
            col = col.push(text("Nothing recorded yet. Models show up after your next turn.").size(t.s(12.0)).color(t.muted_foreground));
        }
        tile(t, "Models used", smooth(t, col, 12, false), ROW_MID)
    }

    fn projects_tile(&self, t: Tokens, stats: &Stats) -> El<'_> {
        let mut col = Column::new().spacing(6);
        for (pid, cost, models) in &stats.projects {
            let Some(p) = self.project(pid) else { continue };
            let mut chips = row![].spacing(5).align_y(Alignment::Center);
            for (id, n) in models.iter().take(3) {
                let provider = self.store.state.usage_log.iter().find(|r| &r.model == id).map(|r| r.provider).unwrap_or(ProviderKind::Claude);
                chips = chips.push(
                    container(text(format!("{} ×{n}", model_label(provider, id))).size(t.s(11.0)).color(t.muted_foreground))
                        .padding([2, 8])
                        .style(move |_| surface(t.accent, Color::TRANSPARENT, 99.0)),
                );
            }
            col = col.push(
                container(
                    row![
                        project_bot(t, &p.name, t.s(18.0), crate::bot::Mood::Idle, false),
                        text(p.name.clone()).size(t.s(13.0)).width(Length::FillPortion(3)).wrapping(Wrapping::None),
                        container(chips).width(Length::FillPortion(5)).clip(true),
                        text(if *cost > 0.0 { polaris_core::discord::fmt_cost(*cost) } else { "–".into() }).size(t.s(12.0)).color(t.muted_foreground),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([6, 4]),
            );
        }
        if stats.projects.is_empty() {
            col = col.push(text("No projects with recorded turns yet.").size(t.s(12.0)).color(t.muted_foreground));
        }
        tile(t, "Models by project", smooth(t, col, 13, false), ROW_LOW)
    }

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

        let now = now_secs();
        let stats = Stats::compute(&self.store.state.usage_log, now);

        // Row 1: four equal number cards.
        let cost_note = |c: f64| if stats.turns == 0 { "no turns recorded yet".to_owned() } else if c == 0.0 { "no cost reported".to_owned() } else { String::new() };
        let stat_row = row![
            stat(t, "Total spent", polaris_core::discord::fmt_cost(stats.total), if stats.total > 0.0 { "since Polaris began tracking".into() } else { cost_note(stats.total) }, t.foreground),
            stat(t, "This week", polaris_core::discord::fmt_cost(stats.week), "last 7 days".into(), t.foreground),
            stat(t, "Today", polaris_core::discord::fmt_cost(stats.today), "since midnight UTC".into(), t.foreground),
            stat(t, "Tokens", polaris_core::discord::fmt_tokens(stats.tokens), format!("{} turns", stats.turns), t.foreground),
        ]
        .spacing(GAP);

        // Row 2: limits and models.
        let mid = row![self.usage_tile(t), self.models_tile(t, &stats)].spacing(GAP);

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
                // Projects added to the Electron app since the last import.
                if polaris_core::import::default_db().exists() {
                    start = start.push(
                        button(
                            row![icon("archive", t.s(13.0), t.muted_foreground), text("Import projects from Polaris (Electron)").size(t.s(12.0)).color(t.muted_foreground)]
                                .spacing(8)
                                .align_y(Alignment::Center),
                        )
                        .on_press(Msg::ImportElectron)
                        .width(Length::Fill)
                        .padding([6, 10])
                        .flat(None, t.accent, t.muted_foreground, 8.0),
                    );
                }
            }
        }
        let start_tile = tile(t, "Start", smooth(t, start, 14, false), ROW_LOW);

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
                        text(&th.title).size(t.s(13.0)).width(Length::Fill).wrapping(Wrapping::None),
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
        let threads_tile = tile(t, "Threads", smooth(t, list, 15, false), ROW_LOW);
        let low = row![container(start_tile).width(Length::FillPortion(1)), container(threads_tile).width(Length::FillPortion(2))].spacing(GAP);

        // Activity heatmap: threads touched per day, 18 weeks.
        let today = day_of(now);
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
                row![text(total.to_string()).size(t.s(20.0)), text("threads touched in 18 weeks").size(t.s(12.0)).color(t.muted_foreground)]
                    .spacing(10)
                    .align_y(Alignment::End),
                cols,
            ]
            .spacing(12)
            .into(),
            ROW_LOW,
        );
        let bottom = row![container(self.projects_tile(t, &stats)).width(Length::FillPortion(2)), container(activity_tile).width(Length::FillPortion(1))].spacing(GAP);

        let grid = column![stat_row, mid, low, bottom].spacing(GAP);
        let page = column![greeting, grid].spacing(22).padding(Padding { top: 32.0, right: 28.0, bottom: 40.0, left: 28.0 });
        smooth(t, container(container(page).max_width(1040)).center_x(Length::Fill), 3, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(at: u64, project: &str, model: &str, cost: f64) -> UsageRecord {
        UsageRecord { at, project_id: project.into(), provider: ProviderKind::Claude, model: model.into(), cost_usd: cost, input_tokens: 10, output_tokens: 5 }
    }

    #[test]
    fn sums_spend_and_groups_models() {
        let now = 10 * 86_400 + 100;
        let log = vec![
            rec(now - 10, "a", "opus", 1.0),
            rec(now - 3 * 86_400, "a", "sonnet", 0.5),
            rec(now - 9 * 86_400, "b", "sonnet", 0.25),
            rec(now - 20, "a", "opus", 2.0),
        ];
        let s = Stats::compute(&log, now);
        assert_eq!((s.total, s.today, s.week, s.turns, s.tokens), (3.75, 3.0, 3.5, 4, 60));
        assert_eq!(s.models[0].0, "opus");
        assert_eq!(s.models[0].2, 2);
        assert_eq!(s.projects[0].0, "a");
        assert_eq!(s.projects[0].2, vec![("opus".to_owned(), 2), ("sonnet".to_owned(), 1)]);
    }
}
