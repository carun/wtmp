//! The filter language: `user:arun from:10.0.* via:sshd longer:1h -tty:pts/1`.

use crate::model::{End, Session};
use crate::stats::{WEEKDAYS, WEEKDAYS_LONG};
use crate::when;
use jiff::civil::Date;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

pub const HELP: &[(&str, &str)] = &[
    (
        "user:arun",
        "this user; * matches anything, commas give choices",
    ),
    ("from:10.0.*", "where from; from:local for local logins"),
    ("via:sshd", "login method"),
    ("tty:pts/1", "terminal"),
    (
        "is:active",
        "active, closed, crashed, remote, local or root",
    ),
    ("longer:1h", "lasted at least this long; also shorter:5m"),
    ("on:2026-12-01", "on a date, or on:mon"),
    ("hour:9-17", "logged in between these hours"),
    ("-via:login", "a leading minus excludes"),
    ("word", "anything else matches loosely"),
];

#[derive(Default)]
pub struct Query {
    terms: Vec<(bool, Term)>,
}

enum Term {
    User(Vec<String>),
    From(Vec<String>),
    Via(Vec<String>),
    Tty(Vec<String>),
    Is(Is),
    Longer(i64),
    Shorter(i64),
    Date(Date),
    Weekday(usize),
    Hours(u8, u8),
    Word(Pattern),
}

enum Is {
    Active,
    Closed,
    Crashed,
    Remote,
    Local,
    Root,
}

impl Query {
    pub fn parse(text: &str) -> Result<Query, String> {
        let mut terms = Vec::new();
        for word in text.split_whitespace() {
            let (wanted, w) = match word.strip_prefix('-') {
                Some(w) if !w.is_empty() => (false, w),
                _ => (true, word),
            };
            terms.push((wanted, term(w)?));
        }
        Ok(Query { terms })
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn filter<'a>(
        &self,
        sessions: impl Iterator<Item = &'a Session>,
        now: i64,
    ) -> Vec<&'a Session> {
        let mut m = Matcher::new(Config::DEFAULT);
        sessions
            .filter(|s| {
                self.terms
                    .iter()
                    .all(|(want, t)| t.matches(s, now, &mut m) == *want)
            })
            .collect()
    }
}

fn term(w: &str) -> Result<Term, String> {
    let Some((key, v)) = w
        .split_once(':')
        .filter(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_lowercase()))
    else {
        return Ok(Term::Word(Pattern::parse(
            w,
            CaseMatching::Ignore,
            Normalization::Smart,
        )));
    };
    if v.is_empty() {
        return Err(format!("{key}: needs a value"));
    }
    let list = || v.split(',').map(str::to_lowercase).collect::<Vec<_>>();
    let span =
        || when::parse_span(v).ok_or_else(|| format!("{key}: needs a time such as 30m or 2h"));
    Ok(match key {
        "user" => Term::User(list()),
        "from" | "host" => Term::From(list()),
        "via" | "service" => Term::Via(list()),
        "tty" => Term::Tty(list()),
        "longer" => Term::Longer(span()?),
        "shorter" => Term::Shorter(span()?),
        "is" => Term::Is(match v {
            "active" | "open" => Is::Active,
            "closed" => Is::Closed,
            "crashed" | "crash" => Is::Crashed,
            "remote" => Is::Remote,
            "local" => Is::Local,
            "root" => Is::Root,
            _ => {
                return Err(format!(
                    "is:{v} isn't known; try active, closed, crashed, remote, local or root"
                ));
            }
        }),
        "on" => {
            let lower = v.to_lowercase();
            let is = |n: &&str| n.to_lowercase() == lower;
            if let Some(d) = WEEKDAYS
                .iter()
                .position(&is)
                .or_else(|| WEEKDAYS_LONG.iter().position(is))
            {
                Term::Weekday(d)
            } else {
                let t = when::parse_last_time(v)
                    .ok_or("on: needs a date such as 2026-12-01, or a weekday")?;
                Term::Date(when::date(t))
            }
        }
        "hour" => {
            let (a, b) = v.split_once('-').unwrap_or((v, v));
            match (a.parse(), b.parse()) {
                (Ok(a @ 0..=23), Ok(b @ 0..=23)) => Term::Hours(a, b),
                _ => return Err("hour: needs 0 to 23, or a range such as 9-17".into()),
            }
        }
        _ => {
            return Err(format!(
                "{key}: isn't a filter; try user:, from:, via:, tty:, is:, on:, hour:, longer:, shorter:"
            ));
        }
    })
}

impl Term {
    fn matches(&self, s: &Session, now: i64, m: &mut Matcher) -> bool {
        match self {
            Term::User(v) => v.iter().any(|p| glob(p, &s.user.to_lowercase())),
            Term::From(v) => v
                .iter()
                .any(|p| glob(p, s.from()) || glob(p, &s.host.to_lowercase())),
            // "ssh" finds "sshd" and "gdm" finds "gdm-password".
            Term::Via(v) => v
                .iter()
                .any(|p| glob(&format!("{p}*"), &s.via().to_lowercase())),
            Term::Tty(v) => v.iter().any(|p| glob(p, &s.tty.to_lowercase())),
            Term::Is(is) => match is {
                Is::Active => s.end == End::Open,
                Is::Closed => s.end.time().is_some(),
                Is::Crashed => s.end == End::Crash,
                Is::Remote => s.remote(),
                Is::Local => !s.remote(),
                Is::Root => s.user == "root",
            },
            Term::Longer(t) => s.duration(now).is_some_and(|d| d >= *t),
            Term::Shorter(t) => s.duration(now).is_some_and(|d| d < *t),
            Term::Date(d) => when::date(s.start) == *d,
            Term::Weekday(d) => {
                when::date(s.start).weekday().to_monday_zero_offset() as usize == *d
            }
            Term::Hours(a, b) => {
                let h = when::zoned(s.start).map_or(0, |z| z.hour() as u8);
                if a <= b {
                    (*a..=*b).contains(&h)
                } else {
                    h >= *a || h <= *b
                }
            }
            Term::Word(p) => {
                let hay = format!("{} {} {} {}", s.user, s.from(), s.via(), s.tty);
                p.score(Utf32Str::new(&hay, &mut Vec::new()), m).is_some()
            }
        }
    }
}

/// `*` matches any run of characters.
fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(p) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(p);
        }
        match rest.find(p) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::when::{DAY, HOUR, MIN};

    fn s(user: &str, host: &str, via: &str, end: End) -> Session {
        Session {
            id: 1,
            user: user.into(),
            tty: "pts/1".into(),
            host: host.into(),
            service: via.into(),
            start: 100 * DAY,
            end,
        }
    }

    fn hits(q: &str) -> Vec<String> {
        let all = [
            s("arun", "10.0.4.1", "sshd", End::At(100 * DAY + 2 * HOUR)),
            s("root", "", "login", End::At(100 * DAY + 5 * MIN)),
            s("deploy", "ci.example.com", "sshd", End::Crash),
        ];
        let q = Query::parse(q).unwrap();
        q.filter(all.iter(), 101 * DAY)
            .iter()
            .map(|s| s.user.clone())
            .collect()
    }

    #[test]
    fn filters() {
        assert_eq!(hits(""), ["arun", "root", "deploy"]);
        assert_eq!(hits("user:arun"), ["arun"]);
        assert_eq!(hits("user:arun,root"), ["arun", "root"]);
        assert_eq!(hits("from:10.0.*"), ["arun"]);
        assert_eq!(hits("from:local"), ["root"]);
        assert_eq!(hits("from:*.example.com via:ssh"), ["deploy"]);
        assert_eq!(hits("-via:sshd"), ["root"]);
        assert_eq!(hits("longer:1h"), ["arun"]);
        assert_eq!(hits("shorter:1h"), ["root"]);
        assert_eq!(hits("is:crashed"), ["deploy"]);
        assert_eq!(hits("dply"), ["deploy"]);
    }

    #[test]
    fn mistakes_are_explained() {
        for bad in ["is:odd", "usr:arun", "longer:x", "hour:25", "user:", "on:x"] {
            assert!(Query::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn globs() {
        assert!(glob("a*c*e", "abcde"));
        assert!(glob("*", ""));
        assert!(!glob("a*c", "abcd"));
        assert!(!glob("a", "ab"));
        assert!(!glob("ab*ba", "aba"));
    }

    #[test]
    fn ipv6_words_are_not_keys() {
        assert!(Query::parse("2001:db8::1").is_ok());
    }
}
