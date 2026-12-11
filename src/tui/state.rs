//! What the dashboard is showing, and the actions that change it.

use super::{Options, PERIODS, Period};
use crate::alerts::{self, Alert, Kind, Rules};
use crate::cli::Format;
use crate::config::{self, Config};
use crate::model::{Boot, End, History, Range, Session};
use crate::query::Query;
use crate::report::{self, Report};
use crate::stats::{self, By, Rank};
use crate::theme::{Level, THEMES, Theme};
use crate::view::Ctx;
use crate::{html, text, watch, when};
use jiff::civil::Date;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Matcher, Utf32Str};
use ratatui::layout::Rect;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Activity,
    Sessions,
    Timeline,
    Boots,
    Users,
}

impl View {
    pub const ALL: [View; 5] = [
        View::Activity,
        View::Sessions,
        View::Timeline,
        View::Boots,
        View::Users,
    ];

    pub fn name(self) -> &'static str {
        ["Activity", "Sessions", "Timeline", "Boots", "Users"][self as usize]
    }

    /// Also takes the names of the views Activity replaced.
    pub fn find(name: &str) -> Option<View> {
        let name = name.to_lowercase();
        if name == "overview" || name == "stats" {
            return Some(View::Activity);
        }
        View::ALL
            .into_iter()
            .find(|v| v.name().eq_ignore_ascii_case(&name))
    }
}

/// Parts of the Activity view that can be focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Now,
    Alerts,
    Chart,
    Ranks,
}

impl Panel {
    pub const ALL: [Panel; 4] = [Panel::Now, Panel::Alerts, Panel::Chart, Panel::Ranks];
}

/// How Activity draws the period, which depends on how long it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// One day or less: a column per hour.
    Hours,
    /// Up to 8 days: a row per day, a column per hour.
    Days,
    /// Longer: a calendar of days.
    Calendar,
    /// Too long for a calendar of days: a grid of months.
    Months,
    /// Any period folded into one week, by weekday and hour.
    Week,
}

/// Where to return to with Esc.
#[derive(Debug, Clone)]
pub struct Back {
    pub view: View,
    pub period: Period,
    pub filter: String,
    pub panel: Panel,
    pub pick: (usize, usize),
    pub at: [usize; 5],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Newest,
    Longest,
    User,
    From,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Newest, Sort::Longest, Sort::User, Sort::From];
    pub fn name(self) -> &'static str {
        ["newest", "longest", "user", "where from"][self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    User,
    From,
    Via,
    Tty,
    Started,
    Ended,
    Lasted,
    Id,
}

impl Col {
    pub const ALL: [Col; 8] = [
        Col::User,
        Col::From,
        Col::Via,
        Col::Tty,
        Col::Started,
        Col::Ended,
        Col::Lasted,
        Col::Id,
    ];
    pub fn name(self) -> &'static str {
        [
            "user", "from", "via", "tty", "started", "ended", "lasted", "id",
        ][self as usize]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Go(View),
    Theme(usize),
    Period(Period),
    Filter(String),
    SaveFilter,
    OtherPeriod,
    Sort(Sort),
    Alert(Kind),
    Export(Export),
    Column(Col),
    Themes,
    Periods,
    Live,
    Density,
    Reload,
    Help,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Csv,
    Json,
    Markdown,
    Html,
}

pub struct Choice {
    pub label: String,
    pub hint: String,
    pub on: Option<bool>,
    pub action: Action,
}

impl Choice {
    fn new(label: impl Into<String>, hint: impl Into<String>, action: Action) -> Choice {
        Choice {
            label: label.into(),
            hint: hint.into(),
            on: None,
            action,
        }
    }
}

pub enum Ask {
    FilterName,
    Period,
}

pub enum Modal {
    Help {
        top: usize,
    },
    Details,
    /// A list to pick from. `typed` is there when it can be searched.
    Menu {
        title: &'static str,
        all: Vec<Choice>,
        shown: Vec<usize>,
        at: usize,
        typed: Option<String>,
    },
    Input {
        ask: Ask,
        typed: String,
    },
}

/// A row of the Sessions list.
pub enum Item {
    Day(Date),
    Session(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Tab(View),
    Panel(Panel),
    Row(Panel, usize),
    /// A cell of the Activity chart.
    Cell(usize, usize),
    /// Zooms into this stretch of time.
    Time(i64, i64),
    /// Groups the rankings this way.
    By(By),
    /// A row of the main list in the current view.
    List(usize),
    Choice(usize),
    Filter,
    Period,
}

/// Where a chart is, so that dragging over it can select time.
pub struct Chart {
    pub area: Rect,
    /// The start of each column, and the end of the last.
    pub edges: Vec<i64>,
    pub cw: u16,
}

pub struct App {
    pub h: History,
    pub users: Vec<String>,
    pub config: Config,
    pub rules: Rules,
    pub theme: &'static Theme,
    pub level: Level,
    pub view: View,
    pub period: Period,
    pub alerts: Vec<Alert>,

    pub filter: String,
    /// The filter before editing began, while it's being edited.
    pub editing: Option<String>,
    pub query: Query,
    pub filter_error: Option<String>,
    /// Sessions in the period that match the filter, in order.
    pub found: Vec<usize>,
    pub in_period: usize,
    pub items: Vec<Item>,
    pub sort: Sort,
    pub columns: Vec<Col>,
    pub compact: bool,

    pub panel: Panel,
    /// The selected cell of the chart: row and column, or 0 and a day or
    /// month for calendars.
    pub pick: Option<(usize, usize)>,
    /// What the chart showed when last drawn, and its rows and columns.
    pub mode: Mode,
    pub shape: (usize, usize),
    /// Shows a typical week instead of the days of a long period.
    pub week: bool,
    pub back: Vec<Back>,
    /// Selected row of each Activity panel.
    pub rows: [usize; 4],
    /// Selected row of each view, by `View`.
    pub at: [usize; 5],
    pub by: By,
    pub window: (i64, i64),
    pub lanes_top: usize,

    pub modal: Option<Modal>,
    /// What to go back to if the theme picker is cancelled.
    pub old_theme: Option<&'static Theme>,
    pub hits: Vec<(Rect, Hit)>,
    pub chart: Option<Chart>,
    /// Where the chart's first column was last drawn.
    pub chart_x: u16,
    pub drag: Option<(u16, u16)>,
    pub page: usize,

    pub live: bool,
    pub reload: bool,
    pub load_error: Option<String>,
    pub toast: Option<(String, bool, Instant)>,
    pub quit: bool,
}

impl App {
    pub fn new(o: Options, h: History) -> Result<App, String> {
        let c = o.config;
        let query = Query::parse(&o.filter)?;
        let view = match c.view.as_deref() {
            None => View::Activity,
            Some(v) => View::find(v).ok_or_else(|| format!("settings: there's no view \"{v}\""))?,
        };
        let default = ["user", "from", "via", "tty", "started", "lasted"].map(str::to_owned);
        let columns = c
            .columns
            .clone()
            .unwrap_or(default.into())
            .iter()
            .map(|n| {
                Col::ALL
                    .into_iter()
                    .find(|x| x.name() == n)
                    .ok_or_else(|| format!("settings: there's no column \"{n}\""))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut app = App {
            users: Vec::new(),
            rules: c.rules(),
            theme: o.level.theme(o.theme),
            level: o.level,
            view: if o.filter.is_empty() {
                view
            } else {
                View::Sessions
            },
            period: o.period,
            alerts: Vec::new(),
            filter: o.filter,
            editing: None,
            query,
            filter_error: None,
            found: Vec::new(),
            in_period: 0,
            items: Vec::new(),
            sort: Sort::Newest,
            columns,
            compact: c.density.as_deref() == Some("compact"),
            panel: Panel::Chart,
            pick: None,
            mode: Mode::Calendar,
            shape: (0, 0),
            week: false,
            back: Vec::new(),
            rows: [0; 4],
            at: [0; 5],
            by: By::User,
            window: (h.now - when::DAY, h.now),
            lanes_top: 0,
            modal: None,
            old_theme: None,
            hits: Vec::new(),
            chart: None,
            chart_x: 0,
            drag: None,
            page: 10,
            live: c.live.unwrap_or(true),
            reload: false,
            load_error: None,
            toast: None,
            quit: false,
            config: c,
            h,
        };
        app.refresh();
        Ok(app)
    }

    /// Swaps in fresh data, keeping the selected session selected.
    pub fn update(&mut self, h: History) {
        let selected = self.selected().map(watch::key);
        // A timeline showing the present keeps showing it.
        let (from, to) = self.window;
        if to >= self.h.now {
            self.window = (from + h.now - to, h.now);
        }
        self.h = h;
        self.load_error = None;
        self.refresh();
        if let Some(k) = selected
            && let Some(i) = self
                .found
                .iter()
                .position(|i| watch::key(&self.h.sessions[*i]) == k)
        {
            self.at[View::Sessions as usize] = i;
        }
    }

    pub fn range(&self) -> Range {
        self.period.range(self.h.now)
    }

    pub fn ctx(&self) -> Ctx<'_> {
        Ctx {
            h: &self.h,
            range: self.range(),
            theme: self.theme,
            users: &self.users,
        }
    }

    pub fn selected(&self) -> Option<&Session> {
        let i = *self.found.get(self.at[View::Sessions as usize])?;
        self.h.sessions.get(i)
    }

    pub fn boots(&self) -> Vec<&Boot> {
        let r = self.range();
        let now = self.h.now;
        self.h
            .boots
            .iter()
            .filter(|b| b.start < r.to && b.until(now) >= r.from)
            .collect()
    }

    /// Recomputes everything that depends on the data, period or filter.
    pub fn refresh(&mut self) {
        self.users = self.h.users();
        let range = self.range();
        self.alerts = alerts::find(&self.h, range, &self.rules);

        let in_range = |s: &&Session| range.has(s.start);
        self.in_period = self.h.sessions.iter().filter(in_range).count();
        let now = self.h.now;
        let mut found: Vec<&Session> = self
            .query
            .filter(self.h.sessions.iter().filter(in_range), now);
        match self.sort {
            Sort::Newest => {}
            Sort::Longest => {
                found.sort_by_key(|s| std::cmp::Reverse(s.duration(now).unwrap_or(-1)))
            }
            Sort::User => found.sort_by(|a, b| a.user.cmp(&b.user)),
            Sort::From => found.sort_by(|a, b| a.from().cmp(b.from())),
        }
        let index: std::collections::HashMap<_, _> = self
            .h
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| (std::ptr::from_ref(s), i))
            .collect();
        self.found = found
            .into_iter()
            .map(|s| index[&std::ptr::from_ref(s)])
            .collect();

        self.items.clear();
        let mut day = None;
        for (n, i) in self.found.iter().enumerate() {
            if self.sort == Sort::Newest {
                let d = when::date(self.h.sessions[*i].start);
                if day != Some(d) {
                    self.items.push(Item::Day(d));
                    day = Some(d);
                }
            }
            self.items.push(Item::Session(n));
        }
        self.clamp();
    }

    /// How many rows the current view's list has.
    pub fn list_len(&self) -> usize {
        match self.view {
            View::Sessions => self.found.len(),
            View::Boots => self.boots().len(),
            View::Users => self.users.len(),
            View::Activity => self.panel_len(self.panel),
            View::Timeline => 0,
        }
    }

    pub fn panel_len(&self, p: Panel) -> usize {
        match p {
            Panel::Now => self.h.active().count(),
            Panel::Chart => 0,
            Panel::Ranks => self.ranks(self.by).len(),
            Panel::Alerts => self.alerts.len(),
        }
    }

    /// Rankings that follow the filter.
    pub fn ranks(&self, by: By) -> Vec<Rank> {
        let ok: std::collections::HashSet<_> = self
            .found
            .iter()
            .map(|i| watch::key(&self.h.sessions[*i]))
            .collect();
        let range = self.range();
        let prev = range.previous(&self.h);
        // Sessions before the period are only for comparing, and need filtering afresh.
        let before: std::collections::HashSet<_> = match prev {
            Some(p) => {
                let old = self.h.sessions.iter().filter(|s| p.has(s.start));
                self.query
                    .filter(old, self.h.now)
                    .into_iter()
                    .map(watch::key)
                    .collect()
            }
            None => Default::default(),
        };
        let pass = |s: &Session| ok.contains(&watch::key(s)) || before.contains(&watch::key(s));
        let mut v = stats::rank(&self.h, range, by, &pass);
        v.retain(|r| r.count > 0 || r.before.is_some_and(|b| b > 0));
        v
    }

    pub fn cursor(&mut self) -> &mut usize {
        match self.view {
            View::Activity => &mut self.rows[self.panel as usize],
            v => &mut self.at[v as usize],
        }
    }

    fn clamp(&mut self) {
        let n = self.list_len();
        let c = self.cursor();
        *c = (*c).min(n.saturating_sub(1));
        let n = self.found.len();
        let c = &mut self.at[View::Sessions as usize];
        *c = (*c).min(n.saturating_sub(1));
    }

    pub fn step(&mut self, by: isize) {
        if self.view == View::Timeline {
            self.lanes_top = self.lanes_top.saturating_add_signed(by);
            return;
        }
        if self.view == View::Activity && self.panel == Panel::Chart {
            self.move_pick(by, false);
            return;
        }
        let n = self.list_len();
        let c = self.cursor();
        *c = c.saturating_add_signed(by).min(n.saturating_sub(1));
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), false, Instant::now()));
    }

    pub fn complain(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), true, Instant::now()));
    }

    pub fn toast(&self) -> Option<(&str, bool)> {
        let (text, bad, at) = self.toast.as_ref()?;
        let long = Duration::from_secs(if *bad { 6 } else { 3 });
        (at.elapsed() < long).then_some((text, *bad))
    }

    // ---- actions -----------------------------------------------------------

    pub fn set_filter(&mut self, text: &str) {
        self.filter = text.to_owned();
        let mut query = Query::parse(text);
        self.filter_error = query.as_ref().err().cloned();
        if query.is_err() {
            // Most likely the last word is still being typed, so go by the others.
            let done = text.trim_end().rsplit_once(' ').map_or("", |(a, _)| a);
            query = Query::parse(done);
        }
        if let Ok(q) = query {
            self.query = q;
            self.at[View::Sessions as usize] = 0;
            self.refresh();
        }
    }

    pub fn show(&mut self, filter: &str) {
        self.view = View::Sessions;
        self.set_filter(filter);
    }

    pub fn set_period(&mut self, p: Period) {
        self.period = p;
        self.at = [0; 5];
        self.pick = None;
        self.refresh();
    }

    /// Remembers where we are, before going somewhere Esc should return from.
    pub fn push(&mut self) {
        self.back.push(Back {
            view: self.view,
            period: self.period,
            filter: self.filter.clone(),
            panel: self.panel,
            pick: self.pick.unwrap_or_default(),
            at: self.at,
        });
        // Enough for any real use; stops a held key growing it for ever.
        if self.back.len() > 50 {
            self.back.remove(0);
        }
    }

    pub fn go_back(&mut self) -> bool {
        let Some(b) = self.back.pop() else {
            return false;
        };
        self.view = b.view;
        self.panel = b.panel;
        if self.filter != b.filter {
            self.set_filter(&b.filter);
        }
        self.set_period(b.period);
        self.pick = Some(b.pick);
        self.at = b.at;
        self.clamp();
        true
    }

    /// Shows a stretch of time, in the same view.
    pub fn zoom_to(&mut self, from: i64, to: i64) {
        self.push();
        self.set_period(Period::Only(Range { from, to }));
    }

    /// Moves the chart's selected cell: `by` rows, or columns if `across`.
    pub fn move_pick(&mut self, by: isize, across: bool) {
        let (rows, cols) = self.shape;
        if rows == 0 || cols == 0 {
            return;
        }
        let (r, c) = self.pick.unwrap_or_default();
        let clamp = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
        self.pick = Some(match (self.mode, across) {
            // Calendars run down the weekdays, then across the weeks.
            (Mode::Calendar, false) => (0, clamp(c as isize + by, cols)),
            (Mode::Calendar, true) => (0, clamp(c as isize + 7 * by, cols)),
            (Mode::Months, false) => (0, clamp(c as isize + 12 * by, cols)),
            (Mode::Hours | Mode::Months, _) => (0, clamp(c as isize + by, cols)),
            (Mode::Days | Mode::Week, false) => (clamp(r as isize + by, rows), c),
            (Mode::Days | Mode::Week, true) => (r, (c as isize + by).rem_euclid(24) as usize),
        });
    }

    pub fn act(&mut self, a: Action) {
        match a {
            Action::Go(v) => {
                self.view = v;
                self.clamp();
            }
            Action::Theme(i) => {
                self.theme = self.level.theme(&THEMES[i]);
                self.old_theme = None;
                self.remember(None, "theme", THEMES[i].name.into(), THEMES[i].label);
            }
            Action::Period(p) => self.set_period(p),
            Action::OtherPeriod => {
                self.modal = Some(Modal::Input {
                    ask: Ask::Period,
                    typed: String::new(),
                });
            }
            Action::Filter(f) => self.show(&f),
            Action::SaveFilter => {
                if self.filter.is_empty() || self.filter_error.is_some() {
                    self.complain("There's no filter to save; press / to make one");
                } else {
                    self.modal = Some(Modal::Input {
                        ask: Ask::FilterName,
                        typed: String::new(),
                    });
                }
            }
            Action::Sort(s) => {
                self.sort = s;
                self.refresh();
                self.say(format!("Sorted by {}", s.name()));
            }
            Action::Alert(k) => {
                let on = !self.rules.on(k);
                self.rules.set(k, on);
                self.refresh();
                let what = format!(
                    "{} {}",
                    if on {
                        "Pointing out"
                    } else {
                        "Not pointing out"
                    },
                    k.label()
                );
                self.remember(Some("alerts"), k.key(), on.into(), &what);
            }
            Action::Export(e) => match self.export(e) {
                Ok(name) => self.say(format!("Saved {name}")),
                Err(e) => self.complain(e),
            },
            Action::Column(c) => {
                if let Some(i) = self.columns.iter().position(|x| *x == c) {
                    if self.columns.len() > 1 {
                        self.columns.remove(i);
                    }
                } else {
                    self.columns.push(c);
                    self.columns.sort_by_key(|c| *c as usize);
                }
            }
            Action::Themes => {
                self.old_theme = Some(self.theme);
                let all = THEMES
                    .iter()
                    .enumerate()
                    .map(|(i, t)| Choice::new(t.label, "", Action::Theme(i)))
                    .collect();
                let at = THEMES.iter().position(|t| t == self.theme).unwrap_or(0);
                self.menu("Theme", all, at, false);
            }
            Action::Periods => {
                let mut all: Vec<_> = PERIODS
                    .iter()
                    .map(|(n, p)| Choice::new(*n, "", Action::Period(*p)))
                    .collect();
                all.push(Choice::new("Other...", "", Action::OtherPeriod));
                let at = PERIODS
                    .iter()
                    .position(|(_, p)| *p == self.period)
                    .unwrap_or(6);
                self.menu("Time range", all, at, false);
            }
            Action::Live => {
                self.live = !self.live;
                self.reload = self.live;
                self.say(if self.live {
                    "Watching for new logins"
                } else {
                    "Paused; press r to refresh"
                });
            }
            Action::Density => {
                self.compact = !self.compact;
                let name = if self.compact { "compact" } else { "roomy" };
                self.remember(None, "density", name.into(), &format!("Now {name}"));
            }
            Action::Reload => {
                self.reload = true;
                self.say("Refreshed");
            }
            Action::Help => self.modal = Some(Modal::Help { top: 0 }),
            Action::Quit => self.quit = true,
        }
    }

    /// Saves a setting and says so.
    fn remember(&mut self, table: Option<&str>, key: &str, value: toml_edit::Value, what: &str) {
        if cfg!(test) {
            return;
        }
        match config::save(table, key, value) {
            Ok(()) => self.say(what),
            Err(e) => self.complain(format!("{what}, but couldn't save that: {e}")),
        }
    }

    pub fn save_filter(&mut self, name: &str) {
        let f = self.filter.clone();
        self.config.filters.insert(name.to_owned(), f.clone());
        self.remember(
            Some("filters"),
            name,
            f.into(),
            &format!("Saved as \"{name}\"; find it with Ctrl-P"),
        );
    }

    pub fn menu(&mut self, title: &'static str, all: Vec<Choice>, at: usize, search: bool) {
        let shown = (0..all.len()).collect();
        self.modal = Some(Modal::Menu {
            title,
            all,
            shown,
            at,
            typed: search.then(String::new),
        });
    }

    pub fn columns_menu(&mut self, at: usize) {
        let all = Col::ALL
            .into_iter()
            .map(|c| Choice {
                on: Some(self.columns.contains(&c)),
                ..Choice::new(c.name(), "", Action::Column(c))
            })
            .collect();
        self.menu("Columns", all, at, false);
    }

    pub fn export_menu(&mut self) {
        let all = [
            ("Spreadsheet (CSV)", "filtered sessions", Export::Csv),
            ("JSON", "filtered sessions", Export::Json),
            ("Markdown table", "filtered sessions", Export::Markdown),
            ("Web page", "full report for this period", Export::Html),
        ];
        let all = all
            .into_iter()
            .map(|(a, b, e)| Choice::new(a, b, Action::Export(e)))
            .collect();
        self.menu("Export", all, 0, false);
    }

    pub fn palette(&mut self) {
        let mut all = Vec::new();
        for (i, v) in View::ALL.into_iter().enumerate() {
            all.push(Choice::new(
                format!("Go to {}", v.name()),
                (i + 1).to_string(),
                Action::Go(v),
            ));
        }
        for (name, f) in [
            ("Show active sessions", "is:active"),
            ("Show crashed sessions", "is:crashed"),
            ("Show remote sessions", "is:remote"),
            ("Show root sessions", "is:root"),
            ("Show long sessions", "longer:8h"),
            ("Show everything (clear the filter)", ""),
        ] {
            all.push(Choice::new(name, f, Action::Filter(f.into())));
        }
        for (name, f) in &self.config.filters {
            all.push(Choice::new(
                format!("Saved filter: {name}"),
                f,
                Action::Filter(f.clone()),
            ));
        }
        for u in &self.users {
            all.push(Choice::new(
                format!("User: {u}"),
                "",
                Action::Filter(format!("user:{u}")),
            ));
        }
        for (name, p) in PERIODS {
            all.push(Choice::new(
                format!("Time range: {}", name.to_lowercase()),
                "",
                Action::Period(p),
            ));
        }
        all.push(Choice::new(
            "Time range: other...",
            "t",
            Action::OtherPeriod,
        ));
        for s in Sort::ALL {
            all.push(Choice::new(
                format!("Sort by {}", s.name()),
                "s",
                Action::Sort(s),
            ));
        }
        for (i, t) in THEMES.iter().enumerate() {
            all.push(Choice::new(
                format!("Theme: {}", t.label),
                "",
                Action::Theme(i),
            ));
        }
        for k in Kind::ALL {
            let verb = if self.rules.on(k) { "off" } else { "on" };
            all.push(Choice::new(
                format!("Alerts: turn {verb} {}", k.label()),
                "",
                Action::Alert(k),
            ));
        }
        for (name, e) in [
            ("Export as CSV", Export::Csv),
            ("Export as JSON", Export::Json),
            ("Export as Markdown", Export::Markdown),
            ("Export a web page", Export::Html),
        ] {
            all.push(Choice::new(name, "e", Action::Export(e)));
        }
        all.push(Choice::new("Save this filter", "b", Action::SaveFilter));
        all.push(Choice::new(
            if self.live {
                "Pause live updates"
            } else {
                "Resume live updates"
            },
            "L",
            Action::Live,
        ));
        all.push(Choice::new(
            if self.compact {
                "Roomy layout"
            } else {
                "Compact layout"
            },
            "",
            Action::Density,
        ));
        all.push(Choice::new("Refresh", "r", Action::Reload));
        all.push(Choice::new("Help", "?", Action::Help));
        all.push(Choice::new("Quit", "q", Action::Quit));
        self.menu("Commands", all, 0, true);
    }

    /// Narrows a searchable menu to what's been typed, best match first.
    pub fn search(all: &[Choice], typed: &str) -> Vec<usize> {
        let p = Pattern::parse(typed, CaseMatching::Ignore, Normalization::Smart);
        let mut m = Matcher::default();
        let mut buf = Vec::new();
        let mut hits: Vec<_> = all
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((p.score(Utf32Str::new(&c.label, &mut buf), &mut m)?, i)))
            .collect();
        hits.sort_by_key(|(score, i)| (std::cmp::Reverse(*score), *i));
        hits.into_iter().map(|(_, i)| i).collect()
    }

    /// Enter, in whatever is focused.
    pub fn open(&mut self) {
        let i = *self.cursor();
        match self.view {
            View::Sessions => {
                if self.selected().is_some() {
                    self.modal = Some(Modal::Details);
                }
            }
            View::Timeline => {}
            View::Boots => {
                if let Some(b) = self.boots().get(i) {
                    let end = if b.end == End::Open {
                        i64::MAX
                    } else {
                        b.until(self.h.now) + 1
                    };
                    let r = Range {
                        from: b.start,
                        to: end,
                    };
                    self.push();
                    self.set_period(Period::Only(r));
                    self.view = View::Sessions;
                    self.set_filter("");
                    self.say("Sessions during this boot; esc goes back");
                }
            }
            View::Users => {
                if let Some(u) = self.users.get(i).cloned() {
                    self.push();
                    self.show(&format!("user:{u}"));
                }
            }
            View::Activity => match self.panel {
                Panel::Now => {
                    let user = self.h.active().nth(i).map(|s| s.user.clone());
                    if let Some(u) = user {
                        self.push();
                        self.show(&format!("user:{u} is:active"));
                    }
                }
                Panel::Chart => self.open_cell(),
                Panel::Ranks => {
                    if let Some(r) = self.ranks(self.by).get(i) {
                        let key = r.key.clone();
                        self.push();
                        match self.by {
                            By::Kernel => self.act(Action::Go(View::Boots)),
                            by => self.show(&key_filter(by, &key)),
                        }
                    }
                }
                Panel::Alerts => match self.alerts.get(i).cloned() {
                    Some(Alert {
                        filter: Some(f), ..
                    }) => {
                        self.push();
                        self.show(&f);
                    }
                    Some(a) => {
                        self.push();
                        self.view = View::Boots;
                        let at = self.boots().iter().position(|b| b.start == a.time);
                        self.at[View::Boots as usize] = at.unwrap_or(0);
                    }
                    None => {}
                },
            },
        }
    }

    /// Opens the chart's selected cell: a day or month zooms in, an hour
    /// lists its sessions.
    pub fn open_cell(&mut self) {
        let Some((r, c)) = self.pick else { return };
        let range = self.range();
        let days = stats::per_day(&self.h, range, &[]);
        let Some(first) = days.first().map(|d| d.0) else {
            return;
        };
        let clip = |from: i64, to: i64| (from.max(range.from), to.min(range.to));
        let nth = |n: usize| {
            first
                .checked_add(jiff::Span::new().days(n as i64))
                .unwrap_or(first)
        };
        match self.mode {
            Mode::Calendar => {
                let d = nth(c);
                let (from, to) = clip(when::midnight(d), when::at_hour(d, 24));
                self.zoom_to(from, to);
            }
            Mode::Months => {
                let start = first.first_of_month();
                let Ok(m) = start.checked_add(jiff::Span::new().months(c as i64)) else {
                    return;
                };
                let next = m.checked_add(jiff::Span::new().months(1)).unwrap_or(m);
                let (from, to) = clip(when::midnight(m), when::midnight(next));
                self.zoom_to(from, to);
            }
            Mode::Days | Mode::Hours => {
                let d = if self.mode == Mode::Days {
                    nth(r)
                } else {
                    first
                };
                let (from, to) = clip(when::at_hour(d, c), when::at_hour(d, c + 1));
                if from >= to {
                    return;
                }
                self.push();
                self.set_period(Period::Only(Range { from, to }));
                self.view = View::Sessions;
                self.say("Sessions in this hour; esc goes back");
            }
            Mode::Week => {
                self.push();
                self.show(&format!(
                    "on:{} hour:{c}",
                    stats::WEEKDAYS[r.min(6)].to_lowercase()
                ));
            }
        }
    }

    pub fn zoom(&mut self, wider: bool) {
        const STEPS: [i64; 10] = [
            when::HOUR,
            3 * when::HOUR,
            6 * when::HOUR,
            12 * when::HOUR,
            when::DAY,
            3 * when::DAY,
            7 * when::DAY,
            30 * when::DAY,
            90 * when::DAY,
            365 * when::DAY,
        ];
        let (from, to) = self.window;
        let span = to - from;
        let next = if wider {
            STEPS.iter().find(|s| **s > span)
        } else {
            STEPS.iter().rev().find(|s| **s < span)
        };
        let Some(next) = next else { return };
        // Stay at the present if that's where we are; otherwise keep the middle.
        let to = if to >= self.h.now {
            to
        } else {
            from + span / 2 + next / 2
        };
        self.set_window(to - next, to);
    }

    pub fn pan(&mut self, by: i64) {
        let (from, to) = self.window;
        let d = by * (to - from) / 4;
        self.set_window(from + d, to + d);
    }

    /// Moves the timeline, but never into the future.
    pub fn set_window(&mut self, from: i64, to: i64) {
        let back = (to - self.h.now).max(0);
        self.window = (from - back, to - back);
    }

    /// Handles a finished drag over a chart.
    pub fn select_time(&mut self, a: u16, b: u16) {
        let Some(c) = &self.chart else { return };
        let col = |x: u16| {
            let i = x.saturating_sub(c.area.x) / c.cw.max(1);
            (i as usize).min(c.edges.len().saturating_sub(2))
        };
        let (a, b) = (col(a.min(b)), col(a.max(b)));
        let (Some(from), Some(to)) = (c.edges.get(a), c.edges.get(b + 1)) else {
            return;
        };
        let (from, to) = (*from, *to);
        if self.view == View::Timeline {
            if to - from >= when::MIN {
                self.set_window(from, to);
            }
        } else {
            self.zoom_to(from, to);
        }
    }

    fn export(&self, e: Export) -> Result<String, String> {
        let (ext, format) = match e {
            Export::Csv => ("csv", Format::Csv),
            Export::Json => ("json", Format::Json),
            Export::Markdown => ("md", Format::Markdown),
            Export::Html => ("html", Format::Table),
        };
        let body = if e == Export::Html {
            let r = Report {
                h: &self.h,
                users: self.users.clone(),
                range: self.range(),
                range_name: format!("Period: {}", self.period.name(self.h.now)),
                alerts: self.alerts.clone(),
                theme: self.theme,
                level: self.level,
                format,
                width: 80,
            };
            let t = if self.theme.name == "terminal" {
                &THEMES[0]
            } else {
                self.theme
            };
            html::page(&r, t)
        } else {
            let list: Vec<_> = self
                .found
                .iter()
                .map(|i| report::session_json(&self.h.sessions[*i], self.h.now))
                .collect();
            report::render(&list, format, &report::SESSION_COLUMNS)
        };
        let name = format!(
            "wtmp-{}.{ext}",
            when::strftime("%Y%m%d-%H%M%S", when::now())
        );
        let write = || {
            // Login records are private, and nothing existing is overwritten.
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&name)?;
            f.write_all(body.as_bytes())
        };
        write().map_err(|e: std::io::Error| format!("{name}: {e}"))?;
        Ok(name)
    }

    /// The selected session as text, for copying.
    pub fn copy_text(&self) -> Option<String> {
        let s = self.selected()?;
        let at = when::strftime("%Y-%m-%d %H:%M:%S", s.start);
        let parts = [
            &s.user,
            s.from(),
            s.via(),
            &s.tty,
            &at,
            &s.lasted(self.h.now),
        ];
        Some(text::clean(&parts.join("  ")))
    }
}

fn key_filter(by: By, key: &str) -> String {
    match by {
        By::User => format!("user:{key}"),
        By::Host => format!("from:{key}"),
        By::Service => format!("via:{key}"),
        By::Hour => format!("hour:{}", key[..2].parse::<u8>().unwrap_or(0)),
        By::Weekday => format!("on:{}", key[..3].to_lowercase()),
        By::Kernel => String::new(),
    }
}
