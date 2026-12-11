use super::draw::draw;
use super::state::{App, Modal, Mode, View};
use super::{Options, Period};
use crate::config::Config;
use crate::db::Source;
use crate::model::History;
use crate::model::Range;
use crate::sqlite_ro::Row;
use crate::theme::{Level, THEMES};
use crate::when::{self, DAY, HOUR, MIN};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::style::Color;

/// Friday 11 December 2026, 14:00 local time, so that results don't depend on the time zone.
fn at(day: i8, hour: i8, min: i8) -> i64 {
    when::from_civil(jiff::civil::date(2026, 12, day).at(hour, min, 0, 0)).unwrap()
}

fn history() -> History {
    let mut rows = Vec::new();
    let mut add = |kind, user: &str, login, logout, tty: &str, host: &str, service: &str| {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        rows.push(Row {
            id: rows.len() as i64,
            kind,
            user: user.into(),
            login,
            logout,
            tty: some(tty),
            host: some(host),
            service: some(service),
        });
    };
    add(
        1,
        "reboot",
        at(1, 8, 0),
        Some(at(4, 20, 0)),
        "~",
        "7.0.0-47-generic",
        "",
    );
    add(1, "reboot", at(5, 9, 0), None, "~", "7.0.0-47-generic", "");
    add(1, "reboot", at(7, 7, 0), None, "~", "7.0.0-48-generic", "");
    for day in 1..=11 {
        for (h, len) in [(9, 2), (10, 1), (13, 3)] {
            let end = at(day, h, 0) + len * HOUR - 10 * MIN;
            let open = day == 11 && h == 13 || day == 6 && h == 13;
            add(
                3,
                "arun",
                at(day, h, 0),
                (!open).then_some(end),
                "pts/0",
                "192.168.1.20",
                "sshd",
            );
        }
        if day % 3 == 0 {
            add(
                3,
                "deploy",
                at(day, 11, 30),
                Some(at(day, 11, 45)),
                "pts/1",
                "10.0.4.17",
                "sshd",
            );
        }
    }
    add(
        3,
        "kavya",
        at(8, 9, 30),
        Some(at(8, 17, 0)),
        ":0",
        ":0",
        "gdm-password",
    );
    add(
        3,
        "root",
        at(10, 3, 41),
        Some(at(10, 3, 45)),
        "pts/2",
        "203.0.113.9",
        "sshd",
    );
    rows.sort_by_key(|r| std::cmp::Reverse(r.login));
    History::new(&rows, at(11, 14, 0))
}

fn app() -> App {
    let o = Options {
        source: Source::default(),
        period: Period::Last(30 * DAY),
        filter: String::new(),
        theme: &THEMES[0],
        level: Level::True,
        config: Config::default(),
    };
    App::new(o, history()).unwrap()
}

fn render(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw(app, f)).unwrap();
    t.backend().buffer().clone()
}

fn text(b: &Buffer) -> String {
    let w = b.area.width as usize;
    let rows = b
        .content
        .chunks(w)
        .map(|r| r.iter().map(|c| c.symbol()).collect::<String>());
    rows.map(|r| r.trim_end().to_owned() + "\n").collect()
}

fn screen(app: &mut App) -> String {
    text(&render(app, 80, 24))
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            '\t' => KeyCode::Tab,
            '↓' => KeyCode::Down,
            '→' => KeyCode::Right,
            c => KeyCode::Char(c),
        };
        app.event(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }
}

fn ctrl(app: &mut App, c: char) {
    app.event(Event::Key(KeyEvent::new(
        KeyCode::Char(c),
        KeyModifiers::CONTROL,
    )));
}

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    app.event(Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }));
}

const LEFT: MouseButton = MouseButton::Left;

/// Compares with tests/screens/NAME.txt. Run with UPDATE_SCREENS=1 to accept changes.
fn check(name: &str, got: &str) {
    let path = format!("{}/tests/screens/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_SCREENS").is_some() {
        std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(want == got, "{name} has changed:\n{got}");
}

#[test]
fn every_view() {
    for (size, w, h) in [("80x24", 80, 24), ("140x40", 140, 40)] {
        for (i, v) in View::ALL.into_iter().enumerate() {
            let mut a = app();
            press(&mut a, &(i + 1).to_string());
            let name = format!("{}-{size}", v.name().to_lowercase());
            check(&name, &text(&render(&mut a, w, h)));
        }
    }
}

#[test]
fn popups() {
    let mut a = app();
    press(&mut a, "2↓\n");
    check("details", &screen(&mut a));
    press(&mut a, "\x1b?");
    check("help", &text(&render(&mut a, 80, 50)));
    press(&mut a, "\x1b");
    ctrl(&mut a, 'p');
    press(&mut a, "crash");
    check("palette", &screen(&mut a));
}

/// Nothing panics, at any size, theme or colour depth, with and without data.
#[test]
fn any_size_and_theme() {
    let empty = || History::new(&[], at(11, 14, 0));
    for (i, theme) in THEMES.iter().enumerate() {
        for level in [Level::None, Level::Ansi16, Level::Ansi256, Level::True] {
            let (w, h) = [(80, 24), (60, 16), (200, 60), (61, 17), (100, 16), (59, 15)][i];
            for data in [history(), empty()] {
                let mut a = app();
                (a.theme, a.level) = (level.theme(theme), level);
                a.update(data);
                for key in [
                    "1",
                    "2",
                    "3",
                    "4",
                    "5",
                    "6",
                    "\n",
                    "?",
                    "\x1b",
                    "t",
                    "\x1b",
                    "↓↓\n",
                    "\x1b",
                    "/zz",
                    "\n",
                    "3+++++++--------",
                ] {
                    press(&mut a, key);
                    let b = render(&mut a, w, h);
                    let rgb = b.content.iter().any(|c| matches!(c.fg, Color::Rgb(..)));
                    assert!(level == Level::True || !rgb, "true colour at {level:?}");
                }
            }
        }
    }
    let mut a = app();
    for (w, h) in [(1, 1), (10, 3), (300, 100)] {
        render(&mut a, w, h);
    }
}

#[test]
fn the_background_is_painted_everywhere() {
    let b = render(&mut app(), 80, 24);
    assert!(b.content.iter().all(|c| c.bg != Color::Reset));
}

#[test]
fn the_selection_shows_without_colour() {
    let mut a = app();
    (a.theme, a.level) = (Level::None.theme(&THEMES[0]), Level::None);
    press(&mut a, "2");
    let b = render(&mut a, 80, 24);
    let reversed =
        |c: &ratatui::buffer::Cell| c.modifier.contains(ratatui::style::Modifier::REVERSED);
    assert!(b.content.iter().any(reversed));
}

#[test]
fn filtering() {
    let mut a = app();
    press(&mut a, "/user:deploy\n");
    assert_eq!(
        (a.view, a.found.len()),
        (View::Activity, 3),
        "Activity follows filters"
    );
    press(&mut a, "/ is:bad");
    assert!(screen(&mut a).contains("isn't known"));
    assert_eq!(a.found.len(), 3, "the rest of the filter still applies");
    press(&mut a, "\x1b");
    assert_eq!(a.filter, "user:deploy", "escape undoes the edit");
    press(&mut a, "\x1b");
    assert_eq!(a.found.len(), a.in_period);
}

#[test]
fn the_selected_session_survives_new_logins() {
    let mut a = app();
    press(&mut a, "2↓↓");
    let before = a.selected().unwrap().start;
    let mut h = history();
    let mut new = h.sessions[0].clone();
    (new.id, new.start) = (999, at(11, 13, 59));
    h.sessions.insert(0, new);
    a.update(h);
    assert_eq!(a.selected().unwrap().start, before);
}

#[test]
fn activity_opens_things_and_esc_goes_back() {
    let mut a = app();
    screen(&mut a);
    assert_eq!(a.mode, Mode::Calendar, "eleven days of history");
    assert_eq!(a.pick, Some((0, 10)), "starts on the latest day");

    // A day shows its hours; an hour lists its sessions.
    press(&mut a, "\n");
    assert_eq!(a.period.name(a.h.now), "11 Dec");
    let s = screen(&mut a);
    assert_eq!(a.mode, Mode::Hours);
    assert!(s.contains("30d › 11 Dec"), "{s}");
    a.pick = Some((0, 9));
    press(&mut a, "\n");
    assert_eq!(a.view, View::Sessions);
    assert_eq!(a.period.name(a.h.now), "11 Dec 09:00-10:00");
    assert!(!a.found.is_empty());

    press(&mut a, "\x1b");
    assert_eq!(
        (a.view, a.period.name(a.h.now)),
        (View::Activity, "11 Dec".into())
    );
    assert_eq!(a.pick, Some((0, 9)), "the cursor is where it was");
    press(&mut a, "\x1b");
    assert_eq!(a.period, Period::Last(30 * DAY));
    assert!(a.back.is_empty());

    // Rankings lead to a filter, which esc takes away again.
    press(&mut a, "\t\n");
    assert_eq!((a.view, a.filter.as_str()), (View::Sessions, "user:arun"));
    press(&mut a, "\x1b");
    assert_eq!((a.view, a.filter.as_str()), (View::Activity, ""));

    // A typical week leads to that weekday and hour.
    press(&mut a, "w");
    screen(&mut a);
    assert_eq!(a.mode, Mode::Week);
    press(&mut a, "\n");
    assert!(a.filter.starts_with("on:"), "{}", a.filter);
}

#[test]
fn a_few_days_are_shown_by_hour() {
    let mut a = app();
    a.set_period(Period::Last(3 * DAY));
    let s = screen(&mut a);
    assert_eq!((a.mode, a.shape), (Mode::Days, (4, 24)));
    assert!(s.contains("Fri 11 Dec") && s.contains("Tue 8 Dec"), "{s}");
}

#[test]
fn cancelling_the_theme_picker_restores_the_theme() {
    let mut a = app();
    press(&mut a, "T↓↓");
    assert_eq!(a.theme.name, "catppuccin-latte", "previews at once");
    press(&mut a, "\x1b");
    assert_eq!(a.theme.name, "tokyo-night");
    press(&mut a, "T↓\n");
    assert_eq!(a.theme.name, "catppuccin-mocha");
}

#[test]
fn typing_a_period() {
    let mut a = app();
    press(&mut a, "t↓↓↓↓\n");
    assert!(matches!(a.modal, Some(Modal::Input { .. })));
    press(&mut a, "14d\n");
    assert_eq!(a.period, Period::Last(14 * DAY));
}

#[test]
fn clicking() {
    let mut a = app();
    render(&mut a, 80, 24);
    mouse(&mut a, MouseEventKind::Down(LEFT), 20, 0);
    assert_eq!(a.view, View::Sessions);
    render(&mut a, 80, 24);
    mouse(&mut a, MouseEventKind::Down(LEFT), 10, 8);
    assert_eq!(a.at[View::Sessions as usize], 2);
    mouse(&mut a, MouseEventKind::Down(LEFT), 10, 8);
    assert!(
        matches!(a.modal, Some(Modal::Details)),
        "a second click opens it"
    );
    mouse(&mut a, MouseEventKind::Down(LEFT), 0, 23);
    assert!(a.modal.is_none(), "a click outside closes it");
}

#[test]
fn dragging_selects_time() {
    let mut a = app();
    let day = Range {
        from: at(10, 0, 0),
        to: at(11, 0, 0),
    };
    a.set_period(Period::Only(day));
    render(&mut a, 80, 24);
    assert_eq!(a.mode, Mode::Hours);
    let c = a.chart.as_ref().unwrap();
    let (x, y) = (c.area.x, c.area.y);
    assert_eq!(c.edges.len(), 25, "an edge each hour, and the end");
    let cw = c.cw;
    mouse(&mut a, MouseEventKind::Down(LEFT), x + 9 * cw, y);
    mouse(&mut a, MouseEventKind::Drag(LEFT), x + 10 * cw, y);
    mouse(&mut a, MouseEventKind::Up(LEFT), x + 10 * cw, y);
    assert_eq!(a.period.name(a.h.now), "10 Dec 09:00-11:00");
}

#[test]
fn the_calendar_selects_days_and_weeks() {
    let mut a = app();
    let s = screen(&mut a);
    assert!(s.contains("Logins each day"), "{s}");
    let c = a.chart.as_ref().unwrap();
    assert_eq!(c.edges.len() - 1, 2, "two weeks, the first one partly");
    let (x, y, cw) = (c.area.x, c.area.y, c.cw);

    // Dragging inside one column selects its week, cut to the history.
    mouse(&mut a, MouseEventKind::Down(LEFT), x, y);
    mouse(&mut a, MouseEventKind::Drag(LEFT), x + 1, y);
    mouse(&mut a, MouseEventKind::Up(LEFT), x + 1, y);
    assert_eq!(a.period.name(a.h.now), "1 Dec - 6 Dec");

    // Clicking a day shows just that day: Thursday 3 Dec is in the first week.
    press(&mut a, "t");
    press(&mut a, "↓\n");
    let mut a = app();
    screen(&mut a);
    let (x, y) = (
        a.chart.as_ref().unwrap().area.x,
        a.chart.as_ref().unwrap().area.y,
    );
    mouse(&mut a, MouseEventKind::Down(LEFT), x + 1, y + 3);
    mouse(&mut a, MouseEventKind::Up(LEFT), x + 1, y + 3);
    assert_eq!(a.period.name(a.h.now), "3 Dec");
    assert_eq!(a.range().to - a.range().from, DAY);
    let _ = cw;
}

#[test]
fn long_periods_are_shown_by_month() {
    let start = jiff::civil::date(2024, 3, 10);
    let days: Vec<_> = (0..1000)
        .map(|i| {
            (
                start.checked_add(jiff::Span::new().days(i)).unwrap(),
                (i % 5) as u32,
            )
        })
        .collect();
    assert!(
        crate::view::calendar(&THEMES[0], &days, 80, None).is_none(),
        "too many weeks"
    );
    let cal = crate::view::year_calendar(&THEMES[0], &days, 2, None);
    let s = text_of(&cal.lines);
    assert!(
        s.contains("Jan  Feb") && s.contains("2026") && !s.contains("2024 "),
        "{s}"
    );
    assert!(s.contains("earlier years are hidden"), "{s}");
    assert_eq!(cal.spots.len(), 24, "2025 and 2026");
    let cal = crate::view::year_calendar(&THEMES[0], &days, 9, None);
    let s = text_of(&cal.lines);
    assert!(
        s.starts_with("        Jan") && s.contains("  2024             "),
        "{s}"
    );
}

fn text_of(l: &[ratatui::text::Line]) -> String {
    l.iter().map(|l| l.to_string() + "\n").collect()
}

#[test]
fn the_timeline_stays_out_of_the_future() {
    let mut a = app();
    press(&mut a, "3→→→");
    assert_eq!(a.window.1, a.h.now);
    press(&mut a, "h");
    assert!(a.window.1 < a.h.now);
    press(&mut a, "+-----------0");
    assert_eq!(a.window, (a.h.now - DAY, a.h.now));
}

#[test]
fn pasted_text_cannot_press_keys() {
    let mut a = app();
    press(&mut a, "/");
    a.event(Event::Paste("user:arun\n\x1bq".into()));
    assert!(!a.quit && a.editing.is_some());
    assert_eq!(a.filter, "user:arunq");
}
