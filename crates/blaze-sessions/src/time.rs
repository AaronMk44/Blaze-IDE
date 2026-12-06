//! Parsing the RFC 3339 timestamps in session files (e.g. `2026-11-30T09:15:02.120Z`).

/// Milliseconds since the Unix epoch, or `None` if `s` isn't an RFC 3339 timestamp.
pub fn parse_timestamp_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let part = s.get(from..to)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, min, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }

    // Optional fraction: keep milliseconds, ignore extra digits.
    let mut i = 19;
    let mut millis = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digits = &s[start..i];
        if digits.is_empty() {
            return None;
        }
        let ms3: String = digits.chars().chain("00".chars()).take(3).collect();
        millis = ms3.parse::<i64>().ok()?;
    }

    // Zone: "Z" or "+hh:mm" / "-hh:mm".
    let offset_min = match &s[i..] {
        "Z" | "z" => 0,
        zone if zone.len() == 6 && (zone.starts_with('+') || zone.starts_with('-')) => {
            let h = num(i + 1, i + 3)?;
            let m = num(i + 4, i + 6)?;
            if b[i + 3] != b':' {
                return None;
            }
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            sign * (h * 60 + m)
        }
        _ => return None,
    };

    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3_600 + min * 60 + sec - offset_min * 60;
    Some(secs * 1_000 + millis)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch() {
        assert_eq!(parse_timestamp_ms("1970-01-01T00:00:00Z"), Some(0));
    }

    #[test]
    fn utc_with_millis() {
        assert_eq!(
            parse_timestamp_ms("2026-11-30T09:15:02.120Z"),
            Some(1_796_030_102_120)
        );
    }

    #[test]
    fn leap_day_and_more_digits() {
        assert_eq!(
            parse_timestamp_ms("2000-02-29T23:59:59.999999Z"),
            Some(951_868_799_999)
        );
    }

    #[test]
    fn offset() {
        assert_eq!(
            parse_timestamp_ms("2026-11-30T09:15:02+02:00"),
            Some(1_796_022_902_000)
        );
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_timestamp_ms(""), None);
        assert_eq!(parse_timestamp_ms("yesterday"), None);
        assert_eq!(parse_timestamp_ms("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_timestamp_ms("2026-11-30 09:15:02"), None);
    }
}
