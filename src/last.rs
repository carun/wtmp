//! `wtmpdb last`, reproduced: same options, same output. Ported from the C
//! `print_entry` and `print_line`, so behaviour that looks odd here is on purpose.

use crate::db::{self, BOOT_TIME, Source, USER_PROCESS};
use crate::getopt::{self, Spec, opt};
use crate::sqlite_ro::Row;
use crate::text::{clean, fit_bytes};
use crate::when::{self, SEC};
use std::io::{self, BufWriter, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::process::{Command, ExitCode, Stdio};

const USAGE: &str = "\
Usage: wtmp last [options] [username...] [tty...]

Options:
  -a, --hostlast      Display hostnames as last entry
  -d, --dns           Translate IP addresses into a hostname
  -f, --file FILE     Use FILE as wtmpdb database
  -F, --fulltimes     Display full times and dates
  -i, --ip            Translate hostnames to IP addresses
  -j, --json          Generate JSON output
  -n, --limit N, -N   Display only first N entries
  -p, --present TIME  Display who was present at TIME
  -R, --nohostname    Don't display hostname
  -S, --service       Display PAM service used to login
  -s, --since TIME    Display who was logged in after TIME
  -t, --until TIME    Display who was logged in until TIME
  -w, --fullnames     Display full IP addresses and user and domain names
  -x, --system        Display system shutdown entries
      --time-format FORMAT  Display timestamps in the specified FORMAT:
                              notime|short|full|iso
TIME must be in the format \"YYYY-MM-DD HH:MM:SS\"
";

const SPECS: &[Spec] = &[
    opt("hostlast", 'a', false),
    opt("dns", 'd', false),
    opt("file", 'f', true),
    opt("fullnames", 'w', false),
    opt("fulltimes", 'F', false),
    opt("ip", 'i', false),
    opt("limit", 'n', true),
    opt("present", 'p', true),
    opt("nohostname", 'R', false),
    opt("service", 'S', false),
    opt("since", 's', true),
    opt("system", 'x', false),
    opt("until", 't', true),
    opt("time-format", TIME_FORMAT, true),
    opt("json", 'j', false),
    opt("help", 'h', false),
];
const TIME_FORMAT: char = '\u{1}';

#[derive(Clone, Copy, PartialEq)]
enum Fmt {
    Ctime,
    Short,
    HhMm,
    NoTime,
    Iso,
}

impl Fmt {
    fn show(self, usec: i64) -> String {
        match self {
            Fmt::Ctime => when::strftime("%a %b %e %H:%M:%S %Y", usec),
            Fmt::Short => when::strftime("%a %b %e %H:%M", usec),
            Fmt::HhMm => when::strftime("%H:%M", usec),
            Fmt::Iso => when::strftime("%FT%T%z", usec),
            Fmt::NoTime => String::new(),
        }
    }
    fn width(self) -> usize {
        match self {
            Fmt::Ctime => 24,
            Fmt::Short => 16,
            Fmt::HhMm => 5,
            Fmt::Iso => 25,
            Fmt::NoTime => 0,
        }
    }
}

struct Opts {
    file: Option<String>,
    host_last: bool,
    dns: bool,
    ip: bool,
    json: bool,
    limit: u64,
    present: i64,
    no_host: bool,
    service: bool,
    since: i64,
    until: i64,
    full_names: bool,
    system: bool,
    login_fmt: Fmt,
    logout_fmt: Fmt,
    begins_fmt: Fmt,
    only: Vec<String>,
}

fn parse(args: &[String]) -> Result<Option<Opts>, (String, bool)> {
    let (opts, only) = getopt::parse(args, SPECS, true).map_err(|e| (e, true))?;
    let mut o = Opts {
        file: None,
        host_last: false,
        dns: false,
        ip: false,
        json: false,
        limit: 0,
        present: 0,
        no_host: false,
        service: false,
        since: 0,
        until: 0,
        full_names: false,
        system: false,
        login_fmt: Fmt::Short,
        logout_fmt: Fmt::HhMm,
        begins_fmt: Fmt::Ctime,
        only,
    };
    let time = |v: &str| match when::parse_last_time(v) {
        Some(t) => Ok(t / SEC),
        None => Err((format!("Invalid time value '{v}'"), false)),
    };
    for (c, v) in opts {
        match c {
            '0'..='9' => {
                o.limit = o
                    .limit
                    .saturating_mul(10)
                    .saturating_add(c.to_digit(10).unwrap_or(0).into());
            }
            'a' => o.host_last = true,
            'd' => o.dns = true,
            'f' => o.file = Some(v),
            'F' => (o.login_fmt, o.logout_fmt) = (Fmt::Ctime, Fmt::Ctime),
            'i' => o.ip = true,
            'j' => o.json = true,
            'n' => {
                let digits: String = v.trim().chars().take_while(char::is_ascii_digit).collect();
                o.limit = if digits.is_empty() {
                    0
                } else {
                    digits.parse().unwrap_or(u64::MAX)
                };
            }
            'p' => o.present = time(&v)?,
            'R' => o.no_host = true,
            's' => o.since = time(&v)?,
            'S' => o.service = true,
            't' => o.until = time(&v)?,
            'w' => o.full_names = true,
            'x' => o.system = true,
            'h' => return Ok(None),
            _ => {
                (o.login_fmt, o.logout_fmt, o.begins_fmt) = match v.as_str() {
                    "notime" => (Fmt::NoTime, Fmt::NoTime, Fmt::NoTime),
                    "short" => (Fmt::Short, Fmt::HhMm, Fmt::Short),
                    "full" => (Fmt::Ctime, Fmt::Ctime, Fmt::Ctime),
                    "iso" => (Fmt::Iso, Fmt::Iso, Fmt::Iso),
                    _ => return Err((format!("Invalid time format '{v}'"), false)),
                }
            }
        }
    }
    for (on, a, b) in [
        (o.no_host && o.host_last, 'a', 'R'),
        (o.no_host && o.dns, 'd', 'R'),
        (o.no_host && o.ip, 'i', 'R'),
        (o.dns && o.ip, 'd', 'i'),
    ] {
        if on {
            return Err((
                format!("The options -{a} and -{b} cannot be used together."),
                true,
            ));
        }
    }
    Ok(Some(o))
}

pub fn main(args: &[String]) -> ExitCode {
    let opts = match parse(args) {
        Ok(Some(o)) => o,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err((message, usage)) => {
            eprintln!("{message}");
            if usage {
                eprint!("{USAGE}");
            }
            return ExitCode::FAILURE;
        }
    };
    let source = Source {
        file: opts.file.clone(),
        archives: false,
    };
    let rows = match db::load(&source) {
        Ok(l) => l.rows,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut out = BufWriter::new(io::stdout().lock());
    match print(&opts, &rows, &mut out).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn length(start: i64, stop: i64) -> String {
    if stop < start {
        return "(INVALID)".into();
    }
    let secs = (stop - start) / SEC;
    let (m, h, d) = (secs / 60 % 60, secs / 3600 % 24, secs / 86400);
    match (d, h) {
        (0, 0) => format!(" (00:{m:02})"),
        (0, _) => format!(" ({h:02}:{m:02})"),
        _ => format!("({d}+{h:02}:{m:02})"),
    }
}

struct Line<'a> {
    user: &'a str,
    tty: &'a str,
    host: &'a str,
    service: &'a str,
    login: String,
    logout: String,
    length: String,
}

struct Printer<'a, W> {
    o: &'a Opts,
    out: &'a mut W,
    first: bool,
}

impl<W: Write> Printer<'_, W> {
    fn line(&mut self, l: &Line) -> io::Result<()> {
        if self.o.json {
            self.json(l)
        } else {
            self.text(l)
        }
    }

    fn json(&mut self, l: &Line) -> io::Result<()> {
        let q = |s: &str| serde_json::Value::from(s).to_string();
        let out = &mut *self.out;
        if !std::mem::replace(&mut self.first, false) {
            out.write_all(b",\n")?;
        }
        writeln!(out, "     {{ \"user\": {},", q(l.user))?;
        writeln!(out, "       \"tty\": {},", q(l.tty))?;
        if !self.o.no_host {
            writeln!(out, "       \"hostname\": {},", q(l.host))?;
        }
        if self.o.service {
            writeln!(
                out,
                "       \"service\": {},",
                q(&format!(" {:<12.12}", l.service))
            )?;
        }
        writeln!(out, "       \"login\": {},", q(&l.login))?;
        if l.length.starts_with([' ', '(']) {
            let len = l.length.trim_start().trim_matches(['(', ')']);
            writeln!(out, "       \"logout\": {},", q(&l.logout))?;
            writeln!(out, "       \"length\": {}", q(len))?;
        } else {
            let both = format!("{} {}", l.logout, l.length);
            writeln!(out, "       \"logout\": {}", q(&both))?;
        }
        write!(out, "     }}")
    }

    fn text(&mut self, l: &Line) -> io::Result<()> {
        let o = self.o;
        let cut =
            |s: &str, n: usize| fit_bytes(&clean(s), if o.full_names { usize::MAX } else { n });
        let user = if l.user == "soft-reboot" && !o.full_names {
            "s-reboot"
        } else {
            l.user
        };
        let (user, host) = (cut(user, 8), cut(l.host, 16));
        let tty = fit_bytes(&clean(l.tty), 12);
        let service = if o.service {
            format!(" {:<12}", fit_bytes(&clean(l.service), 12))
        } else {
            String::new()
        };
        let (w1, w2) = (o.login_fmt.width(), o.logout_fmt.width());
        let times = format!("{:<w1$.w1$} - {:<w2$.w2$} {}", l.login, l.logout, l.length);
        if o.no_host {
            writeln!(self.out, "{user:<8} {tty:<12}{service} {times}")
        } else if o.host_last {
            let (login, logout) = (&l.login, &l.logout);
            let times = format!("{login:<w1$.w1$} - {logout:<w2$.w2$} {:<12.12}", l.length);
            let host = clean(l.host);
            writeln!(self.out, "{user:<8} {tty:<12}{service} {times} {host}")
        } else {
            writeln!(self.out, "{user:<8} {tty:<12} {host:<16}{service} {times}")
        }
    }
}

fn print(o: &Opts, rows: &[Row], out: &mut impl Write) -> io::Result<()> {
    if o.json {
        out.write_all(b"{\n   \"entries\": [\n")?;
    }
    let mut p = Printer {
        o,
        out,
        first: true,
    };
    let mut begins = None;
    let mut shown = 0u64;
    let mut newer_boot = 0;
    let mut after_reboot = 0;

    for r in rows {
        if o.limit != 0 && shown >= o.limit {
            break;
        }
        let logout = r.logout.unwrap_or(0);
        begins = Some(begins.map_or(r.login, |b: i64| b.min(r.login)));

        // Shutdown times matter for -x, so they decide whether a boot is in range.
        let end = if r.kind == i64::from(o.system) && logout != 0 {
            logout
        } else {
            r.login
        };
        if (o.since != 0 && o.since > end / SEC) || (o.until != 0 && o.until < r.login / SEC) {
            if o.system && r.kind == BOOT_TIME {
                newer_boot = r.login;
            }
            continue;
        }
        let tty = r.tty.as_deref().unwrap_or("?");
        if !o.only.is_empty() && !o.only.iter().any(|m| *m == r.user || m == tty) {
            continue;
        }

        let hhmm = o.logout_fmt == Fmt::HhMm;
        let (logout_text, len) = if logout != 0 {
            (o.logout_fmt.show(logout), length(r.login, logout))
        } else if after_reboot != 0 {
            ("crash".into(), String::new())
        } else {
            match (r.kind, hhmm) {
                (USER_PROCESS, true) => ("still".into(), "logged in".into()),
                (USER_PROCESS, false) => ("still logged in".into(), String::new()),
                (BOOT_TIME, true) => ("still".into(), "running".into()),
                (BOOT_TIME, false) => ("still running".into(), String::new()),
                (k, _) => ("ERROR".into(), format!("Unknown: {k}")),
            }
        };

        let mut host = r.host.clone().unwrap_or_default();
        if !host.is_empty() {
            if o.dns {
                host = reverse_dns(&host).unwrap_or(host);
            } else if o.ip {
                host = forward_dns(&host).unwrap_or(host);
            }
        }
        let service = r.service.as_deref().unwrap_or("");

        if o.system && r.kind == BOOT_TIME && newer_boot != 0 && logout != 0 {
            let at = logout / SEC;
            if (o.until == 0 || o.until >= at) && (o.since == 0 || o.since <= at) {
                p.line(&Line {
                    user: "shutdown",
                    tty: "system down",
                    host: &host,
                    service,
                    login: o.login_fmt.show(logout),
                    logout: o.logout_fmt.show(newer_boot),
                    length: length(logout, newer_boot),
                })?;
            }
        }
        let mut tty = tty;
        if r.kind == BOOT_TIME {
            if o.system {
                newer_boot = r.login;
            }
            tty = "system boot";
            after_reboot = r.login;
        }

        if o.present != 0
            && (o.present < r.login / SEC
                || (logout > 0 && logout / SEC < o.present)
                || (logout == 0 && after_reboot > 0 && after_reboot / SEC < o.present))
        {
            continue;
        }

        let at = r.login / SEC;
        if (o.until == 0 || o.until >= at) && (o.since == 0 || o.since <= at) {
            p.line(&Line {
                user: &r.user,
                tty,
                host: &host,
                service,
                login: o.login_fmt.show(r.login),
                logout: logout_text,
                length: len,
            })?;
        }
        shown += 1;
    }

    let name = o.file.as_deref().unwrap_or("wtmpdb");
    match (begins, o.json) {
        (None, false) => writeln!(out, "{name} has no entries"),
        (Some(t), false) if o.begins_fmt != Fmt::NoTime => {
            writeln!(out, "\n{name} begins {}", o.begins_fmt.show(t))
        }
        (Some(_), false) => Ok(()),
        (Some(t), true) if o.begins_fmt != Fmt::NoTime => {
            write!(
                out,
                "\n   ],\n   \"start\": \"{}\"\n}}\n",
                o.begins_fmt.show(t)
            )
        }
        // The C version leaves the list unclosed when there are no entries.
        (_, true) => out.write_all(b"\n   ]\n}\n"),
    }
}

fn forward_dns(host: &str) -> Option<String> {
    Some((host, 0).to_socket_addrs().ok()?.next()?.ip().to_string())
}

/// The standard library has no reverse lookup, so ask the system resolver.
fn reverse_dns(host: &str) -> Option<String> {
    let ip: IpAddr = host.parse().ok()?;
    let out = Command::new("getent")
        .args(["hosts", &ip.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let line = String::from_utf8(out.stdout).ok()?;
    Some(line.split_whitespace().nth(1)?.to_owned())
}
