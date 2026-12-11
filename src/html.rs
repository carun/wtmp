//! A report as one self-contained web page: no scripts, nothing loaded from elsewhere.

use crate::model::End;
use crate::report::{Report, hostname};
use crate::stats::{self, By, Rank, Stats, WEEKDAYS};
use crate::text::html as esc;
use crate::theme::Theme;
use crate::view;
use crate::when;
use ratatui::style::Color;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const MAX_ROWS: usize = 1000;

pub fn write(r: &Report, t: &Theme, path: &Path) -> Result<(), String> {
    fs::write(path, page(r, t)).map_err(|e| format!("{}: {e}", path.display()))
}

fn css(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => "inherit".into(),
    }
}

pub fn page(r: &Report, t: &Theme) -> String {
    let (h, s) = (r.h, Stats::new(r.h, r.range));
    let mut o = String::new();
    let name = esc(&hostname());
    let _ = write!(
        o,
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
<title>Logins on {name}</title><style>\
body{{background:{bg};color:{fg};font:16px/1.5 system-ui,sans-serif;margin:0 auto;padding:2rem 1rem;max-width:64rem}}\
h1{{font-size:1.6rem;margin:0}}h2{{color:{accent};font-size:1.1rem;margin:2.5rem 0 .75rem}}.dim,th{{color:{dim}}}\
.kpi{{display:flex;flex-wrap:wrap;gap:1.5rem 3rem;margin-top:1.5rem}}.kpi b{{display:block;font-size:1.5rem}}\
.scroll{{overflow-x:auto}}table{{border-collapse:collapse;font-variant-numeric:tabular-nums}}th{{font-weight:500;text-align:left}}\
td,th{{padding:.25rem 1rem .25rem 0;white-space:nowrap}}.heat td{{width:1.6rem;height:1.6rem;padding:0;border:2px solid {bg};text-align:center;font-size:.7rem}}\
.heat th{{padding:0 .5rem 0 0;font-size:.8rem}}.two{{display:grid;grid-template-columns:repeat(auto-fit,minmax(18rem,1fr));gap:0 3rem}}\
.bar{{display:grid;grid-template-columns:9rem 1fr 3rem;gap:.75rem;align-items:center;margin:.3rem 0}}.bar span:first-child{{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}\
.bar i{{display:block;height:.8rem;border-radius:2px;min-width:2px}}.bar span:last-child{{text-align:right}}ul{{padding-left:1.2rem}}</style>",
        bg = css(t.bg),
        fg = css(t.fg),
        dim = css(t.dim),
        accent = css(t.accent),
    );
    let _ = write!(
        o,
        "<h1>Logins on {name}</h1><div class=dim>{}, written {}</div><div class=kpi>",
        esc(&r.range_name),
        when::strftime("%-d %B %Y %H:%M", h.now)
    );
    let mut kpi = |value: String, label: &str| {
        let _ = write!(o, "<div><b>{}</b>{label}</div>", esc(&value));
    };
    kpi(s.sessions.len().to_string(), "sessions");
    kpi(s.users.to_string(), "users");
    kpi(h.active().count().to_string(), "active then");
    if let Some(u) = view::uptime_text(&s) {
        kpi(u, "uptime");
    }
    kpi(s.boots.to_string(), "boots");
    kpi(s.crashes.to_string(), "crashes");
    o += "</div>";

    if !r.alerts.is_empty() {
        o += "<h2>Worth a look</h2><ul>";
        for a in r.alerts.iter().take(100) {
            let c = if a.kind.serious() { t.bad } else { t.warn };
            let _ = write!(o, "<li style=color:{}>{}", css(c), esc(&a.text));
        }
        o += "</ul>";
    }

    o += "<h2>Logins by day and hour</h2><div class=scroll><table class=heat><tr><th>";
    for hour in 0..24 {
        let _ = write!(o, "<th>{hour:02}");
    }
    let max = s.heat.iter().flatten().copied().max().unwrap_or(0);
    for (d, hours) in s.heat.iter().enumerate() {
        let _ = write!(o, "<tr><th>{}", WEEKDAYS[d]);
        for n in hours {
            if *n == 0 {
                o += "<td class=dim>·";
            } else {
                let (_, c) = t.heat(*n, max);
                let _ = write!(o, "<td style='background:{};color:{}'>{n}", css(c), ink(c));
            }
        }
    }
    o += "</table></div><div class=two>";
    let ctx = view::Ctx {
        h,
        range: r.range,
        theme: theme_static(t),
        users: &r.users,
    };
    for by in [By::User, By::Host, By::Service, By::Kernel] {
        let ranks = stats::rank(h, r.range, by, &|_| true);
        let what = if by == By::Kernel { "Boots" } else { "Logins" };
        let _ = write!(o, "<div><h2>{what} by {}</h2>", by.name());
        bars(&mut o, &ranks, &|k| {
            css(crate::report::rank_color(&ctx, by, k))
        });
        o += "</div>";
    }
    o +=
        "</div><h2>Boots</h2><div class=scroll><table><tr><th>Kernel<th>Started<th>Up for<th>Ended";
    for b in h
        .boots
        .iter()
        .filter(|b| r.range.has(b.start))
        .take(MAX_ROWS)
    {
        let up = match b.end {
            End::Crash => "unknown".into(),
            _ => when::human(b.until(h.now) - b.start),
        };
        let c = if b.end == End::Crash {
            css(t.bad)
        } else {
            "inherit".into()
        };
        let _ = write!(
            o,
            "<tr><td>{}<td>{}<td>{up}<td style=color:{c}>{}",
            esc(&b.kernel),
            when::short(b.start, h.now),
            b.ended()
        );
    }
    o += "</table></div><h2>Sessions</h2><div class=scroll><table><tr><th>User<th>From<th>Via<th>Terminal<th>Started<th>Lasted";
    for x in s.sessions.iter().take(MAX_ROWS) {
        let active = if x.end == End::Open { " (active)" } else { "" };
        let _ = write!(
            o,
            "<tr><td>{}<td>{}<td>{}<td>{}<td>{}<td>{}{active}",
            esc(&x.user),
            esc(x.from()),
            esc(x.via()),
            esc(&x.tty),
            when::short(x.start, h.now),
            x.lasted(h.now)
        );
    }
    o += "</table></div>";
    if s.sessions.len() > MAX_ROWS {
        let _ = write!(
            o,
            "<p class=dim>The newest {MAX_ROWS} of {}.",
            s.sessions.len()
        );
    }
    o.push('\n');
    o
}

fn theme_static(t: &Theme) -> &'static Theme {
    crate::theme::find(t.name).unwrap_or(&crate::theme::THEMES[0])
}

/// Black or white, whichever reads better on `c`.
fn ink(c: Color) -> &'static str {
    match c {
        Color::Rgb(r, g, b)
            if 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) < 128_000 =>
        {
            "#fff"
        }
        _ => "#000",
    }
}

fn bars(o: &mut String, ranks: &[Rank], color: &dyn Fn(&str) -> String) {
    let top = ranks.iter().map(|r| r.count).max().unwrap_or(0).max(1);
    for r in ranks.iter().filter(|r| r.count > 0).take(10) {
        let _ = write!(
            o,
            "<div class=bar><span>{}</span><i style='width:{:.1}%;background:{}'></i><span>{}</span></div>",
            esc(&r.key),
            r.count as f64 * 100.0 / top as f64,
            color(&r.key),
            r.count
        );
    }
}
