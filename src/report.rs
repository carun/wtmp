//! One-shot output, for a terminal or for other programs.

use crate::alerts::Alert;
use crate::cli::Format;
use crate::model::{Boot, End, History, Range, Session};
use crate::stats::{self, By, Stats, WEEKDAYS_LONG};
use crate::text;
use crate::theme::{Level, Theme, ansi, cell, cell_right, span};
use crate::view::{self, Bars, Ctx, Lines};
use crate::when;
use ratatui::style::Style;
use ratatui::text::Line;
use serde_json::{Map, Value, json};
use std::io::{self, BufWriter, Write};

pub struct Report<'a> {
    pub h: &'a History,
    pub users: Vec<String>,
    pub range: Range,
    pub range_name: String,
    pub alerts: Vec<Alert>,
    pub theme: &'static Theme,
    pub level: Level,
    pub format: Format,
    pub width: usize,
}

/// "7d" to "Last 7 days".
pub fn span_name(s: &str) -> String {
    let Some(span) = when::parse_span(s) else {
        return format!("Since {s}");
    };
    let n = &s.trim()[..s.trim().len() - 1];
    let unit = match s.trim().as_bytes().last() {
        Some(b's') => "second",
        Some(b'm') => "minute",
        Some(b'h') => "hour",
        Some(b'd') => "day",
        Some(b'w') => "week",
        _ => "year",
    };
    let _ = span;
    if n == "1" {
        format!("Last {unit}")
    } else {
        format!("Last {n} {unit}s")
    }
}

pub fn hostname() -> String {
    let s = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    text::clean(s.trim())
}

type Object = Map<String, Value>;

fn object(v: Value) -> Object {
    match v {
        Value::Object(m) => m,
        _ => Object::new(),
    }
}

fn iso(t: i64) -> Value {
    when::strftime("%FT%T%:z", t).into()
}

pub fn session_json(s: &Session, now: i64) -> Object {
    object(json!({
        "id": s.id,
        "user": s.user,
        "from": s.from(),
        "via": s.via(),
        "tty": s.tty,
        "started": iso(s.start),
        "ended": s.end.time().map(iso),
        "seconds": s.duration(now).map(|d| d / when::SEC),
        "status": s.status(),
    }))
}

fn boot_json(b: &Boot, now: i64) -> Object {
    let known = b.end != End::Crash;
    object(json!({
        "kernel": b.kernel,
        "soft_reboot": b.soft,
        "started": iso(b.start),
        "ended": b.end.time().map(iso),
        "seconds": known.then(|| (b.until(now) - b.start) / when::SEC),
        "status": b.ended(),
    }))
}

/// A list of like objects, in a format for other programs.
pub fn render(list: &[Object], format: Format, columns: &[&str]) -> String {
    if format == Format::Json {
        let mut s = serde_json::to_string_pretty(list).unwrap_or_default();
        s.push('\n');
        return s;
    }
    let field = |o: &Object, c: &str| match o.get(c) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    let mut out = String::new();
    let csv = format == Format::Csv;
    let mut row = |cells: Vec<String>| {
        out += &if csv {
            cells.join(",")
        } else {
            format!("| {} |", cells.join(" | "))
        };
        out.push('\n');
    };
    row(columns.iter().map(|c| c.to_string()).collect());
    if !csv {
        row(columns.iter().map(|_| "---".into()).collect());
    }
    for o in list {
        row(columns
            .iter()
            .map(|c| {
                if csv {
                    text::csv(&field(o, c))
                } else {
                    text::markdown(&field(o, c))
                }
            })
            .collect());
    }
    out
}

pub const SESSION_COLUMNS: [&str; 9] = [
    "id", "user", "from", "via", "tty", "started", "ended", "seconds", "status",
];

impl Report<'_> {
    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            h: self.h,
            range: self.range,
            theme: self.theme,
            users: &self.users,
        }
    }

    fn print(&self, lines: &Lines) -> io::Result<()> {
        let mut out = BufWriter::new(io::stdout().lock());
        for l in lines {
            writeln!(out, "{}", ansi(l, self.level))?;
        }
        out.flush()
    }

    fn data(&self, list: &[Object], columns: &[&str]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(render(list, self.format, columns).as_bytes())
    }

    /// For single results: an object in JSON, name and value elsewhere.
    fn facts(&self, o: Object) -> io::Result<()> {
        if self.format == Format::Json {
            let mut out = io::stdout().lock();
            return writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&o).unwrap_or_default()
            );
        }
        let list: Vec<_> = o
            .into_iter()
            .map(|(k, v)| object(json!({"measure": k, "value": v})))
            .collect();
        self.data(&list, &["measure", "value"])
    }

    fn table(&self) -> bool {
        self.format == Format::Table
    }

    pub fn summary(&self) -> io::Result<()> {
        let s = Stats::new(self.h, self.range);
        let active = self.h.active().count();
        if !self.table() {
            return self.facts(object(json!({
                "host": hostname(),
                "from": (self.range.from > 0).then(|| iso(self.range.from)),
                "sessions": s.sessions.len(),
                "users": s.users,
                "active_now": active,
                "uptime_percent": s.uptime.map(|u| (u.share * 1e4).floor() / 100.0),
                "uptime_is_lower_bound": s.uptime.map(|u| u.at_least),
                "boots": s.boots,
                "crashes": s.crashes,
                "busiest": s.busiest().map(|(d, h)| format!("{} {h:02}:00", WEEKDAYS_LONG[d])),
                "median_session_seconds": s.median.map(|m| m / when::SEC),
                "longest_uptime_seconds": s.longest_up.map(|m| m / when::SEC),
                "alerts": self.alerts.len(),
            })));
        }
        let t = self.theme;
        let mut l = vec![Line::from(vec![
            span(self.range_name.clone(), t.title()),
            span(format!(" on {}", hostname()), t.dim()),
        ])];
        if self.h.sessions.is_empty() && self.h.boots.is_empty() {
            l.push(Line::from(span("  Nothing has been recorded yet", t.dim())));
            return self.print(&l);
        }
        let mut line = vec![span(
            format!(
                "  {} by {}",
                view::plural(s.sessions.len(), "session"),
                view::plural(s.users, "user")
            ),
            t.text(),
        )];
        if active > 0 {
            line.push(span(", ", t.text()));
            line.push(span(format!("{active} active now"), t.good));
        }
        l.push(Line::from(line));
        let mut line = vec![span("  ", t.text())];
        if let Some(u) = view::uptime_text(&s) {
            line.push(span(format!("Up {u} of the time, "), t.text()));
        }
        line.push(span(
            view::boots_text(&s),
            if s.crashes > 0 { t.bad } else { t.fg },
        ));
        l.push(Line::from(line));
        let mut parts = Vec::new();
        parts.extend(
            s.busiest()
                .map(|(d, h)| format!("Busiest: {} {h:02}:00.", WEEKDAYS_LONG[d])),
        );
        parts.extend(
            s.median
                .map(|m| format!("Median session: {}.", when::human(m))),
        );
        parts.extend(
            s.longest_up
                .map(|m| format!("Longest uptime: {}.", when::human(m))),
        );
        if !parts.is_empty() {
            l.push(Line::from(span(format!("  {}", parts.join(" ")), t.text())));
        }
        if !self.alerts.is_empty() {
            l.push(Line::default());
            l.push(Line::from(span("Worth a look", t.title())));
            l.extend(
                self.alerts
                    .iter()
                    .take(5)
                    .map(|a| view::alert_line(t, a, self.width)),
            );
            if self.alerts.len() > 5 {
                let more = format!("    and {} more: wtmp alerts", self.alerts.len() - 5);
                l.push(Line::from(span(more, t.dim())));
            }
        }
        self.print(&l)
    }

    pub fn sessions(&self, limit: Option<usize>) -> io::Result<()> {
        let all: Vec<_> = self
            .h
            .sessions
            .iter()
            .filter(|s| self.range.has(s.start))
            .collect();
        let limit = limit.unwrap_or(if self.table() { 50 } else { usize::MAX });
        let now = self.h.now;
        if !self.table() {
            let list: Vec<_> = all
                .iter()
                .take(limit)
                .map(|s| session_json(s, now))
                .collect();
            return self.data(&list, &SESSION_COLUMNS);
        }
        let (t, c) = (self.theme, self.ctx());
        let mut l = vec![Line::from(span(
            format!(
                "{:<12} {:<24} {:<16} {:<10} {:<20} {:>9}",
                "USER", "FROM", "VIA", "TTY", "STARTED", "LASTED"
            ),
            t.dim(),
        ))];
        for s in all.iter().take(limit) {
            let last = match s.end {
                End::Open => t.good,
                End::Crash => t.bad,
                _ => t.fg,
            };
            let mark = if s.end == End::Open {
                " ● active"
            } else {
                ""
            };
            l.push(Line::from(vec![
                cell(&s.user, 13, Style::new().fg(view::user_color(&c, s))),
                cell(s.from(), 25, t.text()),
                view::badge(t, s.via(), 17),
                cell(&s.tty, 11, t.dim()),
                cell(&when::short(s.start, now), 21, t.text()),
                cell_right(&s.lasted(now), 9, last),
                span(mark, t.good),
            ]));
        }
        if all.len() > limit {
            l.push(Line::from(span(
                format!("and {} more; use -n to see them", all.len() - limit),
                t.dim(),
            )));
        }
        if all.is_empty() {
            l = vec![Line::from(span("No logins match", t.dim()))];
        }
        self.print(&l)
    }

    pub fn who(&self) -> io::Result<()> {
        if !self.table() {
            let list: Vec<_> = self
                .h
                .active()
                .map(|s| session_json(s, self.h.now))
                .collect();
            return self.data(&list, &SESSION_COLUMNS);
        }
        self.print(&view::now(&self.ctx(), usize::MAX))
    }

    pub fn boots(&self) -> io::Result<()> {
        let (now, r) = (self.h.now, self.range);
        let list: Vec<_> = self
            .h
            .boots
            .iter()
            .filter(|b| b.start < r.to && b.until(now) >= r.from)
            .collect();
        if !self.table() {
            let rows: Vec<_> = list.iter().map(|b| boot_json(b, now)).collect();
            return self.data(
                &rows,
                &[
                    "kernel",
                    "soft_reboot",
                    "started",
                    "ended",
                    "seconds",
                    "status",
                ],
            );
        }
        let c = self.ctx();
        let mut l = vec![view::boot_header(self.theme)];
        l.extend(list.iter().map(|b| view::boot_line(&c, b)));
        self.print(&l)
    }

    pub fn timeline(&self) -> io::Result<()> {
        if !self.table() {
            return self.sessions(None);
        }
        let r = self.range.clip(self.h);
        self.print(&view::timeline(
            &self.ctx(),
            r.from,
            r.to,
            self.width,
            &|_| true,
        ))
    }

    pub fn user(&self, name: &str) -> Result<io::Result<()>, String> {
        if !self.users.iter().any(|u| u == name) {
            return Err(format!("no logins by \"{name}\""));
        }
        let p = stats::profile(self.h, self.range, name);
        if !self.table() {
            let counts = |v: &[stats::Rank]| -> Object {
                v.iter().map(|r| (r.key.clone(), r.count.into())).collect()
            };
            return Ok(self.facts(object(json!({
                "user": name,
                "active": p.active,
                "sessions": p.sessions,
                "seconds_logged_in": p.time / when::SEC,
                "median_session_seconds": p.median.map(|m| m / when::SEC),
                "usually": p.usually,
                "via": counts(&p.via),
                "from": counts(&p.from),
                "streak_days": p.streak,
                "first": p.first.map(iso),
                "latest": p.last.map(iso),
            }))));
        }
        let cw = if self.width >= 60 { 2 } else { 1 };
        Ok(self.print(&view::profile(&self.ctx(), name, &p, cw)))
    }

    pub fn stats(&self, by: By, compare: bool) -> io::Result<()> {
        let ranks = stats::rank(self.h, self.range, by, &|_| true);
        if !self.table() {
            let mut cols = vec![by.name(), "count", "seconds"];
            if compare {
                cols.push("count_before");
            }
            let list: Vec<_> = ranks
                .iter()
                .filter(|r| r.count > 0 || compare)
                .map(|r| {
                    let mut o = object(
                        json!({by.name(): r.key, "count": r.count, "seconds": r.time / when::SEC}),
                    );
                    if compare {
                        o.insert("count_before".into(), json!(r.before));
                    }
                    o
                })
                .collect();
            return self.data(&list, &cols);
        }
        let (t, c) = (self.theme, self.ctx());
        let what = if by == By::Kernel { "Boots" } else { "Logins" };
        let mut l = vec![Line::from(vec![
            span(format!("{what} by {}", by.name()), t.title()),
            span(format!("  {}", self.range_name.to_lowercase()), t.dim()),
        ])];
        if compare && self.range.previous(self.h).is_none() {
            l.push(Line::from(span(
                "There's no earlier period to compare with",
                t.dim(),
            )));
        }
        let o = Bars {
            width: self.width.min(90),
            max: usize::MAX,
            label: 24,
            delta: compare,
            cursor: None,
        };
        l.extend(view::bars(t, &ranks, &o, &|k| rank_color(&c, by, k)));
        self.print(&l)
    }

    pub fn print_alerts(&self) -> io::Result<()> {
        if !self.table() {
            let list: Vec<_> = self
                .alerts
                .iter()
                .map(|a| object(json!({"time": iso(a.time), "kind": a.kind.key(), "text": a.text})))
                .collect();
            return self.data(&list, &["time", "kind", "text"]);
        }
        let mut l: Lines = self
            .alerts
            .iter()
            .map(|a| view::alert_line(self.theme, a, usize::MAX))
            .collect();
        if l.is_empty() {
            l.push(Line::from(span("Nothing unusual", self.theme.good)));
        }
        self.print(&l)
    }
}

pub fn rank_color(c: &Ctx, by: By, key: &str) -> ratatui::style::Color {
    match by {
        By::User => view::name_color(c, key),
        By::Service => c.theme.service(key),
        By::Kernel => c.theme.hues[1],
        _ => c.theme.accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_names() {
        assert_eq!(span_name("7d"), "Last 7 days");
        assert_eq!(span_name("1y"), "Last year");
        assert_eq!(span_name("2026-12-01"), "Since 2026-12-01");
    }

    #[test]
    fn data_formats() {
        let list = [object(json!({"user": "a|b", "n": 2, "end": null}))];
        assert_eq!(
            render(&list, Format::Csv, &["user", "n", "end"]),
            "user,n,end\na|b,2,\n"
        );
        assert_eq!(
            render(&list, Format::Markdown, &["user", "n"]),
            "| user | n |\n| --- | --- |\n| a\\|b | 2 |\n"
        );
        assert!(render(&list, Format::Json, &[]).contains("\"end\": null"));
    }
}
