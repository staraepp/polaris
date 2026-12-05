//! "Last 30 days": the Electron dashboard's activity tile (`ActivityTile.tsx`)
//! ported to a canvas. One bar per day, filled from what the day cost (or used,
//! when nothing reported a price); the day under the pointer is read out above.

use crate::app::Msg;
use crate::theme::Tokens;
use iced::widget::canvas::{self, Frame, Geometry, Path, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use polaris_core::discord::{fmt_cost, fmt_tokens};
use polaris_core::model::UsageRecord;

pub const DAYS: usize = 30;
const CHART: f32 = 72.0;

/// (cost, tokens) for each of the last `n` days, oldest first.
pub fn days(log: &[UsageRecord], now: u64, n: usize) -> Vec<(f64, u64)> {
    let today = now / 86_400;
    let mut out = vec![(0.0, 0u64); n];
    for r in log {
        let age = today.saturating_sub(r.at / 86_400) as usize;
        if age < n {
            let d = &mut out[n - 1 - age];
            d.0 += r.cost_usd;
            d.1 += r.input_tokens + r.output_tokens;
        }
    }
    out
}

/// "Dec 5" for a day counted from the unix epoch (Howard Hinnant's civil-from-days).
pub fn day_label(day: u64) -> String {
    let z = day as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {d}", MONTHS[(m - 1) as usize])
}

pub struct Activity {
    pub days: Vec<(f64, u64)>,
    pub today: u64,
    pub t: Tokens,
}

impl Activity {
    pub const HEIGHT: f32 = 132.0;

    fn bar_at(x: f32, width: f32, n: usize) -> usize {
        ((x / width.max(1.0) * n as f32) as usize).min(n.saturating_sub(1))
    }
}

impl canvas::Program<Msg> for Activity {
    type State = Option<usize>;

    fn update(&self, hover: &mut Option<usize>, event: &iced::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Msg>> {
        if !matches!(event, iced::Event::Mouse(_)) {
            return None;
        }
        let over = cursor.position_in(bounds).filter(|p| p.y > 34.0).map(|p| Self::bar_at(p.x, bounds.width, self.days.len()));
        if *hover == over {
            return None;
        }
        *hover = over;
        Some(canvas::Action::request_redraw())
    }

    fn draw(&self, hover: &Option<usize>, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let t = self.t;
        let mut f = Frame::new(renderer, bounds.size());
        let n = self.days.len().max(1);
        let priced = self.days.iter().any(|d| d.0 > 0.0);
        let value = |d: &(f64, u64)| if priced { d.0 } else { d.1 as f64 };
        let show = |v: f64| if priced { fmt_cost(v) } else { fmt_tokens(v as u64) };
        let peak = self.days.iter().map(value).fold(0.0, f64::max);
        let total: f64 = self.days.iter().map(value).sum();
        let unit = if priced { "spent" } else { "tokens" };

        let label = |content: String, x: f32, y: f32, size: f32, color: Color| Text {
            content,
            position: Point::new(x, y),
            color,
            size: size.into(),
            font: crate::uifont::current(),
            ..Text::default()
        };
        let big = show(hover.and_then(|i| self.days.get(i)).map_or(total, value));
        let note = match hover {
            Some(i) => format!("{unit} on {}", day_label(self.today + 1 + *i as u64 - n as u64)),
            None => format!("{unit} over {n} days"),
        };
        let big_size = t.s(20.0);
        let note_x = big.chars().count() as f32 * big_size * 0.6 + 12.0;
        f.fill_text(label(big, 0.0, 0.0, big_size, t.foreground));
        f.fill_text(label(note, note_x, big_size * 0.42, t.s(12.0), t.muted_foreground));

        let top = 36.0;
        let gap = if n > 90 { 0.5 } else { 4.0 };
        let w = ((bounds.width - gap * (n - 1) as f32) / n as f32).max(1.0);
        for (i, d) in self.days.iter().enumerate() {
            let share = if peak > 0.0 { (value(d) / peak) as f32 } else { 0.0 };
            let h = (share * CHART).max(1.5);
            let mut color = if share > 0.0 {
                Color { a: if *hover == Some(i) { 1.0 } else { 0.7 }, ..t.primary }
            } else {
                crate::theme::edge(t.card, t.border)
            };
            if hover.is_some_and(|h| h != i) {
                color.a *= 0.5;
            }
            f.fill(&Path::rounded_rectangle(Point::new(i as f32 * (w + gap), top + CHART - h), Size::new(w, h), 2.0.into()), color);
        }
        let dates = top + CHART + 8.0;
        f.fill_text(label(day_label(self.today + 1 - n as u64), 0.0, dates, t.s(11.0), t.muted_foreground));
        let mut last = label(day_label(self.today), bounds.width, dates, t.s(11.0), t.muted_foreground);
        last.align_x = iced::alignment::Horizontal::Right.into();
        f.fill_text(last);
        vec![f.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polaris_core::model::ProviderKind;

    #[test]
    fn buckets_by_day_and_names_them() {
        let rec = |at| UsageRecord { at, project_id: "p".into(), provider: ProviderKind::Claude, model: "m".into(), cost_usd: 1.0, input_tokens: 2, output_tokens: 3 };
        let now = 100 * 86_400 + 5;
        let d = days(&[rec(now), rec(now - 86_400), rec(now - 40 * 86_400)], now, DAYS);
        assert_eq!((d.len(), d[29], d[28], d[0]), (30, (1.0, 5), (1.0, 5), (0.0, 0)));
        assert_eq!(day_label(0), "Jan 1");
        assert_eq!(day_label(20_792), "Dec 5");
    }
}
