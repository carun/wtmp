//! `wtmp watch`: logins and logouts as they happen.

use crate::db::Source;
use crate::model::{End, History, Session};
use crate::query::Query;
use crate::report::Report;
use crate::theme::{ansi, cell, span};
use crate::when;
use ratatui::text::Line;
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::Duration;

pub type Key = (i64, i64);

pub fn key(s: &Session) -> Key {
    (s.id, s.start)
}

/// What changed between two readings, oldest first: the session, and whether it's a login.
pub fn changes<'a>(before: &HashMap<Key, End>, now: &'a [Session]) -> Vec<(&'a Session, bool)> {
    let mut out = Vec::new();
    for s in now.iter().rev() {
        match before.get(&key(s)) {
            None => out.push((s, true)),
            Some(End::Open) if s.end != End::Open => out.push((s, false)),
            _ => {}
        }
    }
    out
}

pub fn snapshot(h: &History) -> HashMap<Key, End> {
    h.sessions.iter().map(|s| (key(s), s.end)).collect()
}

pub fn run(source: &Source, query: &Query, r: &Report, notify: bool) -> Result<ExitCode, String> {
    let t = r.theme;
    let mut seen = snapshot(&History::load(source)?);
    eprintln!("Watching for logins. Press Ctrl-C to stop.");
    let mut failing = false;
    loop {
        sleep(Duration::from_secs(2));
        let h = match History::load(source) {
            Ok(h) => h,
            Err(e) => {
                // Say it once; the database may well come back.
                if !std::mem::replace(&mut failing, true) {
                    eprintln!("wtmp: {e}");
                }
                continue;
            }
        };
        failing = false;
        let new = changes(&seen, &h.sessions);
        let shown = query.filter(new.iter().map(|(s, _)| *s), h.now);
        for (s, login) in &new {
            if !shown.iter().any(|x| key(x) == key(s)) {
                continue;
            }
            let (what, c) = match (login, s.end) {
                (true, _) => ("login", t.good),
                (_, End::Crash) => ("crash", t.bad),
                _ => ("logout", t.dim),
            };
            let at = if *login {
                s.start
            } else {
                s.end.time().unwrap_or(h.now)
            };
            let mut l = vec![
                span(when::strftime("%H:%M:%S  ", at), t.dim()),
                cell(what, 8, c),
                cell(&s.user, 13, t.bold()),
                cell(s.from(), 25, t.text()),
                cell(s.via(), 14, t.service(s.via())),
            ];
            if !login {
                l.push(span(format!("after {}", s.lasted(h.now)), t.dim()));
            }
            let mut out = std::io::stdout().lock();
            let text = format!("{}\n", ansi(&Line::from(l), r.level));
            if out
                .write_all(text.as_bytes())
                .and_then(|()| out.flush())
                .is_err()
            {
                return Ok(ExitCode::SUCCESS); // the reader has gone away
            }
            if notify {
                popup(
                    &format!("{}: {what}", s.user),
                    &format!("{} via {}", s.from(), s.via()),
                );
            }
        }
        seen = snapshot(&h);
    }
}

fn popup(title: &str, body: &str) {
    // The body can contain markup, so names from the network must be escaped.
    let _ = Command::new("notify-send")
        .args(["--app-name=wtmp", "--", title, &crate::text::html(body)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::row;

    #[test]
    fn logins_and_logouts_are_noticed() {
        let mut rows = vec![row(3, "a", 10, None)];
        let before = snapshot(&History::new(&rows, 20));
        rows[0].logout = Some(30);
        rows.insert(0, row(3, "b", 25, None));
        let after = History::new(&rows, 40);
        let got: Vec<_> = changes(&before, &after.sessions)
            .iter()
            .map(|(s, l)| (s.user.clone(), *l))
            .collect();
        assert_eq!(got, [("a".into(), false), ("b".into(), true)]);
        assert!(changes(&snapshot(&after), &after.sessions).is_empty());
    }
}
