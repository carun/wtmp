//! Building blocks shown both in the dashboard and by one-shot commands.

use crate::alerts::Alert;
use crate::model::{Boot, End, History, Range, Session};
use crate::stats::{Profile, Rank, Stats, WEEKDAYS};
use crate::theme::{Theme, blend, cell, cell_right, span};
use crate::when::{self, DAY, HOUR, MIN};
use jiff::civil::Date;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

pub type Lines = Vec<Line<'static>>;

pub struct Ctx<'a> {
    pub h: &'a History,
    pub range: Range,
    pub theme: &'static Theme,
    pub users: &'a [String],
}

pub fn plural(n: usize, one: &str) -> String {
    let many = if one.ends_with("sh") { "es" } else { "s" };
    format!("{n} {one}{}", if n == 1 { "" } else { many })
}

pub fn title(t: &Theme, text: &str) -> Line<'static> {
    Line::from(vec![span("  ", t.text()), span(text, t.title())])
}

/// Pads `line` to `w` columns.
pub fn pad(mut line: Line<'static>, w: usize) -> Line<'static> {
    let have = line.width();
    if have < w {
        line.spans.push(Span::raw(" ".repeat(w - have)));
    }
    line
}

pub fn beside(left: Lines, w: usize, right: Lines) -> Lines {
    let n = left.len().max(right.len());
    let (mut l, mut r) = (left.into_iter(), right.into_iter());
    (0..n)
        .map(|_| {
            let mut line = pad(l.next().unwrap_or_default(), w);
            line.spans.extend(r.next().unwrap_or_default().spans);
            line
        })
        .collect()
}

/// The change since the period before: "▲ 12%".
fn change(t: &Theme, now: usize, before: Option<usize>) -> Span<'static> {
    match before {
        None => span("", t.dim()),
        Some(b) if b == now => span("= no change", t.dim()),
        Some(0) => span("▲ new", t.hues[0]),
        Some(b) => {
            let pct = (now as f64 / b as f64 - 1.0) * 100.0;
            let (mark, c) = if pct > 0.0 {
                ("▲", t.hues[0])
            } else {
                ("▼", t.hues[2])
            };
            span(format!("{mark} {:.0}%", pct.abs()), c)
        }
    }
}

pub fn uptime_text(s: &Stats) -> Option<String> {
    let u = s.uptime?;
    // Never round up to 100%: that would hide an outage.
    let pct = (u.share * 1000.0).floor() / 10.0;
    Some(format!(
        "{}{pct:.1}%",
        if u.at_least { "at least " } else { "" }
    ))
}

pub fn boots_text(s: &Stats) -> String {
    match s.crashes {
        0 => plural(s.boots, "boot"),
        n => format!("{}, {}", plural(s.boots, "boot"), plural(n, "crash")),
    }
}

pub fn kpis(c: &Ctx, s: &Stats, width: usize) -> Lines {
    let t = c.theme;
    let before = c.range.previous(c.h).map(|p| Stats::new(c.h, p));
    let active = c.h.active().count();
    let crash = if s.crashes > 0 { t.bad } else { t.fg };
    let active_style = if active > 0 { t.good } else { t.dim };
    let dots: String = "● ".repeat(active.min(8));
    let up = uptime_text(s);
    let up_color = match s.uptime {
        Some(u) if u.share >= 0.99 => t.good,
        Some(_) => t.warn,
        None => t.dim,
    };
    let cols: [(Span, Span); 4] = [
        (
            span(plural(s.sessions.len(), "session"), t.bold()),
            change(
                t,
                s.sessions.len(),
                before.as_ref().map(|b| b.sessions.len()),
            ),
        ),
        (
            span(format!("{active} active now"), t.bold().fg(active_style)),
            span(dots, t.good),
        ),
        match up {
            Some(u) => (
                span(format!("{u} up"), t.bold().fg(up_color)),
                gauge(t, s, 12),
            ),
            None => (span("uptime unknown", t.dim()), span("", t.dim())),
        },
        (
            span(boots_text(s), t.bold().fg(crash)),
            change(t, s.boots, before.as_ref().map(|b| b.boots)),
        ),
    ];
    let w = (width.saturating_sub(2) / 4).clamp(16, 26);
    let mut lines = [Line::from("  "), Line::from("  ")];
    for (i, (a, b)) in cols.into_iter().enumerate() {
        let at = 2 + w * i;
        for (line, s) in lines.iter_mut().zip([a, b]) {
            *line = pad(std::mem::take(line), at);
            line.spans.push(s);
        }
    }
    lines.into()
}

fn gauge(t: &Theme, s: &Stats, w: usize) -> Span<'static> {
    let share = s.uptime.map_or(0.0, |u| u.share);
    let n = (share * w as f64) as usize;
    span(
        format!("{}{}", "━".repeat(n), "╌".repeat(w - n)),
        blend(t.warn, t.good, share),
    )
}

pub fn badge(t: &Theme, service: &str, w: usize) -> Span<'static> {
    cell(service, w, t.service(service))
}

pub fn now(c: &Ctx, max: usize) -> Lines {
    let t = c.theme;
    let all: Vec<_> = c.h.active().collect();
    if all.is_empty() {
        return vec![Line::from(span("  Nobody is logged in", t.dim()))];
    }
    let keep = if all.len() > max {
        max.saturating_sub(1)
    } else {
        max
    };
    let mut out: Lines = all.iter().take(keep).map(|s| now_line(c, s)).collect();
    if all.len() > keep {
        out.push(Line::from(span(
            format!("    and {} more", all.len() - keep),
            t.dim(),
        )));
    }
    out
}

pub fn now_line(c: &Ctx, s: &Session) -> Line<'static> {
    let t = c.theme;
    Line::from(vec![
        span("  ● ", t.good),
        cell(&s.user, 11, Style::new().fg(user_color(c, s))),
        cell(&s.tty, 9, t.dim()),
        cell(s.from(), 20, t.text()),
        badge(t, s.via(), 16),
        cell_right(&s.lasted(c.h.now), 9, t.text()),
    ])
}

/// Root is always the warning colour.
pub fn user_color(c: &Ctx, s: &Session) -> Color {
    name_color(c, &s.user)
}

pub fn name_color(c: &Ctx, user: &str) -> Color {
    if user == "root" {
        c.theme.bad
    } else {
        c.theme.user(c.users, user)
    }
}

/// Seven rows under an axis; each hour is `cw` columns.
pub fn heatmap(
    t: &Theme,
    heat: &[[u32; 24]; 7],
    cw: usize,
    cursor: Option<(usize, usize)>,
) -> Lines {
    let rows: Vec<(String, [u32; 24])> = heat
        .iter()
        .enumerate()
        .map(|(d, h)| (WEEKDAYS[d].to_owned(), *h))
        .collect();
    heatgrid(t, &rows, cw, cursor)
}

/// Where the cells of a heat grid with these labels start.
pub fn heat_label(rows: &[(String, [u32; 24])]) -> usize {
    4 + rows.iter().map(|r| r.0.chars().count()).max().unwrap_or(3)
}

/// Labelled rows of 24 hours under an axis; each hour is `cw` columns.
pub fn heatgrid(
    t: &Theme,
    rows: &[(String, [u32; 24])],
    cw: usize,
    cursor: Option<(usize, usize)>,
) -> Lines {
    let lw = heat_label(rows);
    let max = rows.iter().flat_map(|r| r.1).max().unwrap_or(0);
    let axis: String = ["00", "06", "12", "18"]
        .iter()
        .map(|h| format!("{h:<0$}", 6 * cw))
        .collect();
    let mut out = vec![Line::from(vec![
        span(" ".repeat(lw), t.dim()),
        span(axis, t.dim()),
    ])];
    for (d, (label, hours)) in rows.iter().enumerate() {
        let mut l = vec![span(format!("  {label:<0$}  ", lw - 4), t.dim())];
        for (h, n) in hours.iter().enumerate() {
            let (ch, color) = t.heat(*n, max);
            let mut text = ch.to_string().repeat(cw);
            if *n == 0 && cw > 1 {
                text = format!("·{}", " ".repeat(cw - 1));
            }
            let mut style = Style::new().fg(color);
            if cursor == Some((d, h)) {
                style = Style::new().fg(t.on_accent).bg(t.accent);
                text = if n.to_string().len() > cw {
                    "+".repeat(cw)
                } else {
                    format!("{n:>cw$}")
                };
            }
            l.push(span(text, style));
        }
        out.push(Line::from(l));
    }
    out
}

const EIGHTHS: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];

fn bar(share: f64, w: usize) -> String {
    let e = ((share * (w * 8) as f64).round() as usize).clamp(1, w * 8);
    format!("{}{}", "█".repeat(e / 8), EIGHTHS[e % 8])
}

pub struct Bars {
    pub width: usize,
    pub max: usize,
    pub label: usize,
    pub delta: bool,
    pub cursor: Option<usize>,
}

pub fn bars(t: &Theme, ranks: &[Rank], o: &Bars, color: &dyn Fn(&str) -> Color) -> Lines {
    let top = ranks.iter().map(|r| r.count).max().unwrap_or(0).max(1);
    let extra = if o.delta { 13 } else { 0 };
    let w = o.width.saturating_sub(o.label + 8 + extra).max(4);
    let list: Vec<_> = ranks.iter().filter(|r| r.count > 0 || o.delta).collect();
    if list.is_empty() {
        return vec![Line::from(span("Nothing in this period", t.dim()))];
    }
    let skip = o.cursor.map_or(0, |c| (c + 1).saturating_sub(o.max));
    let mut out = Vec::new();
    for (i, r) in list.iter().enumerate().skip(skip).take(o.max) {
        let filled = if r.count == 0 {
            String::new()
        } else {
            bar(r.count as f64 / top as f64, w)
        };
        let mut l = Line::from(vec![
            cell(&r.key, o.label, t.text()),
            span(" ", t.text()),
            cell(&filled, w, color(&r.key)),
            cell_right(&r.count.to_string(), 6, t.text()),
        ]);
        if o.delta {
            l.spans.push(span("  ", t.dim()));
            l.spans.push(change(t, r.count, r.before));
        }
        if o.cursor == Some(i) {
            l = pad(l, o.width).style(Style::new().bg(t.select));
        }
        out.push(l);
    }
    out
}

pub fn alert_line(t: &Theme, a: &Alert, w: usize) -> Line<'static> {
    let c = if a.kind.serious() { t.bad } else { t.warn };
    Line::from(vec![
        span(
            "  ! ",
            Style::new()
                .fg(c)
                .add_modifier(ratatui::style::Modifier::BOLD),
        ),
        span(crate::text::fit(&a.text, w.saturating_sub(4)), t.text()),
    ])
}

pub fn boot_header(t: &Theme) -> Line<'static> {
    Line::from(span(
        format!(
            "  {:<30} {:<19} {:<11} {}",
            "KERNEL", "STARTED", "UP FOR", "ENDED"
        ),
        t.dim(),
    ))
}

pub fn boot_line(c: &Ctx, b: &Boot) -> Line<'static> {
    let t = c.theme;
    let (mark, color) = match b.end {
        End::Open => ("● running", t.good),
        End::Crash => ("! crash", t.bad),
        _ => ("clean shutdown", t.dim),
    };
    let up = match b.end {
        End::Crash => "unknown".to_owned(),
        _ => when::human(b.until(c.h.now) - b.start),
    };
    let kernel = if b.soft {
        format!("{} (soft reboot)", b.kernel)
    } else {
        b.kernel.clone()
    };
    Line::from(vec![
        span("  ", t.text()),
        cell(&kernel, 30, t.hues[1]),
        span(" ", t.text()),
        cell(&when::short(b.start, c.h.now), 19, t.text()),
        span(" ", t.text()),
        cell(&up, 11, t.text()),
        span(" ", t.text()),
        span(mark, color),
    ])
}

/// The share of each rank: "sshd 48%   gdm 37%".
fn shares(ranks: &[Rank], max: usize) -> String {
    let total: usize = ranks.iter().map(|r| r.count).sum();
    let mut parts: Vec<_> = ranks
        .iter()
        .take(max)
        .map(|r| format!("{} {}%", r.key, (r.count * 100 + total / 2) / total.max(1)))
        .collect();
    if ranks.len() > max {
        parts.push(format!("and {} more", ranks.len() - max));
    }
    parts.join("   ")
}

pub fn sparkline(n: &[u32]) -> String {
    let max = n.iter().copied().max().unwrap_or(0).max(1);
    n.iter()
        .map(|v| match v {
            0 => '·',
            v => ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                [((v * 8).div_ceil(max) - 1).min(7) as usize],
        })
        .collect()
}

pub fn profile(c: &Ctx, user: &str, p: &Profile, cw: usize) -> Lines {
    let t = c.theme;
    let mut head = vec![
        span("  ", t.text()),
        span(
            user,
            Style::new()
                .fg(name_color(c, user))
                .add_modifier(ratatui::style::Modifier::BOLD),
        ),
    ];
    if p.active {
        head.push(span("  ● active", t.good));
    }
    let count = plural(p.sessions, "session");
    head.push(span(
        format!("  {count}, {} logged in", when::human(p.time)),
        t.text(),
    ));
    let when = |v: Option<i64>| v.map_or("never".into(), |v| when::short(v, c.h.now));
    let mut rows = vec![
        (
            "Usually",
            p.usually
                .clone()
                .unwrap_or("not enough logins to say".into()),
            t.fg,
        ),
        ("Via", shares(&p.via, 3), t.fg),
        ("From", shares(&p.from, 2), t.fg),
        (
            "Typical",
            p.median.map_or("unknown".into(), when::human) + " per session",
            t.fg,
        ),
        ("12 weeks", sparkline(&p.weeks), t.hues[0]),
        ("Streak", plural(p.streak, "day"), t.fg),
        ("First", when(p.first), t.fg),
        ("Latest", when(p.last), t.fg),
    ];
    if p.sessions == 0 {
        rows.retain(|(k, ..)| matches!(*k, "12 weeks" | "First" | "Latest"));
    }
    let mut out = vec![Line::from(head), Line::default()];
    for (k, v, color) in rows {
        out.push(Line::from(vec![
            span(format!("  {k:<11}"), t.dim()),
            span(v, color),
        ]));
    }
    if p.sessions > 0 {
        out.push(Line::default());
        out.extend(heatmap(t, &p.heat, cw, None));
    }
    out
}

// ---- charts --------------------------------------------------------------

/// Days grouped so that they fit in `cols` columns: first day, length, logins.
/// A column chart. `cw` columns per count; `mark` is a selected span and
/// `cursor` one column. `ends` labels the first and last columns.
pub fn columns(
    t: &Theme,
    counts: &[u32],
    cw: usize,
    height: usize,
    mark: Option<(usize, usize)>,
    cursor: Option<usize>,
    ends: (&str, &str),
) -> Lines {
    let max = counts.iter().copied().max().unwrap_or(0).max(1);
    let mut out = Vec::new();
    for row in (0..height).rev() {
        let label = match row {
            r if r + 1 == height => max.to_string(),
            0 => "0".into(),
            _ => String::new(),
        };
        let mut l = vec![span(format!("  {label:>4} "), t.dim())];
        for (i, n) in counts.iter().enumerate() {
            let e = (*n as usize * height * 8)
                .div_ceil(max as usize)
                .saturating_sub(row * 8)
                .min(8);
            let ch = if row == 0 && *n == 0 {
                "·"
            } else {
                [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][e]
            };
            let gap = usize::from(cw > 1);
            let text = format!("{}{}", ch.repeat(cw - gap), " ".repeat(gap));
            let mut st = Style::new().fg(if *n == 0 {
                t.line
            } else {
                blend(t.accent, t.hues[1], row as f64 / height as f64)
            });
            if mark.is_some_and(|(a, z)| (a..=z).contains(&i)) || cursor == Some(i) {
                st = st.bg(t.select);
            }
            l.push(span(text, st));
        }
        out.push(Line::from(l));
    }
    let w = counts.len() * cw;
    let gap = w.saturating_sub(ends.0.len());
    let last = if gap > ends.1.len() {
        format!("{:>gap$}", ends.1)
    } else {
        String::new()
    };
    out.push(Line::from(span(
        format!("       {}{last}", ends.0),
        t.dim(),
    )));
    out
}

/// A part of a calendar that can be clicked: where it is, counted from the
/// calendar's first line and column, and the time it stands for.
pub struct Spot {
    /// Which day or month, counting from the first.
    pub index: usize,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub from: i64,
    pub to: i64,
}

pub struct Calendar {
    pub lines: Lines,
    /// The colour scale, for the title line.
    pub scale: Line<'static>,
    pub spots: Vec<Spot>,
    /// Each column's first day, so that dragging can select whole weeks.
    pub columns: Vec<Date>,
    pub cw: usize,
}

/// Where the grid of a calendar starts, after the weekday or year labels.
pub const CAL_LABEL: usize = 7;

/// Text that stays readable on a heat colour.
fn ink(t: &Theme, on: Color) -> Color {
    let lum = |c: Color| match c {
        Color::Rgb(r, g, b) => {
            0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
        }
        _ => 128.0,
    };
    let (d, l) = if lum(t.bg) < lum(t.fg) {
        (t.bg, t.fg)
    } else {
        (t.fg, t.bg)
    };
    if lum(on) > 140.0 { d } else { l }
}

/// The colour scale of heat charts.
pub fn scale(t: &Theme) -> Line<'static> {
    let mut l = vec![span("less ", t.dim())];
    for c in t.heat {
        let ch = if t.name == "terminal" { "▒" } else { "■" };
        l.push(span(ch, Style::new().fg(c)));
    }
    l.push(span(" more ", t.dim()));
    Line::from(l)
}

/// Days as a calendar: one column per week, Monday at the top, months
/// named above. Wide cells show the day of the month. `None` when the weeks
/// don't fit in `width`.
pub fn calendar(
    t: &Theme,
    days: &[(Date, u32)],
    width: usize,
    cursor: Option<usize>,
) -> Option<Calendar> {
    let (first, last) = (days.first()?.0, days.last()?.0);
    let lead = first.weekday().to_monday_zero_offset() as usize;
    let monday = first
        .checked_sub(jiff::Span::new().days(lead as i64))
        .ok()?;
    let weeks = (lead + days.len()).div_ceil(7);
    let cw = (width.saturating_sub(CAL_LABEL + 1) / weeks).min(5);
    if cw == 0 {
        return None;
    }
    let max = days.iter().map(|d| d.1).max().unwrap_or(0);
    let columns: Vec<Date> = (0..weeks)
        .filter_map(|w| {
            monday
                .checked_add(jiff::Span::new().days(7 * w as i64))
                .ok()
        })
        .collect();

    // Month names, each over the week holding its first day. The first
    // also gives the year, unless that would hide the next one.
    let starts: Vec<(usize, Date)> = columns
        .iter()
        .enumerate()
        .filter_map(|(w, ws)| {
            (0..7)
                .filter_map(|i| ws.checked_add(jiff::Span::new().days(i)).ok())
                .find(|d| *d >= first && *d <= last && (d.day() == 1 || *d == first))
                .map(|d| (CAL_LABEL + w * cw, d))
        })
        .collect();
    // Where names collide the later one wins if it starts a year.
    let mut placed: Vec<(usize, String)> = Vec::new();
    for (i, (x, d)) in starts.iter().enumerate() {
        let long = d.strftime("%b %Y").to_string();
        let room = starts.get(i + 1).is_none_or(|n| n.0 > x + long.len());
        let name = if d.month() == 1 || (i == 0 && room) {
            long
        } else {
            d.strftime("%b").to_string()
        };
        match placed.last() {
            Some((px, pn)) if px + pn.len() >= *x => {
                if d.month() == 1 {
                    placed.pop();
                    placed.push((*x, name));
                }
            }
            _ => placed.push((*x, name)),
        }
    }
    let mut top = vec![' '; CAL_LABEL + weeks * cw + 9];
    for (x, name) in placed {
        for (j, ch) in name.chars().enumerate() {
            if let Some(c) = top.get_mut(x + j) {
                *c = ch;
            }
        }
    }
    let mut lines = vec![Line::from(span(
        top.into_iter().collect::<String>().trim_end().to_owned(),
        t.dim(),
    ))];

    let mut spots = Vec::new();
    for (wd, name) in WEEKDAYS.iter().enumerate() {
        let label = if cw > 1 || wd % 2 == 0 { name } else { "" };
        let mut l = vec![span(format!("  {label:<3}  "), t.dim())];
        for (w, ws) in columns.iter().enumerate() {
            let Ok(d) = ws.checked_add(jiff::Span::new().days(wd as i64)) else {
                continue;
            };
            let Some(n) =
                (d >= first && d <= last).then(|| days[(d - first).get_days() as usize].1)
            else {
                l.push(span(" ".repeat(cw), t.text()));
                continue;
            };
            let gap = usize::from(cw > 1);
            let (ch, color) = t.heat(n, max);
            let shaded = t.name == "terminal";
            let (text, style) = if cw >= 3 && !shaded && n > 0 {
                (
                    format!("{:>1$}", d.day(), cw - gap),
                    Style::new().fg(ink(t, color)).bg(color),
                )
            } else if cw >= 3 && n == 0 {
                (
                    format!("{:>1$}", d.day(), cw - gap),
                    Style::new().fg(t.line),
                )
            } else if n == 0 {
                (
                    "·".to_owned() + &" ".repeat(cw - 1 - gap),
                    Style::new().fg(t.line),
                )
            } else {
                let ch = if shaded { ch } else { '■' };
                (ch.to_string().repeat(cw - gap), Style::new().fg(color))
            };
            let style = if cursor == Some((d - first).get_days() as usize) {
                Style::new().fg(t.on_accent).bg(t.accent)
            } else {
                style
            };
            l.push(span(text, style));
            l.push(span(" ".repeat(gap), t.text()));
            let next = d.tomorrow().unwrap_or(d);
            spots.push(Spot {
                index: (d - first).get_days() as usize,
                x: CAL_LABEL + w * cw,
                y: 1 + wd,
                w: cw - gap,
                from: when::midnight(d),
                to: when::midnight(next),
            });
        }
        lines.push(Line::from(l));
    }
    Some(Calendar {
        lines,
        scale: scale(t),
        spots,
        columns,
        cw,
    })
}

/// Months from the one holding `first` to the one holding `d`.
pub fn month_index(first: Date, d: Date) -> usize {
    let m = |d: Date| i32::from(d.year()) * 12 + i32::from(d.month());
    (m(d) - m(first)).max(0) as usize
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Months as a grid, one row per year, for spans too long to show by day.
/// Shows the newest `rows` years.
pub fn year_calendar(
    t: &Theme,
    days: &[(Date, u32)],
    rows: usize,
    cursor: Option<usize>,
) -> Calendar {
    let mut months: std::collections::BTreeMap<(i16, i8), u32> = Default::default();
    for (d, n) in days {
        *months.entry((d.year(), d.month())).or_default() += n;
    }
    let max = months.values().copied().max().unwrap_or(0);
    let (first, last) = match (days.first(), days.last()) {
        (Some(a), Some(z)) => (a.0, z.0),
        _ => {
            return Calendar {
                lines: Vec::new(),
                scale: scale(t),
                spots: Vec::new(),
                columns: Vec::new(),
                cw: 0,
            };
        }
    };
    const W: usize = 5;
    let mut head = vec![span(" ".repeat(CAL_LABEL), t.dim())];
    for m in MONTHS {
        head.push(span(format!("{m:>4} "), t.dim()));
    }
    let mut lines = vec![Line::from(head)];
    let mut spots = Vec::new();
    let years: Vec<i16> = (first.year()..=last.year()).collect();
    let shown = &years[years.len().saturating_sub(rows.max(1))..];
    for (y, year) in shown.iter().enumerate() {
        let mut l = vec![span(format!("  {year:<5}"), t.dim())];
        for m in 1..=12i8 {
            let Ok(start) = Date::new(*year, m, 1) else {
                continue;
            };
            let end = start.last_of_month();
            if end < first || start > last {
                l.push(span(" ".repeat(W), t.text()));
                continue;
            }
            let n = months.get(&(*year, m)).copied().unwrap_or(0);
            let (_, color) = t.heat(n, max);
            let style = if n == 0 {
                Style::new().fg(t.line)
            } else if t.name == "terminal" {
                Style::new().fg(color)
            } else {
                Style::new().fg(ink(t, color)).bg(color)
            };
            let text = if n == 0 {
                "·".to_owned()
            } else if n > 9999 {
                "9k+".to_owned()
            } else {
                n.to_string()
            };
            let style = if cursor == Some(month_index(first, start)) {
                Style::new().fg(t.on_accent).bg(t.accent)
            } else {
                style
            };
            l.push(span(format!("{text:>4}"), style));
            l.push(span(" ", t.text()));
            let from = when::midnight(start.max(first));
            let to = when::midnight(end.min(last).tomorrow().unwrap_or(end));
            spots.push(Spot {
                index: month_index(first, start),
                x: CAL_LABEL + (m as usize - 1) * W,
                y: 1 + y,
                w: W - 1,
                from,
                to,
            });
        }
        lines.push(Line::from(l));
    }
    if shown.len() < years.len() {
        lines.push(Line::from(span(
            format!(
                "{}earlier years are hidden; make the window taller",
                " ".repeat(CAL_LABEL)
            ),
            t.dim(),
        )));
    }
    Calendar {
        lines,
        scale: scale(t),
        spots,
        columns: Vec::new(),
        cw: W,
    }
}

pub const LANE_LABEL: usize = 12;

/// One lane per user (more if sessions overlap) and one for the machine.
pub fn timeline(
    c: &Ctx,
    from: i64,
    to: i64,
    width: usize,
    pass: &dyn Fn(&Session) -> bool,
) -> Lines {
    let t = c.theme;
    let w = width.saturating_sub(LANE_LABEL + 1).max(10);
    let mut out = vec![axis(t, from, to, w)];
    let col = |at: i64| ((at - from) as i128 * w as i128 / (to - from).max(1) as i128) as i64;

    struct Mark {
        a: i64,
        z: i64,
        end: End,
        from_before: bool,
    }
    let mark = |start: i64, end: End| -> Option<Mark> {
        let stop = end.until(c.h.now).unwrap_or(start);
        if start >= to || stop < from {
            return None;
        }
        let a = col(start).max(0);
        let z = col(stop).clamp(a, w as i64 - 1);
        Some(Mark {
            a,
            z,
            end: if stop >= to && end != End::Open {
                End::At(stop)
            } else {
                end
            },
            from_before: start < from,
        })
    };
    let draw = |lanes: &mut Vec<Vec<Option<(char, Color)>>>, m: &Mark, color: Color, max: usize| {
        let (a, z) = (m.a as usize, m.z as usize);
        let z = if m.end == End::Crash {
            (a + 1).min(w - 1)
        } else {
            z
        };
        let free = lanes
            .iter()
            .position(|l| l[a..=z].iter().all(Option::is_none));
        let i = free.unwrap_or_else(|| {
            if lanes.len() < max {
                lanes.push(vec![None; w]);
            }
            lanes.len() - 1
        });
        lanes[i][a..=z].fill(Some(('━', color)));
        if !m.from_before && z > a {
            lanes[i][a] = Some(('├', color));
        }
        lanes[i][z] = match m.end {
            End::Open => Some(('●', t.good)),
            End::Crash => Some(('x', t.bad)),
            _ if z > a => Some(('┤', color)),
            _ => Some(('╸', color)),
        };
    };
    let mut add = |label: &str, label_color: Color, lanes: Vec<Vec<Option<(char, Color)>>>| {
        for (i, lane) in lanes.into_iter().enumerate() {
            let name = if i == 0 { label } else { "" };
            let mut l = vec![
                span(" ", t.text()),
                span("", t.text()),
                cell(name, LANE_LABEL - 1, label_color),
            ];
            l.extend(lane.into_iter().map(|x| match x {
                Some((ch, color)) => span(ch.to_string(), color),
                None => span(" ", t.text()),
            }));
            out.push(Line::from(l));
        }
    };
    for user in c.users {
        let mut lanes = vec![vec![None; w]];
        let color = name_color(c, user);
        let mut any = false;
        let mine =
            c.h.sessions
                .iter()
                .rev()
                .filter(|s| s.user == *user && pass(s));
        for m in mine.filter_map(|s| mark(s.start, s.end)) {
            any = true;
            draw(&mut lanes, &m, color, 3);
        }
        if any {
            add(user, color, lanes);
        }
    }
    let mut lanes = vec![vec![None; w]];
    for b in c.h.boots.iter().rev() {
        // Draw a crashed boot up to its last sign of life.
        let (end, crash) = match b.end {
            End::Crash if b.seen > b.start => (End::At(b.seen), true),
            e => (e, false),
        };
        if let Some(m) = mark(b.start, end) {
            draw(&mut lanes, &m, t.dim, 1);
            if crash && b.seen < to {
                lanes[0][m.z as usize] = Some(('x', t.bad));
            }
        }
    }
    add("system", t.dim, lanes);
    out
}

fn axis(t: &Theme, from: i64, to: i64, w: usize) -> Line<'static> {
    const STEPS: [i64; 15] = [
        5 * MIN,
        10 * MIN,
        15 * MIN,
        30 * MIN,
        HOUR,
        2 * HOUR,
        3 * HOUR,
        6 * HOUR,
        12 * HOUR,
        DAY,
        2 * DAY,
        7 * DAY,
        14 * DAY,
        30 * DAY,
        90 * DAY,
    ];
    let span_ = (to - from).max(1);
    let step = STEPS
        .into_iter()
        .find(|s| s * w as i64 / span_ >= 8)
        .unwrap_or(365 * DAY);
    let mut row: Vec<(char, Style)> = vec![(' ', t.dim()); w];
    let mut day = when::date(from);
    let mut n = 0i64;
    // Walk local midnights, so that labels stay right across clock changes.
    'days: while n < 400 {
        let midnight = when::midnight(day);
        let mut at = midnight;
        loop {
            if at >= to {
                break 'days;
            }
            if at >= from {
                let x = ((at - from) as i128 * w as i128 / span_ as i128) as usize;
                let (fmt, style) = if at == midnight {
                    ("%-d %b", t.text())
                } else {
                    ("%H:%M", t.dim())
                };
                let label = when::strftime(fmt, at);
                if x + label.len() <= w && (x == 0 || row[x - 1].0 == ' ') {
                    for (i, ch) in label.chars().enumerate() {
                        row[x + i] = (ch, style);
                    }
                }
            }
            at += step.min(DAY);
            if step >= DAY || at >= midnight + 23 * HOUR + 59 * MIN {
                break;
            }
        }
        let days = (step / DAY).max(1);
        match day.checked_add(jiff::Span::new().days(days)) {
            Ok(d) => day = d,
            Err(_) => break,
        }
        n += 1;
    }
    let mut l = vec![span(" ".repeat(LANE_LABEL), t.dim())];
    l.extend(row.into_iter().map(|(c, s)| span(c.to_string(), s)));
    Line::from(l)
}
