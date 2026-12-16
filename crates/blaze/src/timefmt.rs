//! Short, friendly times for the UI.

use std::time::SystemTime;

use chrono::{Datelike, NaiveDateTime};

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const WEEK: u64 = 7 * DAY;
const MONTH: u64 = 30 * DAY;
const YEAR: u64 = 365 * DAY;

/// Compact age for the project list: "just now", "5m ago", "3h ago", "2d ago", "1w ago".
pub fn ago_short(secs: u64) -> String {
    match secs {
        s if s < MINUTE => "just now".to_owned(),
        s if s < HOUR => format!("{}m ago", s / MINUTE),
        s if s < DAY => format!("{}h ago", s / HOUR),
        s if s < WEEK => format!("{}d ago", s / DAY),
        s if s < MONTH => format!("{}w ago", s / WEEK),
        s if s < YEAR => format!("{}mo ago", s / MONTH),
        s => format!("{}y ago", s / YEAR),
    }
}

/// Wordy age for the Add Project dialog: "2 days ago", "3 weeks ago", "last month".
pub fn ago_long(secs: u64) -> String {
    fn count(n: u64, unit: &str, last: &str) -> String {
        match n {
            1 if !last.is_empty() => last.to_owned(),
            1 => format!("1 {unit} ago"),
            n => format!("{n} {unit}s ago"),
        }
    }
    match secs {
        s if s < MINUTE => "just now".to_owned(),
        s if s < HOUR => count(s / MINUTE, "minute", ""),
        s if s < DAY => count(s / HOUR, "hour", ""),
        s if s < 2 * DAY => "yesterday".to_owned(),
        s if s < WEEK => count(s / DAY, "day", ""),
        s if s < MONTH => count(s / WEEK, "week", "last week"),
        s if s < YEAR => count(s / MONTH, "month", "last month"),
        s => count(s / YEAR, "year", "last year"),
    }
}

/// When a session was last active, for its meta line: "today 11:05", "yesterday", "4 Dec".
pub fn session_when(then: NaiveDateTime, now: NaiveDateTime) -> String {
    let (day, today) = (then.date(), now.date());
    if day >= today {
        format!("today {}", then.format("%H:%M"))
    } else if today.pred_opt() == Some(day) {
        "yesterday".to_owned()
    } else if day.year() == today.year() {
        format!("{} {}", day.day(), day.format("%b"))
    } else {
        format!("{} {} {}", day.day(), day.format("%b"), day.year())
    }
}

/// When a message was written: "today 11:05", "yesterday 09:30", "4 Dec 10:00",
/// "30 Dec 2025 10:00".
pub fn message_when(then: NaiveDateTime, now: NaiveDateTime) -> String {
    let (day, today) = (then.date(), now.date());
    let clock = then.format("%H:%M");
    if day >= today {
        format!("today {clock}")
    } else if today.pred_opt() == Some(day) {
        format!("yesterday {clock}")
    } else if day.year() == today.year() {
        format!("{} {} {clock}", day.day(), day.format("%b"))
    } else {
        format!("{} {} {} {clock}", day.day(), day.format("%b"), day.year())
    }
}

/// "started 14:32", for running sessions.
pub fn started(then: NaiveDateTime) -> String {
    format!("started {}", then.format("%H:%M"))
}

/// Seconds since `t` (0 if `t` is in the future).
pub fn secs_since(t: SystemTime) -> u64 {
    SystemTime::now()
        .duration_since(t)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `t` in local time.
pub fn local(t: SystemTime) -> NaiveDateTime {
    chrono::DateTime::<chrono::Local>::from(t).naive_local()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    const MIN: u64 = 60;
    const HOUR: u64 = 3600;
    const DAY: u64 = 86_400;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn short_ages() {
        let cases = [
            (0, "just now"),
            (59, "just now"),
            (MIN, "1m ago"),
            (59 * MIN, "59m ago"),
            (HOUR, "1h ago"),
            (23 * HOUR, "23h ago"),
            (DAY, "1d ago"),
            (6 * DAY, "6d ago"),
            (7 * DAY, "1w ago"),
            (29 * DAY, "4w ago"),
            (30 * DAY, "1mo ago"),
            (364 * DAY, "12mo ago"),
            (365 * DAY, "1y ago"),
        ];
        for (secs, want) in cases {
            assert_eq!(ago_short(secs), want, "{secs}s");
        }
    }

    #[test]
    fn long_ages() {
        let cases = [
            (30, "just now"),
            (MIN, "1 minute ago"),
            (5 * MIN, "5 minutes ago"),
            (HOUR, "1 hour ago"),
            (3 * HOUR, "3 hours ago"),
            (DAY, "yesterday"),
            (2 * DAY, "2 days ago"),
            (7 * DAY, "last week"),
            (21 * DAY, "3 weeks ago"),
            (30 * DAY, "last month"),
            (60 * DAY, "2 months ago"),
            (365 * DAY, "last year"),
            (730 * DAY, "2 years ago"),
        ];
        for (secs, want) in cases {
            assert_eq!(ago_long(secs), want, "{secs}s");
        }
    }

    #[test]
    fn session_when_by_calendar_day() {
        let now = at(2026, 12, 6, 15, 0);
        assert_eq!(session_when(at(2026, 12, 6, 11, 5), now), "today 11:05");
        assert_eq!(session_when(at(2026, 12, 6, 16, 0), now), "today 16:00");
        assert_eq!(session_when(at(2026, 12, 5, 23, 59), now), "yesterday");
        assert_eq!(session_when(at(2026, 12, 4, 10, 0), now), "4 Dec");
        assert_eq!(session_when(at(2025, 12, 30, 10, 0), now), "30 Dec 2025");
    }

    #[test]
    fn yesterday_just_after_midnight() {
        assert_eq!(
            session_when(at(2026, 12, 5, 23, 59), at(2026, 12, 6, 0, 1)),
            "yesterday"
        );
    }

    #[test]
    fn started_shows_the_clock_time() {
        assert_eq!(started(at(2026, 12, 6, 14, 32)), "started 14:32");
        assert_eq!(started(at(2026, 12, 6, 9, 5)), "started 09:05");
    }

    #[test]
    fn message_when_has_the_clock_time() {
        let now = at(2026, 12, 6, 15, 0);
        assert_eq!(message_when(at(2026, 12, 6, 11, 5), now), "today 11:05");
        assert_eq!(message_when(at(2026, 12, 5, 9, 30), now), "yesterday 09:30");
        assert_eq!(message_when(at(2026, 12, 4, 10, 0), now), "4 Dec 10:00");
        assert_eq!(
            message_when(at(2025, 12, 30, 10, 0), now),
            "30 Dec 2025 10:00"
        );
    }
}
