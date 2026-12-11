//! Times and durations. Instants are `i64` microseconds since 1970 throughout.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

pub const SEC: i64 = 1_000_000;
pub const MIN: i64 = 60 * SEC;
pub const HOUR: i64 = 60 * MIN;
pub const DAY: i64 = 24 * HOUR;

pub fn now() -> i64 {
    Timestamp::now().as_microsecond()
}

pub fn zoned(usec: i64) -> Option<ZonedDateTime> {
    let t = Timestamp::from_microsecond(usec).ok()?;
    Some(t.to_zoned_datetime(TimeZone::system()))
}

/// Formats an instant in local time, or "(unknown)" if it's out of range.
pub fn strftime(fmt: &str, usec: i64) -> String {
    match zoned(usec) {
        Some(z) => z.strftime(fmt).to_string(),
        None => "(unknown)".into(),
    }
}

pub fn from_civil(dt: DateTime) -> Option<i64> {
    let z = dt.to_zoned_datetime(TimeZone::system()).ok()?;
    Some(z.timestamp().as_microsecond())
}

pub fn date(usec: i64) -> Date {
    zoned(usec).map_or(Date::constant(1970, 1, 1), |z| z.date())
}

/// The local start of hour `h` of day `d`; hour 24 is the next midnight.
pub fn at_hour(d: Date, h: usize) -> i64 {
    if h >= 24 {
        return midnight(d.tomorrow().unwrap_or(d));
    }
    let t = Time::new(h as i8, 0, 0, 0).unwrap_or(Time::midnight());
    from_civil(d.to_datetime(t)).unwrap_or(0)
}

/// Local midnight starting `d`.
pub fn midnight(d: Date) -> i64 {
    from_civil(d.to_datetime(Time::midnight())).unwrap_or(0)
}

/// "3h 12m", "9d 4h", "42s".
pub fn human(usec: i64) -> String {
    let s = usec.max(0) / SEC;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86400 => format!("{}h {:02}m", s / 3600, s / 60 % 60),
        _ => format!("{}d {}h", s / 86400, s / 3600 % 24),
    }
}

/// "2 Dec 04:10", with the year when it isn't this one.
pub fn short(usec: i64, now: i64) -> String {
    let same = zoned(usec).map(|z| z.year()) == zoned(now).map(|z| z.year());
    strftime(
        if same {
            "%-d %b %H:%M"
        } else {
            "%-d %b %Y %H:%M"
        },
        usec,
    )
}

pub fn day_name(d: Date, now: i64) -> String {
    let today = date(now);
    if d == today {
        "Today".into()
    } else if today.yesterday().is_ok_and(|y| y == d) {
        "Yesterday".into()
    } else if d.year() == today.year() {
        d.strftime("%a %-d %b").to_string()
    } else {
        d.strftime("%a %-d %b %Y").to_string()
    }
}

/// "90s", "15m", "1h", "7d", "2w", "1y" in microseconds.
pub fn parse_span(s: &str) -> Option<i64> {
    let s = s.trim();
    let unit = s.chars().last()?;
    let n: i64 = s[..s.len() - unit.len_utf8()].trim().parse().ok()?;
    let unit = match unit {
        's' => SEC,
        'm' => MIN,
        'h' => HOUR,
        'd' => DAY,
        'w' => 7 * DAY,
        'y' => 365 * DAY,
        _ => return None,
    };
    n.checked_mul(unit).filter(|n| *n >= 0)
}

/// What the new commands accept: a span back from now, or anything `last` accepts.
pub fn parse_time(s: &str) -> Option<i64> {
    parse_span(s)
        .map(|d| now() - d)
        .or_else(|| parse_last_time(s))
}

/// The formats `wtmpdb last` accepts, with strptime's leniency.
pub fn parse_last_time(s: &str) -> Option<i64> {
    let here = ZonedDateTime::now();
    let today = here.date();
    let dt = match s {
        "now" => return Some(here.timestamp().as_microsecond()),
        "today" => today.to_datetime(Time::midnight()),
        "yesterday" => today
            .checked_sub(1.day())
            .ok()?
            .to_datetime(Time::midnight()),
        "tomorrow" => today
            .checked_add(1.day())
            .ok()?
            .to_datetime(Time::midnight()),
        _ => parse_absolute(s, today)?,
    };
    from_civil(dt)
}

fn parse_absolute(s: &str, today: Date) -> Option<DateTime> {
    if s.len() == 14 && s.bytes().all(|b| b.is_ascii_digit()) {
        let n = |r: std::ops::Range<usize>| s[r].parse::<i16>().ok();
        let d = Date::new(n(0..4)?, n(4..6)? as i8, n(6..8)? as i8).ok()?;
        let t = Time::new(n(8..10)? as i8, n(10..12)? as i8, n(12..14)? as i8, 0).ok()?;
        return Some(d.to_datetime(t));
    }
    if !s.contains('-') {
        return Some(today.to_datetime(parse_clock(s)?));
    }
    let (d, t) = match s.split_once(char::is_whitespace) {
        Some((d, t)) => (d, parse_clock(t.trim_start())?),
        None => (s, Time::midnight()),
    };
    let p = numbers(d, '-')?;
    let &[y, m, d] = p.as_slice() else {
        return None;
    };
    let (m, d) = (i8::try_from(m).ok()?, i8::try_from(d).ok()?);
    Some(Date::new(y, m, d).ok()?.to_datetime(t))
}

fn parse_clock(s: &str) -> Option<Time> {
    let p = numbers(s, ':')?;
    let (h, m, s) = match *p.as_slice() {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s.min(59)),
        _ => return None,
    };
    Time::new(h as i8, m as i8, s as i8, 0).ok()
}

fn numbers(s: &str, sep: char) -> Option<Vec<i16>> {
    s.split(sep)
        .map(|p| {
            let ok = (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
            p.parse::<i16>().ok().filter(|_| ok)
        })
        .map(|n| n.filter(|n| sep == '-' || *n < 100))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn humans() {
        assert_eq!(human(42 * SEC), "42s");
        assert_eq!(human(59 * MIN), "59m");
        assert_eq!(human(3 * HOUR + 2 * MIN), "3h 02m");
        assert_eq!(human(9 * DAY + 4 * HOUR), "9d 4h");
        assert_eq!(human(-5), "0s");
    }

    #[test]
    fn spans() {
        assert_eq!(parse_span("7d"), Some(7 * DAY));
        assert_eq!(parse_span("1h"), Some(HOUR));
        for bad in ["", "d", "7", "7é", "-1d", "99999999999999d"] {
            assert_eq!(parse_span(bad), None, "{bad}");
        }
    }

    #[test]
    fn absolute() {
        let d = |s| parse_absolute(s, Date::constant(2026, 1, 2)).map(|d| d.to_string());
        assert_eq!(d("2026-02-03").as_deref(), Some("2026-02-03T00:00:00"));
        assert_eq!(d("2026-2-3 4:05").as_deref(), Some("2026-02-03T04:05:00"));
        assert_eq!(d("20260203040506").as_deref(), Some("2026-02-03T04:05:06"));
        assert_eq!(d("13:14").as_deref(), Some("2026-01-02T13:14:00"));
        for bad in [
            "",
            "x",
            "2026-13-01",
            "25:00",
            "2026-01",
            "300:00",
            "2026-260-01",
        ] {
            assert_eq!(d(bad), None, "{bad}");
        }
    }
}
