//! Tools → Usage and Tools → Import, laid out as in the Electron app.

use crate::app::*;
use crate::icons::{icon, provider_logo};
use crate::popups::ago_long;
use crate::theme::Tokens;
use crate::uifont::{Wrapping, text};
use crate::view::*;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, Text};
use iced::widget::{Column, Row, button, checkbox, column, container, row, space};
use iced::{Alignment, Background, Border, Color, Length, Padding, Point, Rectangle, Renderer, Size, Theme, mouse};
use polaris_core::discord::{fmt_cost, fmt_tokens};
use polaris_core::model::{ProviderKind, UsageRecord, now_secs};
use polaris_core::usage::Window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageTab {
    Cost,
    Tokens,
    Limits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportTab {
    Sessions,
    Apps,
}

const CLAUDE: Color = Color::from_rgb(0.851, 0.467, 0.341);

pub fn logo_id(p: ProviderKind) -> &'static str {
    match p {
        ProviderKind::Claude => "claude",
        ProviderKind::Codex => "codex",
        ProviderKind::OpenCode => "opencode",
        ProviderKind::Antigravity => "antigravity",
        ProviderKind::Cursor => "cursor",
        ProviderKind::Grok => "grok",
        ProviderKind::Pi => "pi",
        ProviderKind::Acp => "acp",
    }
}

/// A row of joined choices, one lit.
pub fn segmented<'a>(t: Tokens, items: Vec<(String, bool, Msg)>) -> El<'a> {
    let mut r = Row::new().spacing(2);
    for (label, on, msg) in items {
        let ink = if on { t.foreground } else { t.muted_foreground };
        r = r.push(button(text(label).size(t.s(13.0)).color(ink)).on_press(msg).padding([4, 12]).flat(on.then_some(t.accent), t.accent, ink, 8.0));
    }
    container(r).padding(2).style(move |_| surface(t.card, t.border, 10.0)).into()
}

/// A limit drawn as the web app draws it: what is left filled, the spent part hatched.
struct Meter {
    left: f32,
    reset: String,
    color: Color,
    t: Tokens,
}

impl canvas::Program<Msg> for Meter {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let t = self.t;
        let mut f = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let full = Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), 8.0.into());
        f.fill(&full, Color { a: 0.07, ..self.color });
        let stripe = Stroke::default().with_width(1.0).with_color(Color { a: 0.28, ..self.color });
        let mut x = 6.0;
        while x < w + h - 6.0 {
            // Clipped by hand to the track.
            let (x0, y0) = if x <= w { (x, 0.0) } else { (w, x - w) };
            let (x1, y1) = if x >= h { (x - h, h) } else { (0.0, x) };
            f.stroke(&Path::line(Point::new(x0, y0), Point::new(x1, y1)), stripe);
            x += 7.0;
        }
        let filled = w * self.left / 100.0;
        if filled >= 1.0 {
            f.fill(&Path::rounded_rectangle(Point::ORIGIN, Size::new(filled.max(16.0), h), 8.0.into()), crate::theme::mix_pub(t.background, self.color, 0.45));
        }
        let label = |content: String, x: f32, color: Color, right: bool| Text {
            content,
            position: Point::new(x, h / 2.0),
            color,
            size: t.s(12.0).into(),
            font: crate::uifont::current(),
            align_x: if right { iced::alignment::Horizontal::Right.into() } else { iced::alignment::Horizontal::Left.into() },
            align_y: iced::alignment::Vertical::Center,
            ..Text::default()
        };
        f.fill_text(label(format!("{:.0}%", self.left), 9.0, t.foreground, false));
        if !self.reset.is_empty() {
            let wide = self.reset.chars().count() as f32 * t.s(12.0) * 0.52 + 16.0;
            f.fill(&Path::rounded_rectangle(Point::new(w - wide - 5.0, 5.0), Size::new(wide, h - 10.0), 6.0.into()), Color { a: 0.85, ..t.background });
            f.fill_text(label(self.reset.clone(), w - 14.0, t.foreground, true));
        }
        vec![f.into_geometry()]
    }
}

fn limit_card<'a>(t: Tokens, w: &Window, color: Color) -> El<'a> {
    let left = (100.0 - w.used).clamp(0.0, 100.0);
    let now = now_secs();
    let reset = w.resets_at.filter(|at| *at > now).map(|at| format!("resets {}", ago_long(at - now))).unwrap_or_default();
    let low = left < 20.0;
    let figures = column![
        text(w.label.clone()).size(t.s(14.0)).wrapping(Wrapping::None),
        row![text(format!("{left:.0}%")).size(t.s(30.0)).color(if low { t.error } else { t.foreground }), text("left").size(t.s(13.0)).color(t.muted_foreground)]
            .spacing(8)
            .align_y(Alignment::Center),
    ]
    .spacing(2)
    .width(t.s(190.0));
    let meter = iced::widget::canvas(Meter { left, reset, color: if low { t.error } else { color }, t }).width(Length::Fill).height(32);
    container(row![figures, meter].spacing(12).align_y(Alignment::Center))
        .padding([14, 16])
        .width(Length::Fill)
        .style(move |_| surface(Color::TRANSPARENT, t.border, 10.0))
        .into()
}

fn provider_block<'a>(t: Tokens, logo: &str, name: String, body: Vec<El<'a>>) -> El<'a> {
    let head = row![provider_logo(logo, t.s(17.0), t), text(name).size(t.s(14.0))].spacing(10).align_y(Alignment::Center);
    body.into_iter().fold(column![head].spacing(8), |c, b| c.push(b)).into()
}

fn note<'a>(t: Tokens, s: impl Into<String>) -> El<'a> {
    container(text(s.into()).size(t.s(13.0)).color(t.muted_foreground)).padding(16).width(Length::Fill).style(move |_| surface(Color::TRANSPARENT, t.border, 10.0)).into()
}

fn stat<'a>(t: Tokens, label: &str, value: String) -> El<'a> {
    container(column![text(label.to_owned()).size(t.s(12.0)).color(t.muted_foreground), text(value).size(t.s(26.0))].spacing(4))
        .padding(16)
        .width(Length::FillPortion(1))
        .style(move |_| surface(Color::TRANSPARENT, t.border, 10.0))
        .into()
}

fn page_column<'a>(t: Tokens, key: u64, body: El<'a>, width: f32) -> El<'a> {
    let inner = container(body).padding(Padding { top: 18.0, right: 24.0, bottom: 40.0, left: 24.0 }).max_width(width);
    smooth(t, container(inner).center_x(Length::Fill), key, false)
}

impl App {
    pub fn usage_page(&self, t: Tokens) -> El<'_> {
        let tabs = segmented(t, [(UsageTab::Cost, "Cost"), (UsageTab::Tokens, "Tokens"), (UsageTab::Limits, "Limits")].map(|(v, l)| (l.to_owned(), v == self.usage_tab, Msg::UsageTab(v))).to_vec());
        let ranges = segmented(t, [(1, "Past 24h"), (7, "7 days"), (30, "30 days"), (90, "90 days"), (365, "1 year")].map(|(d, l)| (l.to_owned(), d == self.usage_days, Msg::UsageDays(d))).to_vec());
        let mut head = Row::new().spacing(10).align_y(Alignment::Center).push(tabs);
        if self.usage_tab != UsageTab::Limits {
            head = head.push(ranges);
        }
        let mut head = head.push(space::horizontal());
        if self.usage_tab == UsageTab::Limits {
            head = head.push(text(self.updated_line()).size(t.s(11.0)).color(t.muted_foreground));
        }
        let head = head.push(self.refresh_button(t));
        let body = match self.usage_tab {
            UsageTab::Limits => self.usage_limits(t),
            tab => self.usage_history(t, tab == UsageTab::Cost),
        };
        page_column(t, 21, column![head, body].spacing(20).into(), 1000.0)
    }

    fn usage_limits(&self, t: Tokens) -> El<'_> {
        let cards = |list: &[Window], color: Color| list.iter().map(|w| limit_card(t, w, color)).collect::<Vec<_>>();
        let claude = match &self.usage {
            Some(u) => cards(&u.windows, CLAUDE),
            None => vec![note(t, self.usage_error.clone().unwrap_or_else(|| "Reading usage…".into()))],
        };
        let plan = self.usage.as_ref().and_then(|u| u.plan.as_deref()).map(|p| format!("Claude · {}", p.to_uppercase()));
        let grey = crate::theme::mix_pub(t.background, t.foreground, 0.75);
        let agy = match &self.antigravity {
            Some(Ok(w)) => cards(w, Color::from_rgb(0.36, 0.56, 0.96)),
            Some(Err(e)) => vec![note(t, e.clone())],
            None => vec![note(t, "Asking agy…")],
        };
        let codex = match &self.codex_limits {
            Some(Ok(w)) => cards(w, grey),
            Some(Err(e)) => vec![note(t, e.clone())],
            None => vec![note(t, "Asking codex…")],
        };
        let opencode = match &self.opencode {
            Some(Ok(u)) => {
                let mut list = cards(&u.go, grey);
                list.push(
                    row![stat(t, "Tokens, 30 days", fmt_tokens(u.tokens)), stat(t, "Cached", fmt_tokens(u.cached)), stat(t, "Cost", fmt_cost(u.cost)), stat(t, "Sessions", u.sessions.to_string())]
                        .spacing(8)
                        .into(),
                );
                for (model, steps, tokens) in u.models.iter().take(6) {
                    list.push(row![text(model.clone()).size(t.s(12.0)).width(Length::Fill), text(format!("{} · {steps} steps", fmt_tokens(*tokens))).size(t.s(12.0)).color(t.muted_foreground)].padding([2, 16]).into());
                }
                list
            }
            Some(Err(e)) => vec![note(t, e.clone())],
            None => vec![note(t, "Asking opencode…")],
        };
        column![
            provider_block(t, "claude", plan.unwrap_or_else(|| "Claude".into()), claude),
            provider_block(t, "codex", "Codex".into(), codex),
            provider_block(t, "antigravity", "Antigravity".into(), agy),
            provider_block(t, "opencode", "OpenCode".into(), opencode),
        ]
        .spacing(26)
        .into()
    }

    /// Cost or tokens of the turns run in this app, over the chosen range.
    fn usage_history(&self, t: Tokens, cost: bool) -> El<'_> {
        let now = now_secs();
        let days = self.usage_days;
        let since = (now / 86_400 + 1).saturating_sub(days as u64) * 86_400;
        let log: Vec<&UsageRecord> = self.records().iter().filter(|r| r.at >= since).collect();
        let total_cost: f64 = log.iter().map(|r| r.cost_usd).sum();
        let total_tokens: u64 = log.iter().map(|r| r.input_tokens + r.output_tokens).sum();
        let stats = row![stat(t, "Spent", fmt_cost(total_cost)), stat(t, "Tokens", fmt_tokens(total_tokens)), stat(t, "Replies", log.len().to_string())].spacing(8);
        let series = crate::activity::days(self.records(), now, days.max(7) as usize);
        let series = if cost { series } else { series.into_iter().map(|d| (0.0, d.1)).collect() };
        let chart = iced::widget::canvas(crate::activity::Activity { days: series, today: now / 86_400, t }).width(Length::Fill).height(crate::activity::Activity::HEIGHT);
        let chart = container(chart).padding(16).width(Length::Fill).style(move |_| surface(Color::TRANSPARENT, t.border, 10.0));

        let mut by: Vec<(ProviderKind, &str, f64, u64, usize)> = vec![];
        for r in &log {
            match by.iter_mut().find(|m| m.0 == r.provider && m.1 == r.model) {
                Some(m) => {
                    m.2 += r.cost_usd;
                    m.3 += r.input_tokens + r.output_tokens;
                    m.4 += 1;
                }
                None => by.push((r.provider, &r.model, r.cost_usd, r.input_tokens + r.output_tokens, 1)),
            }
        }
        by.sort_by(|a, b| if cost { b.2.total_cmp(&a.2) } else { b.3.cmp(&a.3) });
        let mut table = Column::new().spacing(0);
        for (p, model, spent, tokens, turns) in by {
            table = table.push(
                row![
                    provider_logo(logo_id(p), t.s(14.0), t),
                    text(polaris_core::catalog::model_name(p, Some(model))).size(t.s(13.0)).width(Length::Fill).wrapping(Wrapping::None),
                    text(format!("{turns} replies")).size(t.s(12.0)).color(t.muted_foreground).width(t.s(100.0)),
                    text(fmt_tokens(tokens)).size(t.s(12.0)).color(t.muted_foreground).width(t.s(80.0)),
                    container(text(fmt_cost(spent)).size(t.s(13.0))).align_right(t.s(70.0)),
                ]
                .spacing(10)
                .padding([10, 16])
                .align_y(Alignment::Center),
            );
        }
        let table: El<'_> = if log.is_empty() { note(t, "Nothing recorded in this range.") } else { container(table).width(Length::Fill).style(move |_| surface(Color::TRANSPARENT, t.border, 10.0)).into() };
        let source = match &self.history {
            None => "Reading your CLI transcripts…".to_owned(),
            Some(h) if h.records.is_empty() => "Only turns run in this app: no CLI transcripts were found.".to_owned(),
            Some(h) => {
                let mut s = "From the Claude Code, Codex, Antigravity and OpenCode histories on this computer. Costs are estimates at API prices.".to_owned();
                if !h.unpriced.is_empty() {
                    s.push_str(&format!(" No price for: {}.", ellipsize(&h.unpriced.join(", "), 90)));
                }
                s
            }
        };
        column![stats, chart, table, text(source).size(t.s(12.0)).color(t.muted_foreground)].spacing(12).into()
    }

    pub fn import_page(&self, t: Tokens) -> El<'_> {
        let tabs = segmented(t, vec![("Claude Code, Codex & OpenCode".into(), self.import_tab == ImportTab::Sessions, Msg::ImportTab(ImportTab::Sessions)), ("Polaris & T3 Code".into(), self.import_tab == ImportTab::Apps, Msg::ImportTab(ImportTab::Apps))]);
        let body = match self.import_tab {
            ImportTab::Sessions => self.import_sessions(t),
            ImportTab::Apps => self.import_apps(t),
        };
        let notice: El<'_> = match &self.notice {
            Some(n) => text(n.clone()).size(t.s(13.0)).color(t.muted_foreground).into(),
            None => space().into(),
        };
        page_column(t, 22, column![tabs, body, notice].spacing(22).into(), 680.0)
    }

    fn import_sessions(&self, t: Tokens) -> El<'_> {
        let intro = column![
            text("Bring in Claude Code, Codex and OpenCode sessions").size(t.s(24.0)),
            text("Polaris reads the sessions those CLIs keep on this computer and turns each conversation into a thread under its project. Nothing leaves your machine. Run it again whenever you like: it never duplicates a thread. Conversations come in settled, so look for them under Settled in the sidebar.")
                .size(t.s(14.0))
                .color(t.muted_foreground),
        ]
        .spacing(10);
        let Some(folders) = &self.folders else {
            return column![intro, note(t, "Looking for sessions…")].spacing(22).into();
        };
        if folders.is_empty() {
            return column![intro, note(t, "No Claude Code, Codex or OpenCode sessions were found for folders that still exist.")].spacing(22).into();
        }
        let n = self.picked.len();
        let plain = |label: &'static str, msg: Msg| button(text(label).size(t.s(12.0))).on_press(msg).padding([4, 8]).flat(None, t.accent, t.foreground, 6.0);
        let bar = row![text(format!("{n} of {} selected", folders.len())).size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill), plain("Select all", Msg::PickAll(true)), plain("Select none", Msg::PickAll(false))]
            .spacing(4)
            .align_y(Alignment::Center);
        let mut list = Column::new().spacing(1);
        for f in folders {
            let on = self.picked.contains(&f.path);
            let path = f.path.clone();
            let tick = checkbox(on).size(t.s(15.0)).on_toggle(move |_| Msg::PickFolder(path.clone()));
            let mut agents = Row::new().spacing(7).align_y(Alignment::Center);
            for p in f.agents() {
                agents = agents.push(provider_logo(logo_id(p), t.s(13.0), t));
            }
            let line = row![
                tick,
                text(f.name.clone()).size(t.s(14.0)).wrapping(Wrapping::None),
                text(ellipsize(&f.path.to_string_lossy(), 36)).size(t.s(11.0)).color(t.muted_foreground).font(crate::uifont::code_font()).width(Length::Fill).wrapping(Wrapping::None),
                agents,
                container(text(f.threads.len().to_string()).size(t.s(12.0)).color(t.muted_foreground)).align_right(t.s(32.0)),
                container(text(ago(f.updated_at)).size(t.s(12.0)).color(t.muted_foreground)).align_right(t.s(40.0)),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            list = list.push(button(line).on_press(Msg::PickFolder(f.path.clone())).width(Length::Fill).padding([9, 14]).flat(None, t.accent, t.foreground, 8.0));
        }
        let go = button(text(format!("Import {n} folder{}", if n == 1 { "" } else { "s" })).size(t.s(14.0)).color(t.primary_foreground))
            .on_press_maybe((n > 0).then_some(Msg::ImportFolders))
            .padding([7, 14])
            .style(move |_, status| button::Style {
                background: Some(Background::Color(match status {
                    button::Status::Hovered => t.primary_hover,
                    button::Status::Disabled => Color { a: 0.55, ..t.primary },
                    _ => t.primary,
                })),
                text_color: t.primary_foreground,
                border: Border { radius: 8.0.into(), ..Default::default() },
                ..Default::default()
            });
        let list = container(list).padding(4).width(Length::Fill).style(move |_| surface(t.card, t.border, 12.0));
        column![intro, bar, list, row![space::horizontal(), go]].spacing(14).into()
    }

    fn import_apps(&self, t: Tokens) -> El<'_> {
        let intro = column![
            text("Bring in other Polaris and T3 Code data").size(t.s(24.0)),
            text("Projects and threads from other Polaris instances, T3 Code and OpenCode's database. Sources are only read; importing again only adds what is new.").size(t.s(14.0)).color(t.muted_foreground),
        ]
        .spacing(10);
        let small = |label: &'static str, msg: Option<Msg>| button(text(label).size(t.s(13.0))).on_press_maybe(msg).padding([6, 12]).flat(Some(t.accent), t.border, t.foreground, 8.0);
        let mut list = Column::new().spacing(8);
        for s in &self.sources {
            let logo: El<'_> = match s.kind {
                polaris_core::import::Kind::OpenCode => provider_logo("opencode", t.s(16.0), t),
                _ => crate::icons::logo(t.s(18.0), false).into(),
            };
            let kind = s.label.split(" · ").next().unwrap_or(&s.label).to_owned();
            list = list.push(
                container(
                    row![
                        logo,
                        column![text(kind).size(t.s(14.0)), text(s.path.display().to_string()).size(t.s(11.0)).color(t.muted_foreground).font(crate::uifont::code_font())].spacing(3).width(Length::Fill),
                        small("Import", (!self.importing).then(|| Msg::Import(vec![s.clone()]))),
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .padding([12, 16])
                .width(Length::Fill)
                .style(move |_| surface(t.card, t.border, 12.0)),
            );
        }
        if self.sources.is_empty() {
            list = list.push(note(t, "Nothing was found in the usual places. Choose a folder to look elsewhere."));
        }
        let actions = row![
            space::horizontal(),
            small("Choose folder…", (!self.importing).then_some(Msg::ImportPick)),
            small("Import all", (!self.importing && !self.sources.is_empty()).then(|| Msg::Import(self.sources.clone()))),
        ]
        .spacing(8);
        let _ = icon;
        column![intro, list, actions].spacing(14).into()
    }
}
