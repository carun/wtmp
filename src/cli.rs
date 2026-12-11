//! The command line.

use crate::alerts::{self, Rules};
use crate::config;
use crate::db::Source;
use crate::model::{History, Range};
use crate::query::Query;
use crate::report::{self, Report};
use crate::stats::By;
use crate::theme::{self, Level};
use crate::{admin, html, last, tui, watch, when};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "wtmp",
    version,
    about = "Who logged in, when, and from where",
    after_help = "Run without a command for the dashboard.\nTimes can be a span such as 7d or 12h, a date such as 2026-12-01, today or yesterday."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
    #[command(flatten)]
    common: Common,
}

#[derive(Args, Clone, Default)]
struct Common {
    /// Start of the period [default: 30d]
    #[arg(long, global = true, value_name = "TIME")]
    since: Option<String>,
    /// End of the period
    #[arg(long, global = true, value_name = "TIME")]
    until: Option<String>,
    /// The whole history
    #[arg(long, global = true, conflicts_with = "since")]
    all: bool,
    /// Only this user
    #[arg(long, global = true, value_name = "NAME")]
    user: Option<String>,
    /// Only logins from this host or address
    #[arg(long, global = true, value_name = "HOST")]
    host: Option<String>,
    /// Only this login method, such as sshd
    #[arg(long, global = true, value_name = "NAME")]
    service: Option<String>,
    /// A filter, such as 'from:10.0.* longer:1h -via:login'
    #[arg(long = "where", global = true, value_name = "FILTER")]
    filter: Option<String>,
    #[arg(long, global = true, value_enum, default_value = "table")]
    format: Format,
    /// Same as --format json
    #[arg(long, global = true, conflicts_with = "format")]
    json: bool,
    /// Same as --format csv
    #[arg(long, global = true, conflicts_with_all = ["format", "json"])]
    csv: bool,
    /// Colour theme (see `wtmp config`)
    #[arg(long, global = true, value_name = "NAME")]
    theme: Option<String>,
    #[arg(long, global = true, value_enum, default_value = "auto")]
    color: When,
    /// Read this database instead of the system's
    #[arg(short, long, global = true, value_name = "FILE")]
    file: Option<String>,
    /// Leave out databases that `rotate` has put aside
    #[arg(long, global = true)]
    no_archives: bool,
}

#[derive(Clone, Copy, ValueEnum, Default, PartialEq)]
pub enum Format {
    #[default]
    Table,
    Json,
    Csv,
    Markdown,
}

#[derive(Clone, Copy, ValueEnum, Default, PartialEq)]
enum When {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, ValueEnum)]
enum ByArg {
    User,
    Host,
    Service,
    Hour,
    Weekday,
    Kernel,
}

#[derive(Subcommand)]
enum Cmd {
    /// An overview in a few lines
    Summary,
    /// List logins
    Sessions {
        /// Show at most this many [default: 50 in a table, otherwise all]
        #[arg(short = 'n', long)]
        limit: Option<usize>,
    },
    /// Who is logged in now
    Who,
    /// When the machine was started and stopped
    Boots,
    /// Logins drawn against time
    Timeline,
    /// Everything about one user
    User { name: String },
    /// Count logins by user, host, service and so on
    Stats {
        #[arg(long, value_enum, default_value = "user")]
        by: ByArg,
        /// Compare with the period before
        #[arg(long)]
        compare: bool,
    },
    /// Things worth a second look; the exit code is 1 if there are any
    Alerts,
    /// Print logins and logouts as they happen
    Watch {
        /// Show desktop notifications too
        #[arg(long)]
        notify: bool,
    },
    /// Write a report to a file
    Report {
        /// The web page to create
        #[arg(long, value_name = "FILE")]
        html: PathBuf,
    },
    /// Create the settings file if there isn't one, and say where it is
    Config,
    /// The classic `last` (`wtmp last --help` lists its own options)
    #[command(disable_help_flag = true)]
    Last {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Record that the machine started
    Boot {
        #[arg(short, long)]
        quiet: bool,
    },
    /// Record that the machine is stopping
    Shutdown,
    /// Print when the machine last started
    Boottime,
    /// Move old entries to a separate database
    Rotate {
        /// Keep this many days
        #[arg(short, long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(0..=36500))]
        days: u32,
    },
    /// Import old wtmp files
    Import {
        #[arg(required = true)]
        logs: Vec<PathBuf>,
    },
}

/// Runs the program and returns its exit code.
pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let name = args.first().map(Path::new).and_then(Path::file_name);
    if name.is_some_and(|n| n == "last") {
        return last::main(&args[1..]);
    }
    if args.get(1).is_some_and(|a| a == "last") {
        return last::main(&args[2..]);
    }
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("wtmp: {e}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(cli: Cli) -> Result<ExitCode, String> {
    let c = cli.common;
    let source = Source {
        file: c.file.clone(),
        archives: !c.no_archives,
    };

    // These neither need nor understand the reporting options.
    match &cli.command {
        Some(Cmd::Boot { quiet }) => return admin::boot(&c.file, *quiet),
        Some(Cmd::Shutdown) => return admin::shutdown(&c.file),
        Some(Cmd::Rotate { days }) => return admin::rotate(&c.file, *days),
        Some(Cmd::Import { logs }) => return admin::import(&c.file, logs),
        Some(Cmd::Boottime) => return admin::boottime(&source),
        Some(Cmd::Config) => return show_config(),
        Some(Cmd::Last { args }) => {
            let file = c.file.iter().flat_map(|f| ["-f".to_owned(), f.clone()]);
            let args: Vec<_> = file.chain(args.iter().cloned()).collect();
            return Ok(last::main(&args));
        }
        _ => {}
    }

    let settings = config::load()?;
    if let Some(name) = &c.theme
        && theme::find(name).is_none()
    {
        return Err(format!(
            "there's no theme \"{name}\"; try: {}",
            theme::names()
        ));
    }
    let chosen = c
        .theme
        .as_ref()
        .or(settings.theme.as_ref())
        .and_then(|n| theme::find(n));
    let tty = io::stdout().is_terminal();
    let level = match c.color {
        When::Never => Level::None,
        When::Auto if !tty => Level::None,
        When::Auto => Level::detect(),
        When::Always => match Level::detect() {
            Level::None => Level::Ansi16,
            l => l,
        },
    };
    let filter = c.filter();
    let format = match (c.json, c.csv) {
        (true, _) => Format::Json,
        (_, true) => Format::Csv,
        _ => c.format,
    };

    if cli.command.is_none() && tty && io::stdin().is_terminal() && format == Format::Table {
        Query::parse(&filter)?;
        let since = c
            .since
            .as_deref()
            .or(settings.range.as_deref())
            .unwrap_or("30d");
        let range = c.range(settings.range.as_deref())?;
        // Keep "the last 30 days" moving along with the clock.
        let period = match when::parse_span(since) {
            Some(span) if !c.all && c.until.is_none() => tui::Period::Last(span),
            _ => tui::Period::Only(range),
        };
        let level = if c.color == When::Never {
            Level::None
        } else {
            Level::detect()
        };
        let theme = chosen.unwrap_or(&theme::THEMES[0]);
        let opts = tui::Options {
            source,
            period,
            filter,
            theme,
            level,
            config: settings,
        };
        return tui::run(opts).map(|()| ExitCode::SUCCESS);
    }

    let range = c.range(settings.range.as_deref())?;
    let mut h = History::load(&source)?;
    for note in &h.notes {
        eprintln!("wtmp: skipped: {note}");
    }
    let rules: Rules = settings.rules();
    let mut found = alerts::find(&h, range, &rules);
    let query = Query::parse(&filter)?;
    if !query.is_empty() {
        let now = h.now;
        let keep: Vec<_> = query
            .filter(h.sessions.iter(), now)
            .into_iter()
            .cloned()
            .collect();
        h.sessions = keep;
        found.retain(|a| h.sessions.iter().any(|s| s.start == a.time));
    }
    let r = Report {
        users: h.users(),
        h: &h,
        range,
        range_name: c.range_name(settings.range.as_deref()),
        alerts: found,
        // One-shot output shares the screen with everything else, so unless a
        // theme was asked for it uses the terminal's own colours.
        theme: level.theme(chosen.unwrap_or(theme::terminal())),
        level,
        format,
        width: width(),
    };
    let printed = match cli.command.unwrap_or(Cmd::Summary) {
        Cmd::Summary => r.summary(),
        Cmd::Sessions { limit } => r.sessions(limit),
        Cmd::Who => r.who(),
        Cmd::Boots => r.boots(),
        Cmd::Timeline => r.timeline(),
        Cmd::User { name } => r.user(&name)?,
        Cmd::Stats { by, compare } => r.stats(by.into(), compare),
        Cmd::Alerts => {
            r.print_alerts().map_err(|e| e.to_string())?;
            return Ok(ExitCode::from(u8::from(!r.alerts.is_empty())));
        }
        Cmd::Watch { notify } => return watch::run(&source, &query, &r, notify),
        Cmd::Report { html: path } => {
            let theme = chosen
                .filter(|t| t.name != "terminal")
                .unwrap_or(&theme::THEMES[0]);
            html::write(&r, theme, &path)?;
            println!("Wrote {}", path.display());
            return Ok(ExitCode::SUCCESS);
        }
        _ => unreachable!("handled above"),
    };
    match printed {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.to_string()),
        _ => Ok(ExitCode::SUCCESS),
    }
}

impl From<ByArg> for By {
    fn from(b: ByArg) -> By {
        match b {
            ByArg::User => By::User,
            ByArg::Host => By::Host,
            ByArg::Service => By::Service,
            ByArg::Hour => By::Hour,
            ByArg::Weekday => By::Weekday,
            ByArg::Kernel => By::Kernel,
        }
    }
}

impl Common {
    /// `--user` and friends are shorthand for parts of a filter.
    fn filter(&self) -> String {
        let parts = [
            ("user", &self.user),
            ("from", &self.host),
            ("via", &self.service),
        ];
        let mut out: Vec<String> = parts
            .into_iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}:{v}")))
            .collect();
        out.extend(self.filter.clone());
        out.join(" ")
    }

    fn range(&self, default: Option<&str>) -> Result<Range, String> {
        let parse = |s: &str| {
            when::parse_time(s).ok_or_else(|| format!("\"{s}\" isn't a time; try 7d or 2026-12-01"))
        };
        let since = self.since.as_deref().or(default).unwrap_or("30d");
        let from = match since {
            _ if self.all => 0,
            "all" => 0,
            s => parse(s)?,
        };
        let to = self
            .until
            .as_deref()
            .map(parse)
            .transpose()?
            .unwrap_or(i64::MAX);
        if to <= from {
            return Err("the period ends before it starts".into());
        }
        Ok(Range { from, to })
    }

    fn range_name(&self, default: Option<&str>) -> String {
        let since = self.since.as_deref().or(default).unwrap_or("30d");
        let mut name = match since {
            _ if self.all => "All time".to_owned(),
            "all" => "All time".to_owned(),
            "today" | "yesterday" => format!("Since {since}"),
            s => report::span_name(s),
        };
        if let Some(u) = &self.until {
            name = format!("{name}, until {u}");
        }
        name
    }
}

fn show_config() -> Result<ExitCode, String> {
    let path = config::path().ok_or("no home directory")?;
    if path.exists() {
        println!("{}", path.display());
    } else {
        let dir = path.parent().unwrap_or(&path);
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&path, config::EXAMPLE).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("Created {}", path.display());
    }
    Ok(ExitCode::SUCCESS)
}

/// The terminal's width, or 100 when there isn't one.
fn width() -> usize {
    if io::stdout().is_terminal() {
        ratatui::crossterm::terminal::size().map_or(80, |(w, _)| w.max(40) as usize)
    } else {
        100
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn arguments_are_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn filters_combine() {
        let c = Common {
            user: Some("a".into()),
            filter: Some("longer:1h".into()),
            ..Common::default()
        };
        assert_eq!(c.filter(), "user:a longer:1h");
    }
}
