//! Settling and snoozing, after `client-runtime/state/threadSettled.ts`.
//!
//! A thread sits in the inbox until it is *settled* (done: by hand, or after
//! some quiet days) or *snoozed* (hidden until a wake time). Anything new
//! happening in it brings it back.

use crate::model::Thread;

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
const EVENING_HOUR: u64 = 18;
const MORNING_HOUR: u64 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Active,
    Snoozed,
    Settled,
}

/// Where a thread belongs. `auto_days` is the quiet time after which it
/// settles by itself (0 = never).
pub fn place(t: &Thread, now: u64, auto_days: u32, running: bool) -> Place {
    // A turn that finished after the snooze raises the thread's hand.
    let woken = t.snoozed_at.is_some_and(|at| t.updated_at > at);
    if t.snoozed_until.is_some_and(|until| until > now) && !woken {
        return Place::Snoozed;
    }
    if running {
        return Place::Active;
    }
    match t.settled {
        Some(true) => Place::Settled,
        Some(false) => Place::Active,
        None if auto_days > 0 && !t.messages.is_empty() && now.saturating_sub(t.updated_at) > u64::from(auto_days) * DAY => Place::Settled,
        None => Place::Active,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub label: &'static str,
    pub until: u64,
}

/// The "snooze until" choices. `offset` is local time minus UTC, in seconds.
pub fn presets(now: u64, offset: i64) -> Vec<Preset> {
    let local = now.saturating_add_signed(offset);
    let midnight = local - local % DAY;
    let utc = |l: u64| l.saturating_add_signed(-offset);
    let mut out = vec![Preset { label: "In 1 hour", until: now + HOUR }, Preset { label: "In 3 hours", until: now + 3 * HOUR }];
    let evening = midnight + EVENING_HOUR * HOUR;
    if evening > local + HOUR {
        out.push(Preset { label: "This evening", until: utc(evening) });
    }
    let tomorrow = midnight + DAY + MORNING_HOUR * HOUR;
    out.push(Preset { label: "Tomorrow", until: utc(tomorrow) });
    // 1970-01-01 was a Thursday; 0 = Sunday.
    let weekday = (local / DAY + 4) % 7;
    let to_monday = match (8 - weekday) % 7 {
        0 => 7,
        n => n,
    };
    let next_week = midnight + to_monday * DAY + MORNING_HOUR * HOUR;
    if next_week != tomorrow {
        out.push(Preset { label: "Next week", until: utc(next_week) });
    }
    out
}

/// Local time minus UTC in seconds, as the system's `date` reports it.
pub fn local_offset() -> i64 {
    std::process::Command::new("date").arg("+%z").output().ok().and_then(|o| parse_offset(String::from_utf8_lossy(&o.stdout).trim())).unwrap_or(0)
}

fn parse_offset(s: &str) -> Option<i64> {
    if s.len() != 5 {
        return None;
    }
    let sign = match &s[..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let h: i64 = s[1..3].parse().ok()?;
    let m: i64 = s[3..].parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// "9:00 AM", with the weekday when it is not today.
pub fn when_label(until: u64, now: u64, offset: i64) -> String {
    let (u, n) = (until.saturating_add_signed(offset), now.saturating_add_signed(offset));
    let (h, m) = (u % DAY / HOUR, u % HOUR / 60);
    let time = format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" });
    if u / DAY == n / DAY {
        time
    } else {
        const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        format!("{} {time}", DAYS[((u / DAY + 4) % 7) as usize])
    }
}

/// Compact "wakes in" label: "5m", "3h", "2d". Rounds up, never "0m".
pub fn wake_label(until: u64, now: u64) -> String {
    let left = until.saturating_sub(now);
    match left {
        0 => "now".into(),
        s if s < HOUR => format!("{}m", s.div_ceil(60)),
        s if s < DAY => format!("{}h", s.div_ceil(HOUR)),
        s => format!("{}d", s.div_ceil(DAY)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Message, ProviderKind};

    fn thread(updated_at: u64) -> Thread {
        let mut t = Thread::new("t".into(), "p".into(), ProviderKind::Claude, "x".into(), updated_at);
        t.messages.push(Message::User { text: "hi".into(), attachments: vec![] });
        t
    }

    #[test]
    fn quiet_threads_settle_and_overrides_win() {
        let now = 100 * DAY;
        let mut t = thread(now - 4 * DAY);
        assert_eq!(place(&t, now, 3, false), Place::Settled);
        assert_eq!(place(&t, now, 0, false), Place::Active);
        assert_eq!(place(&t, now, 3, true), Place::Active);
        t.settled = Some(false);
        assert_eq!(place(&t, now, 3, false), Place::Active);
        t.updated_at = now;
        t.settled = Some(true);
        assert_eq!(place(&t, now, 3, false), Place::Settled);
    }

    #[test]
    fn snooze_hides_until_it_wakes_or_something_happens() {
        let now = 100 * DAY;
        let mut t = thread(now - 10);
        (t.snoozed_at, t.snoozed_until) = (Some(now), Some(now + HOUR));
        assert_eq!(place(&t, now, 3, false), Place::Snoozed);
        assert_eq!(place(&t, now + HOUR, 3, false), Place::Active);
        t.updated_at = now + 5;
        assert_eq!(place(&t, now + 6, 3, false), Place::Active);
    }

    #[test]
    fn presets_follow_the_local_calendar() {
        // Day 3 of the epoch is a Sunday: "Next week" is "Tomorrow" and is left out.
        let sunday_noon = 3 * DAY + 12 * HOUR;
        let labels: Vec<_> = presets(sunday_noon, 0).iter().map(|p| p.label).collect();
        assert_eq!(labels, ["In 1 hour", "In 3 hours", "This evening", "Tomorrow"]);
        let monday_night = 4 * DAY + 20 * HOUR;
        let p = presets(monday_night - 7200, 7200);
        assert_eq!(p.last().unwrap().until, 11 * DAY + 9 * HOUR - 7200);
        assert_eq!(parse_offset("-0330"), Some(-12_600));
        assert_eq!(wake_label(61, 0), "2m");
    }
}
