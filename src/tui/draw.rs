//! Drawing the dashboard.

use super::state::{App, Ask, Chart, Col, Hit, Item, Modal, Mode, Panel, Sort, View};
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
            View::Activity => activity(app, f, body),
            View::Sessions => sessions(app, f, body),
            View::Timeline => timeline(app, f, body),
            View::Boots => boots(app, f, body),
            View::Users => users(app, f, body),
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
    // The way back, as long as there's room for it.
    let mut path: Vec<String> = app.back.iter().map(|b| b.period.name(app.h.now)).collect();
    path.push(app.period.name(app.h.now));
    path.dedup();
    let room = a.right().saturating_sub(x) as usize;
    // Leave room for at least the symbol of the status.
    while path.len() > 1 && path.iter().map(|p| p.chars().count() + 3).sum::<usize>() + 2 > room {
        path.remove(0);
        path[0] = format!("… {}", path[0]);
    }
    let period = path.join(" › ");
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
        View::Activity => &[("tab", "next part"), ("enter", "open"), ("w", "week")],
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
    let back: &[(&str, &str)] = if app.back.is_empty() || app.editing.is_some() {
        &[]
    } else {
        &[("esc", "back")]
    };
    for (k, what) in back.iter().chain(own).chain(rest) {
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

// ---- activity ---------------------------------------------------------------

/// The chart of Activity, before it's placed.
struct Plot {
    title: String,
    /// Shown at the right of the title line.
    scale: Option<Line<'static>>,
    lines: Lines,
    /// Clickable places: x and y from the first line, width, height.
    hits: Vec<(u16, u16, u16, u16, Hit)>,
    /// Columns that can be dragged over: their area, each column's width, and
    /// the time at each column's start and after the last.
    drag: Option<(Rect, u16, Vec<i64>)>,
}

fn count_text(n: u32) -> String {
    view::plural(n as usize, "login")
}

/// Chooses the chart for the period and builds it, `width` wide.
fn plot(app: &mut App, found: &[&Session], width: usize) -> Plot {
    let t = app.theme;
    let range = app.range();
    let days = stats::per_day(&app.h, range, found);
    let n = days.len();
    // "The last 7 days" touches 8 dates.
    let mut mode = match n {
        _ if app.week && n > 1 => Mode::Week,
        0 | 1 => Mode::Hours,
        2..=8 => Mode::Days,
        _ => Mode::Calendar,
    };
    let focus = app.panel == Panel::Chart;
    let first = days.first().map(|d| d.0);
    let today = when::date(app.h.now);

    // The shape, a place to start the cursor, and the chart itself.
    let cal = if mode == Mode::Calendar {
        let c = view::calendar(t, &days, width, None);
        if c.is_none() {
            mode = Mode::Months;
        }
        c
    } else {
        None
    };
    let months = match (days.first(), days.last()) {
        (Some(a), Some(z)) => view::month_index(a.0, z.0) + 1,
        _ => 1,
    };
    let (shape, start) = match mode {
        Mode::Hours => {
            let h = if first == Some(today) {
                when::zoned(app.h.now).map_or(12, |z| z.hour() as usize)
            } else {
                12
            };
            ((1, 24), (0, h))
        }
        Mode::Days => ((n, 24), (n - 1, 12)),
        Mode::Week => ((7, 24), (0, 9)),
        Mode::Calendar => ((1, n), (0, n - 1)),
        Mode::Months => ((1, months), (0, months - 1)),
    };
    if app.mode != mode || app.shape != shape {
        app.pick = None;
    }
    (app.mode, app.shape) = (mode, shape);
    let pick = *app.pick.get_or_insert(start);
    let pick = (pick.0.min(shape.0 - 1), pick.1.min(shape.1 - 1));
    app.pick = Some(pick);
    let cursor = focus.then_some(pick);

    match mode {
        Mode::Hours => {
            let d = first.unwrap_or(today);
            let hours = stats::day_hours(&app.h, range, found)
                .first()
                .map_or([0; 24], |x| x.1);
            let cw = (width.saturating_sub(9) / 24).clamp(1, 6);
            let height = 5;
            let area = Rect::new(7, 0, (24 * cw) as u16, height as u16);
            let mark = app.drag.map(|(x, y)| {
                let i = |x: u16| (x.saturating_sub(app.chart_x) / cw as u16) as usize;
                (i(x.min(y)), i(x.max(y)))
            });
            let lines = view::columns(
                t,
                &hours,
                cw,
                height,
                mark,
                cursor.map(|c| c.1),
                ("00:00", "23:00"),
            );
            let hits = (0..24)
                .map(|i| {
                    (
                        7 + (i * cw) as u16,
                        0,
                        cw as u16,
                        height as u16,
                        Hit::Cell(0, i),
                    )
                })
                .collect();
            let edges = (0..=24)
                .map(|h| when::at_hour(d, h).clamp(range.from, range.to))
                .collect();
            let mut title = format!("Logins each hour, {}", d.strftime("%a %-d %b"));
            if focus {
                title += &format!(": {:02}:00, {}", pick.1, count_text(hours[pick.1]));
            }
            Plot {
                title,
                scale: None,
                lines,
                hits,
                drag: Some((area, cw as u16, edges)),
            }
        }
        Mode::Days | Mode::Week => {
            let rows: Vec<(String, [u32; 24])> = if mode == Mode::Days {
                stats::day_hours(&app.h, range, found)
                    .into_iter()
                    .map(|(d, h)| (d.strftime("%a %-d %b").to_string(), h))
                    .collect()
            } else {
                stats::week_hours(found)
                    .iter()
                    .enumerate()
                    .map(|(i, h)| (stats::WEEKDAYS[i].to_owned(), *h))
                    .collect()
            };
            let lw = view::heat_label(&rows);
            let cw = (width.saturating_sub(lw + 2) / 24).clamp(1, 3);
            let lines = view::heatgrid(t, &rows, cw, cursor);
            let mut hits = Vec::new();
            for r in 0..rows.len() {
                for h in 0..24 {
                    let x = (lw + h * cw) as u16;
                    hits.push((x, 1 + r as u16, cw as u16, 1, Hit::Cell(r, h)));
                }
                // The date opens that day.
                if mode == Mode::Days
                    && let Some(d) = days.get(r).map(|d| d.0)
                {
                    let from = when::midnight(d).max(range.from);
                    let to = when::at_hour(d, 24).min(range.to);
                    hits.push((2, 1 + r as u16, (lw - 4) as u16, 1, Hit::Time(from, to)));
                }
            }
            let n = rows.get(pick.0).map_or(0, |r| r.1[pick.1]);
            let mut title = if mode == Mode::Days {
                "Logins by day and hour".to_owned()
            } else {
                "A typical week".to_owned()
            };
            if focus {
                let when = if mode == Mode::Days {
                    rows.get(pick.0).map_or("", |r| r.0.as_str())
                } else {
                    stats::WEEKDAYS_LONG[pick.0]
                };
                title += &format!(": {when} {:02}:00, {}", pick.1, count_text(n));
            }
            Plot {
                title,
                scale: Some(view::scale(t)),
                lines,
                hits,
                drag: None,
            }
        }
        Mode::Calendar | Mode::Months => {
            let cal = if mode == Mode::Calendar {
                view::calendar(t, &days, width, cursor.map(|c| c.1)).or(cal)
            } else {
                Some(view::year_calendar(t, &days, 6, cursor.map(|c| c.1)))
            };
            let Some(cal) = cal else {
                return Plot {
                    title: String::new(),
                    scale: None,
                    lines: Vec::new(),
                    hits: Vec::new(),
                    drag: None,
                };
            };
            let hits = cal
                .spots
                .iter()
                .map(|s| (s.x as u16, s.y as u16, s.w as u16, 1, Hit::Cell(0, s.index)))
                .collect();
            let name = if mode == Mode::Calendar {
                "Logins each day"
            } else {
                "Logins each month"
            };
            let title = if !focus {
                name.to_owned()
            } else if mode == Mode::Calendar {
                let (d, n) = days[pick.1];
                format!("{name}: {}, {}", d.strftime("%a %-d %b %Y"), count_text(n))
            } else {
                let start = first.unwrap_or(today).first_of_month();
                let m = start
                    .checked_add(jiff::Span::new().months(pick.1 as i64))
                    .unwrap_or(start);
                let n = days
                    .iter()
                    .filter(|(d, _)| d.year() == m.year() && d.month() == m.month())
                    .map(|d| d.1)
                    .sum();
                format!("{name}: {}, {}", m.strftime("%B %Y"), count_text(n))
            };
            // Dragging over a calendar selects whole weeks.
            let drag = (!cal.columns.is_empty()).then(|| {
                // Within the period, and not before the first record.
                let lo = first.map_or(range.from, |d| range.from.max(when::midnight(d)));
                let clip = |d: jiff::civil::Date| when::midnight(d).clamp(lo, range.to.max(lo));
                let mut edges: Vec<i64> = cal.columns.iter().map(|d| clip(*d)).collect();
                if let Some(d) = cal.columns.last() {
                    edges.push(clip(d.checked_add(jiff::Span::new().days(7)).unwrap_or(*d)));
                }
                let area = Rect::new(
                    view::CAL_LABEL as u16,
                    1,
                    (cal.columns.len() * cal.cw) as u16,
                    7,
                );
                (area, cal.cw as u16, edges)
            });
            Plot {
                title,
                scale: Some(cal.scale),
                lines: cal.lines,
                hits,
                drag,
            }
        }
    }
}

/// A panel squeezed into one line: its name, then its selected row.
fn one_line(
    app: &mut App,
    f: &mut Frame,
    a: Rect,
    p: Panel,
    name: &str,
    body: Option<Line<'static>>,
) {
    let t = app.theme;
    let on = app.panel == p;
    let n = app.panel_len(p);
    let label = if n > 1 {
        format!("{name} {}/{n}", app.rows[p as usize].min(n - 1) + 1)
    } else {
        name.to_owned()
    };
    f.render_widget(heading(t, &label, on), a);
    app.hits.push((a, Hit::Panel(p)));
    let x = 14.min(a.width);
    let rest = Rect {
        x: a.x + x,
        width: a.width - x,
        ..a
    };
    if let Some(mut l) = body {
        if on && n > 0 {
            l = view::pad(l, rest.width as usize).style(Style::new().bg(t.select));
        }
        f.render_widget(l, rest);
        if n > 0 {
            app.hits
                .push((rest, Hit::Row(p, app.rows[p as usize].min(n - 1))));
        }
    }
}

fn activity(app: &mut App, f: &mut Frame, a: Rect) {
    let t = app.theme;
    let width = a.width as usize;
    filter_bar(app, f, row(a, 0));
    // Copied, because building the chart also updates its cursor.
    let owned: Vec<Session> = app
        .found
        .iter()
        .map(|i| app.h.sessions[*i].clone())
        .collect();
    let found: Vec<&Session> = owned.iter().collect();
    let lengths: Vec<_> = stats::lengths(&found)
        .into_iter()
        .map(|(k, n)| stats::Rank {
            key: k.into(),
            count: n,
            time: 0,
            before: None,
        })
        .collect();
    let s = Stats::new(&app.h, app.range());
    let kpis = view::kpis(&app.ctx(), &s, width);
    let plot = plot(app, &found, width - 2);
    drop(found);

    // Share out the height: everything gets a line first, then the rest goes
    // to gaps, the lists at the bottom, who's on and the alerts.
    let active = app.h.active().count();
    let alerts = app.alerts.len();
    let chart_h = 1 + plot.lines.len() as u16;
    let base = 1 + kpis.len() as u16 + 2 + chart_h + 1 + 5;
    let mut spare = a.height.saturating_sub(base);
    let mut take = |n: u16| {
        let ok = spare >= n;
        if ok {
            spare -= n;
        }
        ok
    };
    let gap_top = u16::from(take(1));
    let gap_kpi = u16::from(take(1));
    let bottom_more = (0..3).take_while(|_| take(1)).count() as u16;
    let now_rows = if active > 0 && take(active.min(4) as u16) {
        active.min(4)
    } else {
        0
    };
    let alert_rows = if alerts > 0 && take(alerts.min(4) as u16) {
        alerts.min(4)
    } else {
        0
    };
    let gap_chart = u16::from(take(1));

    let mut y = below(a, 1 + gap_top);
    y = below(y, lines(f, y, &kpis));
    y = below(y, gap_kpi);

    // Who's on.
    if now_rows > 0 {
        let body = view::now(&app.ctx(), now_rows);
        panel(app, f, &mut y, Panel::Now, "Now".into(), body, a.width);
    } else {
        let i = app.rows[Panel::Now as usize];
        let body = match app.h.active().nth(i).or(app.h.active().next()) {
            Some(s) => view::now_line(&app.ctx(), s),
            None => Line::from(span("  Nobody is logged in", t.dim())),
        };
        one_line(app, f, row(y, 0), Panel::Now, "Now", Some(body));
        y = below(y, 1);
    }

    // What's worth a look.
    if alert_rows > 0 {
        let body = app
            .alerts
            .iter()
            .map(|x| view::alert_line(t, x, width - 2))
            .collect();
        let title = format!("Worth a look ({alerts})");
        let mut here = Rect {
            height: 1 + alert_rows as u16,
            ..y
        };
        panel(app, f, &mut here, Panel::Alerts, title, body, a.width);
        y = below(y, 1 + alert_rows as u16);
    } else {
        let i = app.rows[Panel::Alerts as usize];
        let body = match app.alerts.get(i).or(app.alerts.first()) {
            Some(x) => view::alert_line(t, x, width - 16),
            None => Line::from(span("  Nothing unusual", t.good)),
        };
        one_line(app, f, row(y, 0), Panel::Alerts, "Worth a look", Some(body));
        y = below(y, 1);
    }
    y = below(y, gap_chart);

    // The chart.
    let on = app.panel == Panel::Chart;
    f.render_widget(heading(t, &plot.title, on), row(y, 0));
    app.hits.push((row(y, 0), Hit::Panel(Panel::Chart)));
    if let Some(s) = plot.scale {
        f.render_widget(s.right_aligned(), row(y, 0));
    }
    let top = below(y, 1);
    lines(f, top, &plot.lines);
    for (x, dy, w, h, hit) in plot.hits {
        let r = Rect::new(top.x + x, top.y + dy, w, h).intersection(top);
        if !r.is_empty() {
            app.hits.push((r, hit));
        }
    }
    if let Some((area, cw, edges)) = plot.drag {
        let area = Rect {
            x: top.x + area.x,
            y: top.y + area.y,
            ..area
        }
        .intersection(top);
        app.chart_x = area.x;
        if let Some((x, x2)) = app.drag
            && plot.title.starts_with("Logins each day")
        {
            let col = |x: u16| (x.saturating_sub(area.x)) / cw;
            let r = Rect {
                x: area.x + col(x.min(x2)) * cw,
                width: (col(x.max(x2)) - col(x.min(x2)) + 1) * cw,
                ..area
            };
            f.buffer_mut()
                .set_style(r.intersection(area), Style::new().bg(t.select));
        }
        app.chart = Some(Chart { area, edges, cw });
    }
    y = below(y, chart_h + 1);

    // Session lengths on the left, rankings on the right.
    let rest = Rect {
        height: (5 + bottom_more + spare).min(y.height),
        ..y
    };
    bottom(app, f, rest, &lengths);
}

fn bottom(app: &mut App, f: &mut Frame, rest: Rect, lengths: &[stats::Rank]) {
    let t = app.theme;
    let half = (rest.width / 2).saturating_sub(3).min(46);
    let left = Rect {
        width: half.saturating_sub(3),
        ..rest
    };
    f.render_widget(view::title(t, "How long sessions last"), row(left, 0));
    let inner = Rect {
        x: left.x + 2,
        width: left.width.saturating_sub(2),
        ..below(left, 1)
    };
    let top = lengths.iter().map(|r| r.count).max().unwrap_or(0);
    if top == 0 {
        f.render_widget(span("Nothing in this period", t.dim()), row(inner, 0));
    } else if inner.height > 0 {
        // In as many columns as it takes to fit.
        let per = inner.height as usize;
        let cols = lengths.len().div_ceil(per);
        let cw = inner.width / cols as u16;
        for (i, r) in lengths.iter().enumerate() {
            let cell_area = Rect {
                x: inner.x + (i / per) as u16 * cw,
                width: cw.saturating_sub(1),
                ..row(inner, (i % per) as u16)
            };
            let label = 9;
            if cols > 1 || r.count == 0 {
                // Too narrow for bars: a block whose height shows the share.
                let e = (r.count * 7).div_ceil(top.max(1)).min(7);
                let block = if r.count == 0 {
                    " "
                } else {
                    ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][e]
                };
                let style = if r.count == 0 { t.dim() } else { t.text() };
                let w = (cell_area.width as usize).saturating_sub(label + 2);
                let l = Line::from(vec![
                    cell(&r.key, label, style),
                    span(block, Style::new().fg(t.hues[3])),
                    cell_right(&r.count.to_string(), w, style),
                ]);
                f.render_widget(l, cell_area);
                continue;
            }
            let o = Bars {
                width: cell_area.width as usize,
                max: 1,
                label,
                delta: false,
                cursor: None,
            };
            // Scale every bar against the longest one.
            let one = vec![
                r.clone(),
                stats::Rank {
                    count: top,
                    ..r.clone()
                },
            ];
            let l = view::bars(t, &one, &o, &|_| t.hues[3]);
            lines(f, cell_area, &l);
        }
    }

    let rest = Rect {
        x: rest.x + half,
        width: rest.width.saturating_sub(half + 1),
        ..rest
    };
    let on = app.panel == Panel::Ranks;
    let mut l = Line::from(vec![
        span(if on { "▸ " } else { "  " }, t.accent),
        span("By ", t.title()),
    ]);
    let mut x = rest.x + 5;
    for by in By::ALL {
        let style = if by == app.by {
            t.title().add_modifier(Modifier::UNDERLINED)
        } else {
            t.dim()
        };
        l.spans.extend([span(by.name(), style), span(" ", t.dim())]);
        let w = by.name().len() as u16;
        app.hits
            .push((Rect::new(x, rest.y, w, 1).intersection(rest), Hit::By(by)));
        x += w + 1;
    }
    f.render_widget(
        l,
        Rect {
            x: rest.x - 2,
            width: rest.width + 2,
            ..row(rest, 0)
        },
    );
    let ranks = app.ranks(app.by);
    let body = below(rest, 1);
    let at = app.rows[Panel::Ranks as usize].min(ranks.len().saturating_sub(1));
    let o = Bars {
        width: rest.width as usize,
        max: body.height as usize,
        label: (rest.width as usize / 4).clamp(9, 24),
        delta: rest.width >= 36 && app.range().previous(&app.h).is_some(),
        cursor: on.then_some(at),
    };
    let bars = view::bars(t, &ranks, &o, &|k| {
        report::rank_color(&app.ctx(), app.by, k)
    });
    lines(f, body, &bars);
    let skip = if on {
        (at + 1).saturating_sub(o.max)
    } else {
        0
    };
    for i in 0..bars.len().min(ranks.len()).min(body.height as usize) {
        app.hits
            .push((row(body, i as u16), Hit::Row(Panel::Ranks, skip + i)));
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
                ("1 to 5", "switch view; also [ and ]"),
                ("↑ ↓ or j k", "move; page up, page down, g and G jump"),
                ("enter", "open what's selected"),
                ("esc", "go back to where you were before"),
                ("t", "change the time range"),
                ("ctrl-p or :", "search every command"),
                ("T", "change the colour theme"),
                ("L", "pause or resume live updates"),
                ("e", "export to a file in this directory"),
                ("q", "quit"),
            ],
        ),
        (
            "Activity",
            &[
                ("tab", "move between who's on, alerts, chart and rankings"),
                ("enter", "open a day or month; an hour lists its sessions"),
                ("click", "the same, with the mouse"),
                ("drag", "over weeks or hours, to zoom to them"),
                ("w", "show a typical week instead of the days"),
                ("← →", "in rankings, group by something else; also s"),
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
    section("Filters, for Activity, Sessions and Timeline", query::HELP);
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
