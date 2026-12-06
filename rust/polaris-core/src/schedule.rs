//! Scheduled tasks: a prompt run on a timetable while the app is open. The
//! timing rules follow the Electron server's `scheduledTasks/Schedule.ts`.

use crate::catalog::Access;
use crate::model::ProviderKind;
use serde::{Deserialize, Serialize};

const DAY: u64 = 86_400;
pub const MIN_INTERVAL: u64 = 60;
/// How late a fixed-time run may fire before it counts as missed (a short
/// sleep fires; an app opened hours later waits for the next slot).
pub const MISSED_GRACE: u64 = 600;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Schedule {
    Interval { every_secs: u64 },
    /// Local wall-clock time. Weekdays are 0 = Sunday; empty means every day.
    FixedTime { minutes: u32, weekdays: Vec<u8> },
}

impl Schedule {
    /// The first run after `from`. `offset` is local time minus UTC, seconds.
    pub fn next_after(&self, from: u64, offset: i64) -> Option<u64> {
        match self {
            Schedule::Interval { every_secs } => Some(from + (*every_secs).max(MIN_INTERVAL)),
            Schedule::FixedTime { minutes, weekdays } => {
                if *minutes >= 24 * 60 {
                    return None;
                }
                let local = from.saturating_add_signed(offset);
                let midnight = local - local % DAY;
                (0..=7).map(|d| midnight + d * DAY + u64::from(*minutes) * 60).find(|at| {
                    // 1970-01-01 was a Thursday.
                    let weekday = ((at / DAY + 4) % 7) as u8;
                    *at > local && (weekdays.is_empty() || weekdays.contains(&weekday))
                })
                .map(|l| l.saturating_add_signed(-offset))
            }
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Schedule::Interval { every_secs } => {
                let s = (*every_secs).max(MIN_INTERVAL);
                let (n, unit) = if s % DAY == 0 { (s / DAY, "day") } else if s % 3600 == 0 { (s / 3600, "hour") } else { (s / 60, "minute") };
                if n == 1 { format!("Every {unit}") } else { format!("Every {n} {unit}s") }
            }
            Schedule::FixedTime { minutes, weekdays } => {
                let mut days = weekdays.clone();
                days.sort_unstable();
                days.dedup();
                let when = match days.as_slice() {
                    [] => "every day".to_owned(),
                    d if d.len() == 7 => "every day".to_owned(),
                    [1, 2, 3, 4, 5] => "every weekday".to_owned(),
                    d => format!("on {}", d.iter().filter_map(|d| WEEKDAYS.get(usize::from(*d))).copied().collect::<Vec<_>>().join(", ")),
                };
                format!("At {:02}:{:02} {when}", minutes / 60, minutes % 60)
            }
        }
    }
}

pub const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// "9:30" or "09:30" as minutes after midnight.
pub fn parse_time(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    #[default]
    Never,
    Running,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub enabled: bool,
    pub schedule: Schedule,
    pub project_id: String,
    pub provider: ProviderKind,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub access: Access,
    /// Keep talking in one thread instead of opening a new one each run.
    #[serde(default)]
    pub same_thread: bool,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub next_run_at: Option<u64>,
    #[serde(default)]
    pub last_run_at: Option<u64>,
    #[serde(default)]
    pub last_status: RunStatus,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub run_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Wait,
    Run,
    /// Too late for a fixed time: move to the next slot without running.
    Skip,
}

impl Task {
    pub fn due(&self, now: u64) -> Due {
        match self.next_run_at {
            Some(at) if self.enabled && at <= now => {
                let missed = matches!(self.schedule, Schedule::FixedTime { .. }) && now - at > MISSED_GRACE;
                if missed { Due::Skip } else { Due::Run }
            }
            _ => Due::Wait,
        }
    }

    pub fn reschedule(&mut self, now: u64, offset: i64) {
        self.next_run_at = if self.enabled { self.schedule.next_after(now, offset) } else { None };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Thursday 1970-01-08 10:00 UTC.
    const NOW: u64 = 7 * DAY + 10 * 3600;

    #[test]
    fn next_runs() {
        let fixed = |minutes, weekdays: &[u8]| Schedule::FixedTime { minutes, weekdays: weekdays.to_vec() };
        assert_eq!(fixed(11 * 60, &[]).next_after(NOW, 0), Some(7 * DAY + 11 * 3600));
        assert_eq!(fixed(9 * 60, &[]).next_after(NOW, 0), Some(8 * DAY + 9 * 3600));
        // Monday only.
        assert_eq!(fixed(9 * 60, &[1]).next_after(NOW, 0), Some(11 * DAY + 9 * 3600));
        // 09:00 at UTC+2 is 07:00 UTC.
        assert_eq!(fixed(9 * 60, &[]).next_after(NOW, 7200), Some(8 * DAY + 7 * 3600));
        assert_eq!(Schedule::Interval { every_secs: 5 }.next_after(NOW, 0), Some(NOW + 60));
        assert_eq!(fixed(570, &[1, 2, 3, 4, 5]).describe(), "At 09:30 every weekday");
        assert_eq!(Schedule::Interval { every_secs: 7200 }.describe(), "Every 2 hours");
        assert_eq!((parse_time("9:05"), parse_time("24:00"), parse_time("9")), (Some(545), None, None));
    }

    #[test]
    fn missed_fixed_times_wait_for_the_next_slot() {
        let mut t = Task {
            id: "t".into(), title: "t".into(), prompt: "p".into(), enabled: true,
            schedule: Schedule::FixedTime { minutes: 600, weekdays: vec![] },
            project_id: "p".into(), provider: ProviderKind::Claude, model: None, access: Access::Auto,
            same_thread: false, thread_id: None, next_run_at: Some(NOW), last_run_at: None,
            last_status: RunStatus::Never, last_error: None, run_count: 0,
        };
        assert_eq!(t.due(NOW + 30), Due::Run);
        assert_eq!(t.due(NOW + 3600), Due::Skip);
        t.schedule = Schedule::Interval { every_secs: 60 };
        assert_eq!(t.due(NOW + 3600), Due::Run);
        t.enabled = false;
        assert_eq!(t.due(NOW + 3600), Due::Wait);
        t.reschedule(NOW, 0);
        assert_eq!(t.next_run_at, None);
    }
}
