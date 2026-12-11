//! Statistics over a stretch of time. Sessions and boots count in the stretch
//! they started in, so adjacent stretches never count one twice.

use crate::model::{End, History, Range, Session};
use crate::when::{self, DAY, HOUR, MIN};
use jiff::civil::Date;
use std::collections::BTreeMap;

pub struct Stats<'a> {
    pub range: Range,
    pub sessions: Vec<&'a Session>,
    pub users: usize,
    /// Logins by weekday (Monday first) and hour, in local time.
    pub heat: [[u32; 24]; 7],
    pub median: Option<i64>,
    pub longest_up: Option<i64>,
    pub uptime: Option<Uptime>,
    pub boots: usize,
    pub crashes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Uptime {
    pub share: f64,
    /// A crash hides the real figure; this is the least it could be.
    pub at_least: bool,
}

impl<'a> Stats<'a> {
    pub fn new(h: &'a History, range: Range) -> Stats<'a> {
        let sessions: Vec<_> = h.sessions.iter().filter(|s| range.has(s.start)).collect();
        let mut heat = [[0; 24]; 7];
        for z in sessions.iter().filter_map(|s| when::zoned(s.start)) {
            let day = z.weekday().to_monday_zero_offset() as usize;
            heat[day][z.hour() as usize] += 1;
        }
        let users: std::collections::HashSet<_> = sessions.iter().map(|s| &s.user).collect();
        let started = || h.boots.iter().filter(|b| range.has(b.start));
        Stats {
            range,
            users: users.len(),
            heat,
            median: median(
                sessions
                    .iter()
                    .filter_map(|s| s.end.time().map(|t| (t - s.start).max(0)))
                    .collect(),
            ),
            longest_up: started().map(|b| b.until(h.now) - b.start).max(),
            uptime: uptime(h, range),
            boots: started().count(),
            crashes: started().filter(|b| b.end == End::Crash).count(),
            sessions,
        }
    }

    /// The busiest weekday and hour.
    pub fn busiest(&self) -> Option<(usize, usize)> {
        let (mut best, mut at) = (0, None);
        for (d, hours) in self.heat.iter().enumerate() {
            for (h, n) in hours.iter().enumerate() {
                if *n > best {
                    (best, at) = (*n, Some((d, h)));
                }
            }
        }
        at
    }
}

pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const WEEKDAYS_LONG: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn median(mut v: Vec<i64>) -> Option<i64> {
    v.sort_unstable();
    match v.len() {
        0 => None,
        n if n % 2 == 1 => Some(v[n / 2]),
        n => Some(i64::midpoint(v[n / 2 - 1], v[n / 2])),
    }
}

/// Total time covered by intervals, counting overlaps once.
pub fn union(mut v: Vec<(i64, i64)>) -> i64 {
    v.sort_unstable();
    let (mut total, mut reach) = (0, i64::MIN);
    for (a, b) in v {
        let a = a.max(reach);
        if b > a {
            total += b - a;
            reach = b;
        }
    }
    total
}

fn uptime(h: &History, range: Range) -> Option<Uptime> {
    let r = range.clip(h);
    if h.boots.is_empty() || r.to <= r.from {
        return None;
    }
    let spans = h
        .boots
        .iter()
        .map(|b| (b.start.max(r.from), b.until(h.now).min(r.to)))
        .collect();
    let at_least = h.boots.iter().enumerate().any(|(i, b)| {
        let next = if i == 0 { h.now } else { h.boots[i - 1].start };
        b.end == End::Crash && next > r.from && b.start < r.to
    });
    Some(Uptime {
        share: union(spans) as f64 / (r.to - r.from) as f64,
        at_least,
    })
}

/// Time logged in, with simultaneous sessions counted once.
pub fn time_logged_in<'a>(sessions: impl Iterator<Item = &'a Session>, now: i64) -> i64 {
    union(
        sessions
            .filter_map(|s| Some((s.start, s.end.until(now)?)))
            .collect(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    User,
    Host,
    Service,
    Hour,
    Weekday,
    Kernel,
}

impl By {
    pub const ALL: [By; 6] = [
        By::User,
        By::Host,
        By::Service,
        By::Hour,
        By::Weekday,
        By::Kernel,
    ];

    pub fn name(self) -> &'static str {
        match self {
            By::User => "user",
            By::Host => "source",
            By::Service => "service",
            By::Hour => "hour",
            By::Weekday => "weekday",
            By::Kernel => "kernel",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rank {
    pub key: String,
    pub count: usize,
    pub time: i64,
    pub before: Option<usize>,
}

/// Counts sessions (or boots, for kernels). Hours and weekdays keep their order.
pub fn rank(h: &History, range: Range, by: By, pass: &dyn Fn(&Session) -> bool) -> Vec<Rank> {
    let prev = range.previous(h);
    type Group = (usize, usize, Vec<(i64, i64)>);
    let mut groups: BTreeMap<(usize, String), Group> = BTreeMap::new();
    let mut add = |key: (usize, String), start: i64, end: Option<i64>| {
        let current = range.has(start);
        if !current && !prev.is_some_and(|p| p.has(start)) {
            return;
        }
        let g = groups.entry(key).or_default();
        if current {
            g.0 += 1;
            g.2.extend(end.map(|e| (start, e)));
        } else {
            g.1 += 1;
        }
    };
    if by == By::Kernel {
        for b in &h.boots {
            add((0, b.kernel.clone()), b.start, Some(b.until(h.now)));
        }
    } else {
        for s in h.sessions.iter().filter(|s| pass(s)) {
            let z = when::zoned(s.start);
            let key = match by {
                By::User => (0, s.user.clone()),
                By::Host => (0, s.from().to_owned()),
                By::Hour => {
                    let n = z.map_or(0, |z| z.hour() as usize);
                    (n, format!("{n:02}:00"))
                }
                By::Weekday => {
                    let n = z.map_or(0, |z| z.weekday().to_monday_zero_offset() as usize);
                    (n, WEEKDAYS_LONG[n].to_owned())
                }
                _ => (0, s.via().to_owned()),
            };
            add(key, s.start, s.end.until(h.now));
        }
    }
    let mut out: Vec<Rank> = groups
        .into_iter()
        .map(|((_, key), (count, before, spans))| Rank {
            key,
            count,
            time: union(spans),
            before: prev.map(|_| before),
        })
        .collect();
    if !matches!(by, By::Hour | By::Weekday) {
        out.sort_by_key(|r| std::cmp::Reverse(r.count));
    }
    out
}

/// Logins on each local day of the range, with empty days included.
pub fn per_day(h: &History, range: Range, sessions: &[&Session]) -> Vec<(Date, u32)> {
    let r = range.clip(h);
    let mut n: BTreeMap<Date, u32> = BTreeMap::new();
    for s in sessions {
        *n.entry(when::date(s.start)).or_default() += 1;
    }
    let mut out = Vec::new();
    let (mut d, last) = (when::date(r.from), when::date((r.to - 1).max(r.from)));
    while d <= last && out.len() < 36600 {
        out.push((d, n.get(&d).copied().unwrap_or(0)));
        match d.tomorrow() {
            Ok(t) => d = t,
            Err(_) => break,
        }
    }
    out
}

/// Logins by local hour on each day of the range.
pub fn day_hours(h: &History, range: Range, sessions: &[&Session]) -> Vec<(Date, [u32; 24])> {
    let mut by: BTreeMap<Date, [u32; 24]> = BTreeMap::new();
    for z in sessions.iter().filter_map(|s| when::zoned(s.start)) {
        by.entry(z.date()).or_insert([0; 24])[z.hour() as usize] += 1;
    }
    per_day(h, range, &[])
        .into_iter()
        .map(|(d, _)| (d, by.get(&d).copied().unwrap_or([0; 24])))
        .collect()
}

/// Logins by local weekday (Monday first) and hour.
pub fn week_hours(sessions: &[&Session]) -> [[u32; 24]; 7] {
    let mut heat = [[0; 24]; 7];
    for z in sessions.iter().filter_map(|s| when::zoned(s.start)) {
        heat[z.weekday().to_monday_zero_offset() as usize][z.hour() as usize] += 1;
    }
    heat
}

/// Session lengths: labels and counts.
pub fn lengths(sessions: &[&Session]) -> Vec<(&'static str, usize)> {
    const EDGES: [(&str, i64); 7] = [
        ("under 1m", MIN),
        ("1-5m", 5 * MIN),
        ("5-15m", 15 * MIN),
        ("15-60m", HOUR),
        ("1-4h", 4 * HOUR),
        ("4-12h", 12 * HOUR),
        ("over 12h", i64::MAX),
    ];
    let mut out: Vec<_> = EDGES.iter().map(|(l, _)| (*l, 0)).collect();
    for s in sessions {
        if let Some(t) = s.end.time() {
            let i = EDGES
                .iter()
                .position(|(_, e)| t - s.start < *e)
                .unwrap_or(6);
            out[i].1 += 1;
        }
    }
    out
}

pub struct Profile {
    pub sessions: usize,
    pub active: bool,
    pub time: i64,
    pub median: Option<i64>,
    pub via: Vec<Rank>,
    pub from: Vec<Rank>,
    pub heat: [[u32; 24]; 7],
    /// "Mon-Fri 08:00-18:00", given enough sessions to say.
    pub usually: Option<String>,
    /// Logins in each of the last 12 weeks, oldest first.
    pub weeks: [u32; 12],
    /// Days in a row with a login, up to today or yesterday.
    pub streak: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,
}

pub fn profile(h: &History, range: Range, user: &str) -> Profile {
    let all: Vec<_> = h.sessions.iter().filter(|s| s.user == user).collect();
    let st = Stats::new(h, range);
    let mine: Vec<_> = st
        .sessions
        .iter()
        .copied()
        .filter(|s| s.user == user)
        .collect();
    let mut heat = [[0; 24]; 7];
    for z in mine.iter().filter_map(|s| when::zoned(s.start)) {
        heat[z.weekday().to_monday_zero_offset() as usize][z.hour() as usize] += 1;
    }
    let mut weeks = [0; 12];
    for s in &all {
        let ago = (h.now - s.start).max(0) / (7 * DAY);
        if ago < 12 {
            weeks[11 - ago as usize] += 1;
        }
    }
    let days: std::collections::BTreeSet<_> = all.iter().map(|s| when::date(s.start)).collect();
    let mut day = when::date(h.now);
    if !days.contains(&day) {
        day = day.yesterday().unwrap_or(day);
    }
    let mut streak = 0;
    while days.contains(&day) {
        streak += 1;
        match day.yesterday() {
            Ok(y) => day = y,
            Err(_) => break,
        }
    }
    let is_mine = |s: &Session| s.user == user;
    let only = |by| {
        let mut v = rank(h, range, by, &is_mine);
        v.retain(|r| r.count > 0);
        v
    };
    Profile {
        sessions: mine.len(),
        active: all.iter().any(|s| s.end == End::Open),
        time: time_logged_in(mine.iter().copied(), h.now),
        median: median(
            mine.iter()
                .filter_map(|s| s.end.time().map(|t| (t - s.start).max(0)))
                .collect(),
        ),
        via: only(By::Service),
        from: only(By::Host),
        usually: usually(&heat),
        heat,
        weeks,
        streak,
        first: all.iter().map(|s| s.start).min(),
        last: all.iter().map(|s| s.start).max(),
    }
}

fn usually(heat: &[[u32; 24]; 7]) -> Option<String> {
    let days: Vec<u32> = heat.iter().map(|d| d.iter().sum()).collect();
    let total: u32 = days.iter().sum();
    if total < 10 {
        return None;
    }
    // Days with at least half an even share, and the shortest stretch of hours
    // holding four fifths of logins.
    let on: Vec<usize> = (0..7).filter(|d| days[*d] * 14 >= total).collect();
    let runs = on.windows(2).all(|w| w[1] == w[0] + 1);
    let days = match (on.len(), runs) {
        (7, _) => "Every day".to_owned(),
        (n, true) if n > 1 => format!("{}-{}", WEEKDAYS[on[0]], WEEKDAYS[on[n - 1]]),
        _ => on
            .iter()
            .map(|d| WEEKDAYS[*d])
            .collect::<Vec<_>>()
            .join(", "),
    };
    let hours: Vec<u32> = (0..24).map(|h| heat.iter().map(|d| d[h]).sum()).collect();
    let (start, len) = (1..=24)
        .flat_map(|len| (0..24).map(move |s| (s, len)))
        .find(|(s, len)| (0..*len).map(|i| hours[(s + i) % 24]).sum::<u32>() * 5 >= total * 4)?;
    Some(format!("{days} {start:02}:00-{:02}:00", (start + len) % 24))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::row;

    #[test]
    fn overlaps_count_once() {
        assert_eq!(union(vec![(0, 10), (5, 12), (20, 30), (21, 22)]), 22);
        assert_eq!(union(vec![(5, 1)]), 0);
        assert_eq!(union(vec![]), 0);
    }

    #[test]
    fn medians() {
        assert_eq!(median(vec![]), None);
        assert_eq!(median(vec![3, 1, 2]), Some(2));
        assert_eq!(median(vec![1, 2, 3, 10]), Some(2));
    }

    #[test]
    fn uptime_counts_gaps() {
        let rows = [
            row(1, "reboot", 60 * HOUR, None),
            row(1, "reboot", 0, Some(40 * HOUR)),
        ];
        let h = History::new(&rows, 100 * HOUR);
        let u = Stats::new(&h, Range::ALL).uptime.unwrap();
        assert_eq!(
            u,
            Uptime {
                share: 0.8,
                at_least: false
            }
        );
    }

    #[test]
    fn a_crash_makes_uptime_a_lower_bound() {
        let rows = [
            row(1, "reboot", 60 * HOUR, None),
            row(3, "a", 10 * HOUR, Some(20 * HOUR)),
            row(1, "reboot", 0, None),
        ];
        let h = History::new(&rows, 100 * HOUR);
        let u = Stats::new(&h, Range::ALL).uptime.unwrap();
        assert_eq!(
            u,
            Uptime {
                share: 0.6,
                at_least: true
            }
        );
        // The crash was over before this range began.
        let late = Range {
            from: 70 * HOUR,
            to: i64::MAX,
        };
        assert_eq!(
            uptime(&h, late),
            Some(Uptime {
                share: 1.0,
                at_least: false
            })
        );
    }

    #[test]
    fn rank_compares_with_the_previous_period() {
        let d = |n: i64| n * DAY;
        let rows = [
            row(3, "a", d(19), None),
            row(3, "a", d(12), None),
            row(3, "b", d(11), None),
            row(3, "b", d(1), None),
        ];
        let h = History::new(&rows, d(20));
        let r = rank(&h, Range::last(d(7), h.now), By::User, &|_| true);
        assert_eq!(
            r[0],
            Rank {
                key: "a".into(),
                count: 1,
                time: d(1),
                before: Some(1)
            }
        );
        assert_eq!(r[1].before, Some(1));
        let all = rank(&h, Range::ALL, By::User, &|_| true);
        assert_eq!(all[0].before, None);
    }

    #[test]
    fn days_without_logins_are_listed() {
        let h = History::new(
            &[row(3, "a", 10 * DAY, None), row(3, "a", 2 * DAY, None)],
            11 * DAY,
        );
        let st = Stats::new(&h, Range::ALL);
        let days = per_day(&h, Range::ALL, &st.sessions);
        assert!(days.len() >= 9);
        assert_eq!(days.iter().map(|d| d.1).sum::<u32>(), 2);
    }

    #[test]
    fn usual_hours_can_span_midnight() {
        let mut heat = [[0; 24]; 7];
        heat.iter_mut().for_each(|d| (d[23], d[0]) = (3, 3));
        assert_eq!(usually(&heat).as_deref(), Some("Every day 23:00-01:00"));
    }
}
