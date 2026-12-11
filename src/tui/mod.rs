//! The dashboard.

mod draw;
mod input;
mod state;
#[cfg(test)]
mod tests;

use crate::config::Config;
use crate::db::Source;
use crate::model::{History, Range};
use crate::theme::{Level, Theme};
use crate::when;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use ratatui::crossterm::execute;
use state::App;
use std::io::{self, stdout};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub struct Options {
    pub source: Source,
    pub period: Period,
    pub filter: String,
    pub theme: &'static Theme,
    pub level: Level,
    pub config: Config,
}

/// The stretch of time on show. `Last` moves along with the clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Period {
    Last(i64),
    Only(Range),
}

pub const PERIODS: [(&str, Period); 6] = [
    ("Last 24 hours", Period::Last(when::DAY)),
    ("Last 7 days", Period::Last(7 * when::DAY)),
    ("Last 30 days", Period::Last(30 * when::DAY)),
    ("Last 90 days", Period::Last(90 * when::DAY)),
    ("Last year", Period::Last(365 * when::DAY)),
    ("All time", Period::Only(Range::ALL)),
];

impl Period {
    pub fn range(self, now: i64) -> Range {
        match self {
            Period::Last(span) => Range::last(span, now),
            Period::Only(r) => r,
        }
    }

    /// As short as possible: "30d", "all", "1 Dec - 5 Dec".
    pub fn name(self, now: i64) -> String {
        match self {
            Period::Last(s) if s == when::DAY => "24h".into(),
            Period::Last(s) if s % (365 * when::DAY) == 0 => format!("{}y", s / 365 / when::DAY),
            Period::Last(s) if s % when::DAY == 0 => format!("{}d", s / when::DAY),
            Period::Last(s) if s % when::HOUR == 0 => format!("{}h", s / when::HOUR),
            Period::Last(s) => format!("{}m", s / when::MIN),
            Period::Only(r) if r == Range::ALL => "all".into(),
            Period::Only(r) => {
                let end = (r.to - 1).min(now);
                // Years only when it isn't this one.
                let old = when::date(r.from).year() != when::date(now).year();
                let day = |t| when::strftime(if old { "%-d %b %Y" } else { "%-d %b" }, t);
                let whole = |t: i64| when::midnight(when::date(t)) == t;
                if !whole(r.from) || !(r.to > now || whole(r.to)) {
                    // Part of a day: give the times.
                    let to = when::strftime("%H:%M", r.to.min(now));
                    format!("{} {}-{to}", day(r.from), when::strftime("%H:%M", r.from))
                } else if when::date(r.from) == when::date(end) {
                    day(r.from)
                } else {
                    format!("{} - {}", day(r.from), day(end))
                }
            }
        }
    }
}

const RELOAD_EVERY: Duration = Duration::from_secs(3);

/// Reads the database on another thread, so a slow disk or daemon can't freeze the screen.
fn loader(source: Source) -> (Sender<()>, Receiver<Result<History, String>>) {
    let (ask, asked) = mpsc::channel();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        while asked.recv().is_ok() {
            if tell.send(History::load(&source)).is_err() {
                break;
            }
        }
    });
    (ask, told)
}

pub fn run(o: Options) -> Result<(), String> {
    // Load first, so that an error is printed plainly rather than flashed past.
    let history = History::load(&o.source)?;
    let (ask, told) = loader(o.source.clone());
    let mut app = App::new(o, history)?;

    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableMouseCapture, EnableBracketedPaste);
    let restore = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
        restore(info);
    }));

    let result = (|| -> io::Result<()> {
        let mut waiting = false;
        let mut loaded = Instant::now();
        while !app.quit {
            terminal.draw(|f| draw::draw(&mut app, f))?;
            if event::poll(Duration::from_millis(200))? {
                app.event(event::read()?);
                // Catch up on a burst, such as scrolling, before drawing again.
                while !app.quit && event::poll(Duration::ZERO)? {
                    app.event(event::read()?);
                }
            }
            if !waiting && (app.reload || app.live && loaded.elapsed() >= RELOAD_EVERY) {
                waiting = ask.send(()).is_ok();
            }
            if let Ok(result) = told.try_recv() {
                (waiting, loaded, app.reload) = (false, Instant::now(), false);
                match result {
                    Ok(h) => app.update(h),
                    Err(e) => app.load_error = Some(e),
                }
            }
        }
        Ok(())
    })();

    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result.map_err(|e| e.to_string())
}
