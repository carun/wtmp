//! Sessions and boots, worked out from raw database rows.

use crate::db::{self, BOOT_TIME, Source, USER_PROCESS};
use crate::sqlite_ro::Row;
use crate::text::clean;
use crate::when::{self, DAY};

/// How a session or boot ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Still going.
    Open,
    At(i64),
    /// No logout was recorded, but the machine shut down cleanly at this time.
    Shutdown(i64),
    /// The machine went down without a shutdown record, so the end is unknown.
    Crash,
}

impl End {
    pub fn time(self) -> Option<i64> {
        match self {
            End::At(t) | End::Shutdown(t) => Some(t),
            End::Open | End::Crash => None,
        }
    }
    /// The end for adding up time: now if it's open, unknown if it crashed.
    pub fn until(self, now: i64) -> Option<i64> {
        if self == End::Open {
            Some(now)
        } else {
            self.time()
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: i64,
    pub user: String,
    pub tty: String,
    /// Empty when the login was local.
    pub host: String,
    pub service: String,
    pub start: i64,
    pub end: End,
}

impl Session {
    pub fn duration(&self, now: i64) -> Option<i64> {
        self.end.until(now).map(|e| (e - self.start).max(0))
    }
    /// Displays such as ":0" are local, whatever column they're stored in.
    pub fn remote(&self) -> bool {
        !matches!(self.host.as_str(), "" | "localhost" | "127.0.0.1" | "::1")
            && !self.host.starts_with(':')
            && !self.host.starts_with("tty")
    }
    pub fn from(&self) -> &str {
        if self.remote() { &self.host } else { "local" }
    }
    pub fn via(&self) -> &str {
        if self.service.is_empty() {
            "unknown"
        } else {
            &self.service
        }
    }
    pub fn lasted(&self, now: i64) -> String {
        match self.end {
            End::Crash => "crashed".into(),
            _ => self.duration(now).map(when::human).unwrap_or_default(),
        }
    }
    pub fn status(&self) -> &'static str {
        match self.end {
            End::Open => "active",
            End::At(_) => "closed",
            End::Shutdown(_) => "shutdown",
            End::Crash => "crashed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Boot {
    pub kernel: String,
    pub soft: bool,
    pub start: i64,
    pub end: End,
    /// The last sign of life, which bounds the uptime of a boot that crashed.
    pub seen: i64,
}

impl Boot {
    pub fn until(&self, now: i64) -> i64 {
        self.end.until(now).unwrap_or(self.seen)
    }
    pub fn ended(&self) -> &'static str {
        match self.end {
            End::Open => "running",
            End::Crash => "crash",
            _ => "clean shutdown",
        }
    }
}

/// Everything, newest first.
#[derive(Debug, Clone, Default)]
pub struct History {
    pub sessions: Vec<Session>,
    pub boots: Vec<Boot>,
    pub notes: Vec<String>,
    pub now: i64,
    /// The oldest record of any kind.
    pub begins: Option<i64>,
}

impl History {
    pub fn load(source: &Source) -> Result<History, String> {
        let loaded = db::load(source)?;
        let mut h = History::new(&loaded.rows, when::now());
        h.notes = loaded.notes;
        Ok(h)
    }

    /// `rows` must be newest first.
    pub fn new(rows: &[Row], now: i64) -> History {
        let mut boots: Vec<Boot> = Vec::new();
        for r in rows.iter().filter(|r| r.kind == BOOT_TIME) {
            let end = match r.logout {
                Some(t) if t > 0 => End::At(t),
                _ if boots.is_empty() => End::Open,
                _ => End::Crash,
            };
            boots.push(Boot {
                kernel: clean(r.host.as_deref().unwrap_or("unknown")),
                soft: r.user == "soft-reboot",
                start: r.login,
                end,
                seen: r.login,
            });
        }

        let mut sessions = Vec::new();
        for r in rows.iter().filter(|r| r.kind == USER_PROCESS) {
            // Newest first, so boots[..newer] all started after this login.
            let newer = boots.partition_point(|b| b.start > r.login);
            let end = match r.logout {
                Some(t) if t > 0 => End::At(t),
                _ if newer == 0 => End::Open,
                _ => match boots.get(newer).map(|b| b.end) {
                    Some(End::At(t)) if t >= r.login => End::Shutdown(t),
                    _ => End::Crash,
                },
            };
            if let Some(b) = boots.get_mut(newer) {
                b.seen = b.seen.max(end.time().unwrap_or(r.login));
            }
            let text = |v: &Option<String>| clean(v.as_deref().unwrap_or(""));
            sessions.push(Session {
                id: r.id,
                user: clean(&r.user),
                tty: text(&r.tty),
                host: text(&r.host),
                service: text(&r.service),
                start: r.login,
                end,
            });
        }
        // A logout can't have come after the next boot started.
        for i in 1..boots.len() {
            boots[i].seen = boots[i].seen.min(boots[i - 1].start);
        }
        History {
            sessions,
            boots,
            notes: Vec::new(),
            now,
            begins: rows.iter().map(|r| r.login).min(),
        }
    }

    pub fn active(&self) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(|s| s.end == End::Open)
    }

    /// Every user, most sessions first. The order gives each user their colour.
    pub fn users(&self) -> Vec<String> {
        let mut n = std::collections::BTreeMap::new();
        for s in &self.sessions {
            *n.entry(s.user.as_str()).or_insert(0) += 1;
        }
        let mut v: Vec<_> = n.into_iter().collect();
        v.sort_by_key(|(name, n)| (std::cmp::Reverse(*n), *name));
        v.into_iter().map(|(name, _)| name.to_owned()).collect()
    }
}

/// A span of time, `from` inclusive and `to` exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

impl Range {
    pub const ALL: Range = Range {
        from: 0,
        to: i64::MAX,
    };

    pub fn last(span: i64, now: i64) -> Range {
        Range {
            from: now - span,
            to: i64::MAX,
        }
    }
    pub fn has(&self, t: i64) -> bool {
        (self.from..self.to).contains(&t)
    }
    /// Clipped to time that has passed and that there are records for.
    pub fn clip(&self, h: &History) -> Range {
        let from = self.from.max(h.begins.unwrap_or(h.now));
        Range {
            from,
            to: self.to.min(h.now).max(from),
        }
    }
    /// The equally long stretch before this one, if records go back that far.
    pub fn previous(&self, h: &History) -> Option<Range> {
        let span = self.to.min(h.now).checked_sub(self.from)?;
        let from = self.from.checked_sub(span)?;
        (from >= h.begins? - DAY && from > 0).then_some(Range {
            from,
            to: self.from,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::when::HOUR;

    pub fn row(kind: i64, user: &str, login: i64, logout: Option<i64>) -> Row {
        Row {
            kind,
            user: user.into(),
            login,
            logout,
            tty: Some("pts/0".into()),
            service: Some("sshd".into()),
            ..Row::default()
        }
    }

    #[test]
    fn how_sessions_end() {
        let h = |n: i64| n * HOUR;
        let hist = History::new(
            &[
                row(3, "open", h(21), None),
                row(1, "reboot", h(20), None),
                row(3, "lost", h(12), None),
                row(3, "done", h(11), Some(h(13))),
                row(1, "reboot", h(10), None),
                row(3, "cut", h(5), None),
                row(1, "reboot", h(4), Some(h(9))),
            ],
            h(22),
        );
        let ends: Vec<_> = hist.sessions.iter().map(|s| s.end).collect();
        assert_eq!(
            ends,
            [End::Open, End::Crash, End::At(h(13)), End::Shutdown(h(9))]
        );
        let ends: Vec<_> = hist.boots.iter().map(|b| b.end).collect();
        assert_eq!(ends, [End::Open, End::Crash, End::At(h(9))]);
        assert_eq!(hist.boots[1].until(h(22)), h(13), "last sign of life");
    }

    #[test]
    fn displays_are_local() {
        let mut s = History::new(&[row(3, "a", 1, None)], 2).sessions.remove(0);
        for (host, remote) in [("", false), (":0", false), ("10.0.0.1", true)] {
            s.host = host.into();
            assert_eq!(s.remote(), remote, "{host}");
        }
    }
}
