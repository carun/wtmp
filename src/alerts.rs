//! Things worth a second look. These are hints, not intrusion detection.

use crate::model::{End, History, Range, Session};
use crate::when::{self, DAY};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    RootSsh,
    Crash,
    NewUser,
    NewSource,
    OddHours,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::RootSsh,
        Kind::Crash,
        Kind::NewUser,
        Kind::NewSource,
        Kind::OddHours,
    ];

    /// The name used in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Kind::RootSsh => "root_ssh",
            Kind::Crash => "crash",
            Kind::NewUser => "new_user",
            Kind::NewSource => "new_source",
            Kind::OddHours => "odd_hours",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::RootSsh => "root logins over SSH",
            Kind::Crash => "crashes",
            Kind::NewUser => "first login by a user",
            Kind::NewSource => "first login from a source",
            Kind::OddHours => "logins at unusual hours",
        }
    }
    pub fn serious(self) -> bool {
        matches!(self, Kind::RootSsh | Kind::Crash)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules([bool; 5]);

impl Default for Rules {
    fn default() -> Self {
        Rules([true; 5])
    }
}

impl Rules {
    pub fn on(&self, k: Kind) -> bool {
        self.0[k as usize]
    }
    pub fn set(&mut self, k: Kind, on: bool) {
        self.0[k as usize] = on;
    }
}

#[derive(Debug, Clone)]
pub struct Alert {
    pub kind: Kind,
    pub time: i64,
    pub text: String,
    /// The filter that shows it in Sessions; `None` means look at Boots.
    pub filter: Option<String>,
}

/// "First ever" only means something once there's some history to compare with.
const SETTLING: i64 = 7 * DAY;
const ENOUGH_LOGINS: usize = 30;

/// Serious ones first, then newest first. A session raises at most one alert, the most serious.
pub fn find(h: &History, range: Range, rules: &Rules) -> Vec<Alert> {
    let mut out = Vec::new();
    let settled = h.begins.unwrap_or(h.now) + SETTLING;

    let mut hours: HashMap<&str, [usize; 24]> = HashMap::new();
    for s in &h.sessions {
        hours.entry(&s.user).or_default()[hour(s)] += 1;
    }

    let (mut users, mut sources) = (HashSet::new(), HashSet::new());
    for s in h.sessions.iter().rev() {
        let new_user = users.insert(s.user.as_str());
        let new_source = s.remote() && sources.insert(s.host.as_str());
        if !range.has(s.start) {
            continue;
        }
        let kinds = [
            (Kind::RootSsh, s.user == "root" && s.service.contains("ssh")),
            (Kind::NewUser, new_user && s.start > settled),
            (Kind::NewSource, new_source && s.start > settled),
            (Kind::OddHours, odd(&hours[s.user.as_str()], hour(s))),
        ];
        let Some((kind, _)) = kinds.into_iter().find(|(k, hit)| *hit && rules.on(*k)) else {
            continue;
        };
        let who = match s.remote() {
            true => format!("{} from {}", s.user, s.from()),
            false => format!("{} on {}", s.user, s.tty),
        };
        let what = match kind {
            Kind::RootSsh => "Root login over SSH".to_owned(),
            Kind::NewUser => "First login by this user".to_owned(),
            Kind::NewSource => "First login from this address".to_owned(),
            _ => "Login at an unusual hour".to_owned(),
        };
        let at = when::strftime("%Y-%m-%d", s.start);
        out.push(Alert {
            kind,
            time: s.start,
            text: format!("{what}: {who}, {}", when::short(s.start, h.now)),
            filter: Some(format!("user:{} on:{at}", s.user)),
        });
    }
    if rules.on(Kind::Crash) {
        for b in h
            .boots
            .iter()
            .filter(|b| b.end == End::Crash && range.has(b.start))
        {
            out.push(Alert {
                kind: Kind::Crash,
                time: b.start,
                text: format!(
                    "Crash: the boot of {} has no shutdown record",
                    when::short(b.start, h.now)
                ),
                filter: None,
            });
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse((a.kind.serious(), a.time)));
    out
}

fn hour(s: &Session) -> usize {
    when::zoned(s.start).map_or(0, |z| z.hour() as usize)
}

/// Under 2% of this user's other logins fall within an hour of this one.
fn odd(hours: &[usize; 24], h: usize) -> bool {
    let total = hours.iter().sum::<usize>() - 1;
    let near = hours[h] + hours[(h + 1) % 24] + hours[(h + 23) % 24] - 1;
    total >= ENOUGH_LOGINS && near * 50 < total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::row;
    use crate::sqlite_ro::Row;
    use crate::when::HOUR;

    fn kinds(rows: &[Row], rules: &Rules) -> Vec<Kind> {
        let h = History::new(rows, 100 * DAY);
        find(&h, Range::ALL, rules).iter().map(|a| a.kind).collect()
    }

    #[test]
    fn first_sightings_need_history() {
        let from = |t, host: &str| Row {
            host: Some(host.into()),
            ..row(3, "a", t, None)
        };
        let rows = [
            from(50 * DAY, "evil"),
            from(40 * DAY, "home"),
            from(DAY, "work"),
            from(0, "home"),
        ];
        assert_eq!(kinds(&rows, &Rules::default()), [Kind::NewSource]);
        let mut off = Rules::default();
        off.set(Kind::NewSource, false);
        assert!(kinds(&rows, &off).is_empty());
    }

    #[test]
    fn root_over_ssh_and_crashes() {
        let rows = [
            row(1, "reboot", 9 * DAY, None),
            row(3, "root", 2 * DAY, None),
            row(1, "reboot", DAY, None),
        ];
        assert_eq!(
            kinds(&rows, &Rules::default()),
            [Kind::RootSsh, Kind::Crash]
        );
    }

    #[test]
    fn unusual_hours() {
        let mut rows: Vec<_> = (0..60)
            .rev()
            .map(|d| row(3, "a", d * DAY + 10 * HOUR, None))
            .collect();
        rows.insert(0, row(3, "a", 60 * DAY + 22 * HOUR, None));
        assert_eq!(kinds(&rows, &Rules::default()), [Kind::OddHours]);
    }
}
