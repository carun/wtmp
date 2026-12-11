//! Drawing the dashboard.

use super::state::{App, Ask, Chart, Col, Hit, Item, Modal, Panel, Sort, View};
use crate::model::{End, Session};
use crate::query;
use crate::stats::{self, By, Stats};
use crate::theme::{Level, Theme, cell, cell_right, span};
use crate::view::{self, Bars, Lines};
use crate::{report, when};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Widget};

pub fn draw(app: &mut App, f: &mut Frame) {
    let area = f.area();
    app.hits.clear();
    app.chart = None;
    let t = app.theme;
    f.buffer_mut()
        .set_style(area, Style::new().fg(t.fg).bg(t.bg));
    if area.width < 60 || area.height < 16 {
        let msg = format!(
            "wtmp needs at least 60x16; this is {}x{}",
            area.width, area.height
        );
        f.render_widget(Paragraph::new(msg), area);
    } else {
        header(app, f, row(area, 0));
        rule(t, f, row(area, 1));
        let body = Rect {
            y: area.y + 2,
            height: area.height - 4,
            ..area
        };
        match app.view {
            View::Overview => overview(app, f, body),
            View::Sessions => sessions(app, f, body),
            View::Timeline => timeline(app, f, body),
            View::Boots => boots(app, f, body),
            View::Users => users(app, f, body),
            View::Stats => statistics(app, f, body),
        }
        rule(t, f, row(area, area.height - 2));
        footer(app, f, row(area, area.height - 1));
        if app.modal.is_some() {
            modal(app, f, area);
        }
    }
    finish(f.buffer_mut(), t, app.level);
}

/// Fits the colours to what the terminal can show.
fn finish(buf: &mut Buffer, t: &Theme, level: Level) {
    let plain = t.name == "terminal" || level == Level::None;
    for c in &mut buf.content {
        // Without reliable background colours, show the selection by swapping colours.
        if plain && (c.bg == t.select || c.bg == t.accent) && c.bg != Color::Reset {
            c.fg = Color::Reset;
            c.bg = Color::Reset;
            c.modifier.insert(Modifier::REVERSED);
        }
        c.fg = level.color(c.fg);
        c.bg = level.color(c.bg);
    }
}

fn row(a: Rect, n: u16) -> Rect {
    Rect {
        y: a.y + n,
        height: 1,
        ..a
    }
}

fn rule(t: &Theme, f: &mut Frame, a: Rect) {
    let w = a.width.saturating_sub(2) as usize;
    f.render_widget(Line::from(span(format!(" {}", "─".repeat(w)), t.line)), a);
}

/// Draws lines from the top of `a`, returning how many rows they took.
fn lines(f: &mut Frame, a: Rect, l: &Lines) -> u16 {
    let n = (l.len() as u16).min(a.height);
    for (i, line) in l.iter().take(n as usize).enumerate() {
        line.render(row(a, i as u16), f.buffer_mut());
    }
    n
}

fn below(a: Rect, n: u16) -> Rect {
    let n = n.min(a.height);
    Rect {
        y: a.y + n,
        height: a.height - n,
        ..a
    }
}

fn header(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let mut x = a.x + 1;
    let mut put = |f: &mut Frame, s: Span<'static>| {
        let w = s.width() as u16;
        let r = Rect {
            x,
            width: w.min(a.right().saturating_sub(x)),
            ..a
        };
        f.render_widget(s, r);
        x += w;
        r
    };
    put(f, span("wtmp ", t.title()));
    for (i, v) in View::ALL.into_iter().enumerate() {
        let on = v == app.view;
        // On narrow screens only the current tab keeps its name.
        let text = if a.width >= 80 || on {
            format!(" {} {} ", i + 1, v.name())
        } else {
            format!(" {} ", i + 1)
        };
        let style = if on {
            Style::new()
                .fg(t.on_accent)
                .bg(t.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            t.dim()
        };
        let r = put(f, span(text, style));
        app.hits.push((r, Hit::Tab(v)));
    }
    let period = app.period.name(app.h.now);
    let status = match (&app.load_error, app.live) {
        (Some(_), _) => span("! ERROR", t.bad),
        (_, true) => span("● LIVE", t.good),
        _ => span("‖ PAUSED", t.dim),
    };
    let room = a.right().saturating_sub(x) as usize;
    let label = span(format!(" {period} "), t.text());
    // The symbol alone will do when there's no room for the word.
    let symbol: String = status.content.chars().take(1).collect();
    let short = Span::styled(symbol, status.style);
    let right = [
        vec![status, label.clone()],
        vec![short, label.clone()],
        vec![label],
    ]
    .into_iter()
    .map(Line::from)
    .find(|l| l.width() <= room)
    .unwrap_or_default();
    let w = (right.width() as u16).min(room as u16);
    let r = Rect {
        x: a.right() - w,
        width: w,
        ..a
    };
    f.render_widget(right, r);
    app.hits.push((r, Hit::Period));
}

fn footer(app: &App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    if let Some(e) = &app.load_error {
        f.render_widget(span(format!("  {e}"), t.bad), a);
        return;
    }
    if let Some((text, bad)) = app.toast() {
        f.render_widget(
            span(format!("  {text}"), if bad { t.bad } else { t.good }),
            a,
        );
        return;
    }
    let own: &[(&str, &str)] = match app.view {
        _ if app.editing.is_some() => &[("enter", "done"), ("esc", "cancel"), ("ctrl-u", "clear")],
        View::Overview => &[("tab", "next panel"), ("enter", "open")],
        View::Sessions => &[
            ("/", "filter"),
            ("enter", "details"),
            ("s", "sort"),
            ("c", "columns"),
            ("y", "copy"),
        ],
        View::Timeline => &[
            ("+ -", "zoom"),
            ("← →", "move"),
            ("0", "today"),
            ("/", "filter"),
        ],
        View::Boots => &[("enter", "its sessions")],
        View::Users => &[("enter", "their sessions")],
        View::Stats => &[("← →", "group by"), ("enter", "open"), ("/", "filter")],
    };
    let common: &[(&str, &str)] = &[
        ("t", "range"),
        ("ctrl-p", "commands"),
        ("?", "help"),
        ("q", "quit"),
        ("T", "theme"),
        ("L", "live"),
    ];
    let mut l = Line::from(" ");
    let rest = if app.editing.is_some() {
        &[][..]
    } else {
        common
    };
    for (k, what) in own.iter().chain(rest) {
        let part = [
            span(format!(" {k} "), t.title()),
            span(format!("{what}  "), t.dim()),
        ];
        if l.width() + part.iter().map(Span::width).sum::<usize>() > a.width as usize {
            break;
        }
        l.spans.extend(part);
    }
    f.render_widget(l, a);
}

// ---- overview --------------------------------------------------------------

fn overview(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let range = app.range();
    let s = Stats::new(&app.h, range);
    let width = a.width as usize;
    let roomy = !app.compact && a.height >= 20;
    let gap = u16::from(roomy);

    let kpis = view::kpis(&app.ctx(), &s, width);
    let counts = s.heat;
    let mut left = below(a, gap);
    left = below(left, lines(f, left, &kpis));
    left = below(left, 1);

    // Give the list of who's on whatever the fixed parts leave over, within reason.
    let fixed = 1 + 1 + 9 + gap + 1 + 2;
    let max = left.height.saturating_sub(fixed).clamp(2, 6) as usize;
    let now = view::now(&app.ctx(), max);
    panel(app, f, &mut left, Panel::Now, "Now".into(), now, a.width);
    left = below(left, gap);

    // The heatmap, with rankings beside it.
    let cw = if width >= 100 { 2 } else { 1 };
    let heat_w = (7 + 24 * cw + 3) as u16;
    let focus = app.panel == Panel::Heat;
    let mut title = "Logins by day and hour".to_owned();
    if focus {
        title = view::heat_caption(&counts, app.heat);
    }
    let heat = view::heatmap(t, &counts, cw, focus.then_some(app.heat));
    let grid = Rect {
        y: left.y + 2,
        x: left.x + 7,
        ..left
    };
    for d in 0..7u16 {
        for h in 0..24u16 {
            let r = Rect {
                x: grid.x + h * cw as u16,
                y: grid.y + d,
                width: cw as u16,
                height: 1,
            };
            app.hits.push((r, Hit::Heat(d as usize, h as usize)));
        }
    }
    let mut under = left;
    panel(app, f, &mut under, Panel::Heat, title, heat, heat_w);

    let mut side = Rect {
        x: left.x + heat_w,
        width: left.width.saturating_sub(heat_w + 2),
        height: 9.min(left.height),
        ..left
    };
    let ctx_users = app.users.clone();
    for (p, by, rows, name) in [
        (Panel::Who, By::User, 3, "Who"),
        (Panel::How, By::Service, 3, "How"),
    ] {
        let ranks = app.ranks_all(by);
        let o = Bars {
            width: side.width as usize,
            max: rows,
            label: (side.width as usize / 3).clamp(6, 14),
            delta: false,
            cursor: (app.panel == p).then_some(app.rows[p as usize]),
        };
        let bars = {
            let c = view::Ctx {
                h: &app.h,
                range,
                theme: t,
                users: &ctx_users,
            };
            view::bars(t, &ranks, &o, &|k| report::rank_color(&c, by, k))
        };
        let skip = o.cursor.map_or(0, |c| (c + 1).saturating_sub(rows));
        let on = app.panel == p;
        f.render_widget(heading(t, name, on).spans.remove(1), row(side, 0));
        app.hits.push((row(side, 0), Hit::Panel(p)));
        lines(f, below(side, 1), &bars);
        for i in 0..bars.len().min(rows).min(ranks.len()) {
            app.hits
                .push((row(side, 1 + i as u16), Hit::Row(p, skip + i)));
        }
        side = below(side, 5);
        if side.height == 0 {
            break;
        }
    }

    left = below(under, gap);
    if left.height >= 2 {
        let max = left.height as usize - 1;
        let focus = app.panel == Panel::Alerts;
        let skip = if focus {
            (app.rows[Panel::Alerts as usize] + 1).saturating_sub(max)
        } else {
            0
        };
        let mut l: Lines = app
            .alerts
            .iter()
            .skip(skip)
            .take(max)
            .map(|x| view::alert_line(t, x, width - 2))
            .collect();
        if l.is_empty() {
            l.push(Line::from(span("  Nothing unusual", t.good)));
        }
        let n = app.alerts.len();
        let title = if n > max {
            format!("Worth a look ({n})")
        } else {
            "Worth a look".into()
        };
        panel(app, f, &mut left, Panel::Alerts, title, l, a.width);
    }
}

fn heading(t: &Theme, text: &str, on: bool) -> Line<'static> {
    let mark = if on { "▸ " } else { "  " };
    let style = if on {
        t.title().add_modifier(Modifier::UNDERLINED)
    } else {
        t.title()
    };
    Line::from(vec![span(mark, t.accent), span(text, style)])
}

/// A titled part of the overview, `width` columns wide; moves `a` past it.
fn panel(
    app: &mut App,
    f: &mut Frame,
    a: &mut Rect,
    p: Panel,
    title: String,
    mut body: Lines,
    width: u16,
) {
    let t = app.theme;
    let on = app.panel == p;
    let here = Rect {
        width: width.min(a.width),
        ..*a
    };
    let head = row(here, 0);
    f.render_widget(heading(t, &title, on), head);
    app.hits.push((head, Hit::Panel(p)));
    let max = here.height.saturating_sub(1) as usize;
    let skip = match p {
        Panel::Alerts if on => (app.rows[p as usize] + 1).saturating_sub(max),
        _ => 0,
    };
    let rows = app.panel_len(p).saturating_sub(skip).min(body.len());
    for (i, l) in body.iter_mut().enumerate().take(rows) {
        if on && i + skip == app.rows[p as usize] {
            *l = view::pad(std::mem::take(l), here.width as usize).style(Style::new().bg(t.select));
        }
        app.hits
            .push((row(here, 1 + i as u16), Hit::Row(p, i + skip)));
    }
    let n = lines(f, below(here, 1), &body);
    *a = below(*a, n + 1);
}

// ---- sessions --------------------------------------------------------------

fn filter_bar(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let mut l = Line::from(span("  / ", t.title()));
    let editing = app.editing.is_some();
    if app.filter.is_empty() && !editing {
        l.spans.push(span(
            "type / to filter: user:name  from:10.*  is:active  longer:1h",
            t.dim(),
        ));
    } else {
        l.spans.push(span(
            app.filter.clone(),
            if app.filter_error.is_some() {
                t.bad
            } else {
                t.fg
            },
        ));
    }
    let end = a.x + l.width() as u16;
    let right = match &app.filter_error {
        Some(e) => span(format!("{e} "), t.bad),
        None => span(
            format!("{} of {} ", app.found.len(), app.in_period),
            t.dim(),
        ),
    };
    f.render_widget(l, a);
    let w = (right.width() as u16).min(a.width.saturating_sub(end - a.x + 1));
    f.render_widget(
        right,
        Rect {
            x: a.right() - w,
            width: w,
            ..a
        },
    );
    if editing {
        f.set_cursor_position(Position::new(end.min(a.right() - 1), a.y));
    }
    app.hits.push((a, Hit::Filter));
}

fn col_width(c: Col, grouped: bool, wide: bool) -> usize {
    match c {
        Col::User => 11 + 4 * usize::from(wide),
        Col::From => 19 + 10 * usize::from(wide),
        Col::Via => 15,
        Col::Tty => 8,
        Col::Started if grouped => 9,
        Col::Started | Col::Ended => 18,
        Col::Lasted => 10,
        Col::Id => 8,
    }
}

fn session_line(app: &App, s: &Session, on: bool, width: usize, wide: bool) -> Line<'static> {
    let t = app.theme;
    let grouped = app.sort == Sort::Newest;
    let now = app.h.now;
    let mut l = Line::from(span(if on { "  ▸ " } else { "    " }, t.accent));
    for c in &app.columns {
        let w = col_width(*c, grouped, wide);
        let pad = w - 1;
        l.spans.push(match c {
            Col::User => cell(&s.user, pad, view::user_color(&app.ctx(), s)),
            Col::From => cell(s.from(), pad, if s.remote() { t.text() } else { t.dim() }),
            Col::Via => view::badge(t, s.via(), pad),
            Col::Tty => cell(&s.tty, pad, t.dim()),
            Col::Started if grouped => cell(&when::strftime("%H:%M", s.start), pad, t.text()),
            Col::Started => cell(&when::short(s.start, now), pad, t.text()),
            Col::Ended => cell(
                &s.end.time().map_or(String::new(), |e| when::short(e, now)),
                pad,
                t.text(),
            ),
            Col::Lasted => cell_right(
                &s.lasted(now),
                pad,
                match s.end {
                    End::Open => t.good,
                    End::Crash => t.bad,
                    _ => t.fg,
                },
            ),
            Col::Id => cell(&s.id.to_string(), pad, t.dim()),
        });
        l.spans.push(span(" ", t.text()));
    }
    if s.end == End::Open {
        let room = width.saturating_sub(l.width() + 1);
        l.spans
            .push(span(if room >= 8 { "● active" } else { "●" }, t.good));
    }
    if on {
        l = view::pad(l, width).style(Style::new().bg(t.select));
    }
    l
}

fn sessions(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    filter_bar(app, f, row(a, 0));
    let wide = a.width >= 100;
    let grouped = app.sort == Sort::Newest;
    let mut head = Line::from(span("    ", t.dim()));
    for c in &app.columns {
        let w = col_width(*c, grouped, wide) - 1;
        let name = c.name().to_uppercase();
        let s = if *c == Col::Lasted {
            cell_right(&name, w, t.dim())
        } else {
            cell(&name, w, t.dim())
        };
        head.spans.extend([s, span(" ", t.dim())]);
    }
    f.render_widget(head, row(a, 2));
    let list = below(a, 3);
    app.page = list.height as usize;
    if app.items.is_empty() {
        let text = if app.in_period == 0 {
            "No logins in this period; press t to change it"
        } else {
            "Nothing matches; press esc to clear the filter"
        };
        f.render_widget(span(format!("    {text}"), t.dim()), row(below(list, 1), 0));
        return;
    }
    let at = app.at[View::Sessions as usize];
    let cursor = app
        .items
        .iter()
        .position(|i| matches!(i, Item::Session(n) if *n == at))
        .unwrap_or(0);
    // Keep the selection about two thirds of the way down, once it gets there.
    let height = list.height as usize;
    let top = (cursor + 1 + height / 3)
        .saturating_sub(height)
        .min(app.items.len().saturating_sub(height));
    for (i, item) in app.items.iter().skip(top).take(height).enumerate() {
        let r = row(list, i as u16);
        match item {
            Item::Day(d) => {
                f.render_widget(
                    span(format!("  {}", when::day_name(*d, app.h.now)), t.title()),
                    r,
                );
            }
            Item::Session(n) => {
                let s = &app.h.sessions[app.found[*n]];
                f.render_widget(session_line(app, s, *n == at, a.width as usize, wide), r);
                app.hits.push((r, Hit::List(*n)));
            }
        }
    }
    scrollbar(t, f, list, top, app.items.len());
}

fn scrollbar(t: &Theme, f: &mut Frame, a: Rect, top: usize, len: usize) {
    let h = a.height as usize;
    if len <= h || h < 2 {
        return;
    }
    let size = (h * h / len).max(1);
    let y = top * (h - size) / (len - h);
    for i in y..(y + size).min(h) {
        let r = Rect {
            x: a.right() - 1,
            width: 1,
            ..row(a, i as u16)
        };
        f.render_widget(span("▐", t.line), r);
    }
}

// ---- timeline --------------------------------------------------------------

fn timeline(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let (from, to) = app.window;
    let fmt = "%a %-d %b %H:%M";
    let until = if to >= app.h.now {
        "now".into()
    } else {
        when::strftime(fmt, to)
    };
    let title = format!(
        "{} to {until}  ({})",
        when::strftime(fmt, from),
        when::human(to - from)
    );
    filter_bar(app, f, row(a, 0));
    f.render_widget(view::title(t, &title), row(a, 2));

    // Match on the filter but not the period: the timeline has its own window.
    let shown: std::collections::HashSet<_> = app
        .query
        .filter(app.h.sessions.iter(), app.h.now)
        .into_iter()
        .map(crate::watch::key)
        .collect();
    let all = view::timeline(&app.ctx(), from, to, a.width as usize - 1, &|s| {
        shown.contains(&crate::watch::key(s))
    });
    let body = below(a, 4);
    let label = view::LANE_LABEL as u16;
    let w = body.width.saturating_sub(label + 2);
    app.chart = Some(Chart {
        area: Rect {
            x: body.x + label,
            width: w,
            ..body
        },
        edges: (0..=i64::from(w))
            .map(|i| from + (to - from) * i / i64::from(w).max(1))
            .collect(),
        cw: 1,
    });
    let room = body.height.saturating_sub(1) as usize;
    app.page = room;
    let lanes = all.len() - 1;
    app.lanes_top = app.lanes_top.min(lanes.saturating_sub(room));
    all[0].clone().render(row(body, 0), f.buffer_mut());
    let visible: Lines = all.into_iter().skip(1 + app.lanes_top).collect();
    lines(f, below(body, 1), &visible);
    if let Some((x, y)) = app.drag {
        let r = Rect {
            x: x.min(y),
            width: x.abs_diff(y) + 1,
            ..body
        };
        f.buffer_mut()
            .set_style(r.intersection(body), Style::new().bg(t.select));
    }
}

// ---- boots and users -------------------------------------------------------

/// A scrolling list with the selected row highlighted.
fn list(app: &mut App, f: &mut Frame, a: Rect, rows: Lines, at: usize) {
    let t = app.theme;
    app.page = a.height as usize;
    let h = a.height as usize;
    let top = (at + 1 + h / 3)
        .saturating_sub(h)
        .min(rows.len().saturating_sub(h));
    let len = rows.len();
    for (i, mut l) in rows.into_iter().enumerate().skip(top).take(h) {
        let r = row(a, (i - top) as u16);
        if i == at {
            l = view::pad(l, a.width as usize).style(Style::new().bg(t.select));
        }
        f.render_widget(l, r);
        app.hits.push((r, Hit::List(i)));
    }
    scrollbar(t, f, a, top, len);
}

fn boots(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let s = Stats::new(&app.h, app.range());
    let mut l = vec![span(format!("  {}", view::boots_text(&s)), t.bold())];
    if let Some(u) = view::uptime_text(&s) {
        l.push(span(format!("   up {u} of the time"), t.text()));
    }
    if let Some(m) = s.longest_up {
        l.push(span(format!("   longest {}", when::human(m)), t.dim()));
    }
    f.render_widget(Line::from(l), row(a, 0));
    f.render_widget(view::boot_header(t), row(a, 2));
    let rows: Lines = app
        .boots()
        .into_iter()
        .map(|b| view::boot_line(&app.ctx(), b))
        .collect();
    let body = below(a, 3);
    if rows.is_empty() {
        f.render_widget(
            span("  No boots recorded in this period", t.dim()),
            row(body, 0),
        );
    }
    let at = app.at[View::Boots as usize];
    list(app, f, body, rows, at);
}

fn users(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    if app.users.is_empty() {
        f.render_widget(span("  Nobody has logged in yet", t.dim()), row(a, 0));
        return;
    }
    let w = 20u16;
    let at = app.at[View::Users as usize].min(app.users.len() - 1);
    let active: std::collections::HashSet<_> = app.h.active().map(|s| s.user.as_str()).collect();
    let rows: Lines = app
        .users
        .iter()
        .map(|u| {
            let dot = if active.contains(u.as_str()) {
                span("  ● ", t.good)
            } else {
                span("    ", t.dim)
            };
            Line::from(vec![
                dot,
                cell(u, w as usize - 5, view::name_color(&app.ctx(), u)),
            ])
        })
        .collect();
    let left = below(Rect { width: w, ..a }, 1);
    list(app, f, left, rows, at);
    let p = stats::profile(&app.h, app.range(), &app.users[at]);
    let right = below(
        Rect {
            x: a.x + w,
            width: a.width - w,
            ..a
        },
        1,
    );
    let cw = if right.width >= 57 { 2 } else { 1 };
    let l = view::profile(&app.ctx(), &app.users[at], &p, cw);
    lines(f, right, &l);
}

// ---- statistics ------------------------------------------------------------

fn statistics(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    filter_bar(app, f, row(a, 0));
    let found: Vec<&Session> = app.found.iter().map(|i| &app.h.sessions[*i]).collect();

    let lengths: Vec<_> = stats::lengths(&found)
        .into_iter()
        .map(|(k, n)| stats::Rank {
            key: k.into(),
            count: n,
            time: 0,
            before: None,
        })
        .collect();
    // Logins per day across the top: columns for a week, a calendar beyond.
    let days = stats::per_day(&app.h, app.range(), &found);
    drop(found);
    // "The last 7 days" touches 8 dates.
    let used = if days.len() > 8 {
        calendar(app, f, a, &days)
    } else {
        let avail = a.width as usize - 9;
        let buckets = view::buckets(&days, avail);
        let cw = (avail / buckets.len().max(1)).clamp(1, 6);
        let per = buckets.first().map_or(1, |b| b.1);
        let title = if per == 1 {
            "Logins each day".into()
        } else {
            format!("Logins every {per} days")
        };
        f.render_widget(view::title(t, &title), row(a, 2));
        f.render_widget(
            Line::from(span("drag to select ", t.dim())).right_aligned(),
            row(a, 2),
        );
        let height = (a.height as usize / 4).clamp(3, 8);
        let area = Rect {
            x: a.x + 7,
            y: a.y + 3,
            width: (buckets.len() * cw) as u16,
            height: height as u16,
        };
        let mark = app.drag.map(|(x, y)| {
            let i = |x: u16| (x.saturating_sub(area.x) / cw as u16) as usize;
            (i(x.min(y)), i(x.max(y)))
        });
        let chart = view::columns(t, &buckets, cw, height, mark);
        let mut edges: Vec<i64> = buckets.iter().map(|b| when::midnight(b.0)).collect();
        if let Some((d, n, _)) = buckets.last() {
            let end = d
                .checked_add(jiff::Span::new().days(*n as i64))
                .unwrap_or(*d);
            edges.push(when::midnight(end));
        }
        app.chart = Some(Chart {
            area,
            edges,
            cw: cw as u16,
        });
        lines(f, below(a, 3), &chart)
    };
    let mut rest = below(a, 3 + used + 1);

    // Session lengths on the left, rankings on the right.
    let half = (a.width / 2 - 3).min(46);
    let left = Rect {
        width: half - 3,
        ..rest
    };
    f.render_widget(view::title(t, "How long sessions last"), row(left, 0));
    let inner = Rect {
        x: left.x + 2,
        width: left.width - 2,
        ..below(left, 1)
    };
    let top = lengths.iter().map(|r| r.count).max().unwrap_or(0);
    if top == 0 {
        f.render_widget(span("Nothing in this period", t.dim()), row(inner, 0));
    } else {
        for (i, r) in lengths.iter().enumerate().take(inner.height as usize) {
            let o = Bars {
                width: inner.width as usize,
                max: 1,
                label: 9,
                delta: false,
                cursor: None,
            };
            let mut one = vec![r.clone()];
            // Scale every bar against the longest one.
            one.push(stats::Rank {
                count: top,
                ..r.clone()
            });
            let l = view::bars(t, &one, &o, &|_| t.hues[3]);
            if r.count > 0 {
                lines(f, row(inner, i as u16), &l);
            } else {
                let zero = Line::from(vec![
                    cell(&r.key, 10, t.dim()),
                    cell_right("0", inner.width as usize - 11, t.dim()),
                ]);
                f.render_widget(zero, row(inner, i as u16));
            }
        }
    }

    rest = Rect {
        x: rest.x + half,
        width: rest.width - half - 1,
        ..rest
    };
    let mut l = Line::from(span("By ", t.title()));
    for by in By::ALL {
        let style = if by == app.by {
            t.title().add_modifier(Modifier::UNDERLINED)
        } else {
            t.dim()
        };
        l.spans.extend([span(by.name(), style), span(" ", t.dim())]);
    }
    f.render_widget(l, row(rest, 0));
    let ranks = app.ranks(app.by);
    let body = below(rest, 1);
    app.page = body.height as usize;
    let at = app.at[View::Stats as usize].min(ranks.len().saturating_sub(1));
    let o = Bars {
        width: rest.width as usize,
        max: body.height as usize,
        label: (rest.width as usize / 4).clamp(9, 24),
        delta: rest.width >= 36 && app.range().previous(&app.h).is_some(),
        cursor: Some(at),
    };
    let bars = view::bars(t, &ranks, &o, &|k| {
        report::rank_color(&app.ctx(), app.by, k)
    });
    lines(f, body, &bars);
    let skip = (at + 1).saturating_sub(o.max);
    for i in 0..bars.len().min(ranks.len()).min(body.height as usize) {
        app.hits.push((row(body, i as u16), Hit::List(skip + i)));
    }
}

/// Draws a calendar under the filter, returning the lines it took after the
/// title. Clicking a day or month shows just that; dragging selects weeks.
fn calendar(app: &mut App, f: &mut Frame, a: Rect, days: &[(jiff::civil::Date, u32)]) -> u16 {
    let t = app.theme;
    let width = a.width as usize;
    // Leave room below for the session lengths.
    let room = (a.height as usize).saturating_sub(3 + 1 + 9);
    let (cal, title) = match view::calendar(t, days, width) {
        Some(c) => (c, "Logins each day"),
        None => (
            view::year_calendar(t, days, room.saturating_sub(3).max(1)),
            "Logins each month",
        ),
    };
    f.render_widget(view::title(t, title), row(a, 2));
    f.render_widget(cal.scale.clone().right_aligned(), row(a, 2));
    let top = below(a, 3);
    let mut l = cal.lines.clone();
    if let Some(note) = cal.note.clone()
        && a.height as usize >= 3 + l.len() + 2 + 9
    {
        l.push(note);
    }
    let used = lines(f, top, &l);
    for s in &cal.spots {
        let r = Rect {
            x: top.x + s.x as u16,
            y: top.y + s.y as u16,
            width: s.w as u16,
            height: 1,
        }
        .intersection(top);
        if !r.is_empty() {
            app.hits.push((r, Hit::Time(s.from, s.to)));
        }
    }
    if !cal.columns.is_empty() {
        let range = app.range();
        let clip = |d: jiff::civil::Date| when::midnight(d).clamp(range.from, range.to);
        let mut edges: Vec<i64> = cal.columns.iter().map(|d| clip(*d)).collect();
        if let Some(d) = cal.columns.last() {
            edges.push(clip(d.checked_add(jiff::Span::new().days(7)).unwrap_or(*d)));
        }
        if let Some(e) = edges.first_mut() {
            *e = range.from.max(when::midnight(days[0].0));
        }
        let area = Rect {
            x: top.x + view::CAL_LABEL as u16,
            y: top.y + 1,
            width: (cal.columns.len() * cal.cw) as u16,
            height: 7,
        }
        .intersection(top);
        if let Some((x, y)) = app.drag {
            let r = Rect {
                x: area.x + (x.min(y) - area.x) / cal.cw as u16 * cal.cw as u16,
                width: ((x.max(y) - area.x) / cal.cw as u16 + 1
                    - (x.min(y) - area.x) / cal.cw as u16)
                    * cal.cw as u16,
                ..area
            };
            f.buffer_mut()
                .set_style(r.intersection(area), Style::new().bg(t.select));
        }
        app.chart = Some(Chart {
            area,
            edges,
            cw: cal.cw as u16,
        });
    }
    used
}

// ---- popups ----------------------------------------------------------------

fn popup(t: &Theme, f: &mut Frame, area: Rect, title: &str, w: u16, h: u16) -> Rect {
    let (w, h) = ((w + 4).min(area.width), (h + 2).min(area.height));
    let r = Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 3,
        width: w,
        height: h,
    };
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(t.accent))
        .title(span(format!(" {title} "), t.title()))
        .style(Style::new().fg(t.fg).bg(t.bg));
    let inner = block.inner(r);
    f.render_widget(block, r);
    Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    }
}

fn modal(app: &mut App, f: &mut Frame, area: Rect) {
    let t = app.theme;
    match &mut app.modal {
        None => {}
        Some(Modal::Help { top }) => {
            let l = help(t);
            let r = popup(
                t,
                f,
                area,
                "Help: ↑↓ to scroll, esc to close",
                72,
                l.len() as u16,
            );
            *top = (*top).min(l.len().saturating_sub(r.height as usize));
            lines(f, r, &l.into_iter().skip(*top).collect());
        }
        Some(Modal::Input { ask, typed }) => {
            let (title, hint) = match ask {
                Ask::FilterName => ("Save this filter as", "A name to find it by"),
                Ask::Period => (
                    "Show logins since",
                    "Such as 14d, 36h, yesterday or 2026-12-01",
                ),
            };
            let r = popup(t, f, area, title, 50, 2);
            f.render_widget(span(typed.clone(), t.text()), row(r, 0));
            f.render_widget(span(hint, t.dim()), row(r, 1));
            let x = r.x + typed.chars().count() as u16;
            f.set_cursor_position(Position::new(x.min(r.right()), r.y));
        }
        Some(Modal::Menu {
            title,
            all,
            shown,
            at,
            typed,
        }) => {
            let w = all
                .iter()
                .map(|c| c.label.chars().count() + c.hint.chars().count() + 8)
                .max()
                .unwrap_or(0);
            let extra = u16::from(typed.is_some());
            let room = area.height.saturating_sub(4).min(18 + extra);
            let h = (all.len() as u16 + extra).min(room);
            let mut r = popup(t, f, area, title, (w as u16).clamp(30, 64), h);
            if let Some(text) = typed {
                f.render_widget(
                    Line::from(vec![span("> ", t.title()), span(text.clone(), t.text())]),
                    row(r, 0),
                );
                f.set_cursor_position(Position::new(r.x + 2 + text.chars().count() as u16, r.y));
                r = below(r, 1);
                if shown.is_empty() {
                    f.render_widget(span("  Nothing matches", t.dim()), row(r, 0));
                }
            }
            let height = r.height as usize;
            let top = (*at + 1).saturating_sub(height);
            let mut hits = Vec::new();
            for (n, i) in shown.iter().enumerate().skip(top).take(height) {
                let c = &all[*i];
                let here = row(r, (n - top) as u16);
                let mark = match c.on {
                    Some(true) => "[x] ",
                    Some(false) => "[ ] ",
                    None if n == *at => "▸ ",
                    None => "  ",
                };
                let gap = (here.width as usize).saturating_sub(
                    mark.chars().count() + c.label.chars().count() + c.hint.chars().count(),
                );
                let mut l = Line::from(vec![
                    span(mark, t.accent),
                    span(c.label.clone(), t.text()),
                    span(" ".repeat(gap), t.text()),
                    span(c.hint.clone(), t.dim()),
                ]);
                if n == *at {
                    l = l.style(Style::new().bg(t.select));
                }
                f.render_widget(l, here);
                hits.push((here, Hit::Choice(n)));
            }
            app.hits.extend(hits);
        }
        Some(Modal::Details) => {
            let Some(s) = app.selected().cloned() else {
                app.modal = None;
                return;
            };
            let now = app.h.now;
            let full = "%a %-d %B %Y, %H:%M:%S";
            let ended = match s.end {
                End::Open => "still logged in".to_owned(),
                End::Crash => "unknown: the machine went down".to_owned(),
                End::Shutdown(e) => {
                    format!("{}, when the machine shut down", when::strftime(full, e))
                }
                End::At(e) => when::strftime(full, e),
            };
            let host = if s.host.is_empty() {
                "this machine".to_owned()
            } else {
                s.host.clone()
            };
            let others = app
                .h
                .sessions
                .iter()
                .filter(|x| x.user == s.user && x.from() == s.from())
                .count();
            let rows = [
                ("User", s.user.clone(), view::user_color(&app.ctx(), &s)),
                ("From", host, t.fg),
                ("Via", s.via().to_owned(), t.service(s.via())),
                ("Terminal", s.tty.clone(), t.fg),
                ("Started", when::strftime(full, s.start), t.fg),
                ("Ended", ended, t.fg),
                ("Lasted", s.lasted(now), t.fg),
                (
                    "History",
                    format!("{} by {} from here", view::plural(others, "login"), s.user),
                    t.fg,
                ),
            ];
            let mut l: Lines = rows
                .into_iter()
                .map(|(k, v, c)| Line::from(vec![span(format!("{k:<11}"), t.dim()), span(v, c)]))
                .collect();
            l.push(Line::default());
            let mut keys = Line::default();
            for (k, what) in [
                ("u", "same user"),
                ("f", "same source"),
                ("v", "same method"),
                ("y", "copy"),
                ("esc", "close"),
            ] {
                keys.spans.extend([
                    span(format!("{k} "), t.title()),
                    span(format!("{what}   "), t.dim()),
                ]);
            }
            l.push(keys);
            let r = popup(t, f, area, "Session", 64, l.len() as u16);
            lines(f, r, &l);
        }
    }
}

fn help(t: &Theme) -> Lines {
    let keys: &[(&str, &[(&str, &str)])] = &[
        (
            "Everywhere",
            &[
                ("1 to 6", "switch view; also [ and ]"),
                ("↑ ↓ or j k", "move; page up, page down, g and G jump"),
                ("enter", "open what's selected"),
                ("t", "change the time range"),
                ("ctrl-p or :", "search every command"),
                ("T", "change the colour theme"),
                ("L", "pause or resume live updates"),
                ("e", "export to a file in this directory"),
                ("q", "quit"),
            ],
        ),
        (
            "Sessions",
            &[
                ("/", "filter; esc clears it"),
                ("s", "change the order"),
                ("c", "choose columns"),
                ("y", "copy the selected session"),
                ("b", "save the filter"),
            ],
        ),
        (
            "Timeline",
            &[
                ("+ and -", "zoom in and out"),
                ("← →", "move through time; 0 returns to now"),
                ("drag", "zoom to a stretch of time"),
                ("click", "a calendar day or month shows just that"),
            ],
        ),
    ];
    let mut out = Lines::new();
    let mut section = |name: &str, rows: &[(&str, &str)]| {
        if !out.is_empty() {
            out.push(Line::default());
        }
        out.push(Line::from(span(name, t.title())));
        for (k, v) in rows {
            out.push(Line::from(vec![
                span(format!("  {k:<14}"), t.hues[0]),
                span(*v, t.text()),
            ]));
        }
    };
    for (name, rows) in keys {
        section(name, rows);
    }
    section("Filters, for Sessions, Timeline and Stats", query::HELP);
    out.push(Line::default());
    out.push(Line::from(span(
        "A crashed session's end is unknown, so it isn't in any total.",
        t.dim(),
    )));
    out.push(Line::from(span(
        "Failed logins aren't recorded by wtmpdb, so they aren't shown.",
        t.dim(),
    )));
    out
}
