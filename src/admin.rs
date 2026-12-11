//! Commands that change the database. They only ever ask wtmpdbd to do it.

use crate::db::{self, BOOT_TIME, Source, USER_PROCESS};
use crate::varlink;
use crate::when::{self, MIN, SEC};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

type Outcome = Result<ExitCode, String>;

/// The daemon, as these commands use it.
struct Daemon<'a> {
    socket: &'a Path,
}

impl Daemon<'_> {
    fn call(&self, method: &str, parameters: Value) -> Result<Map<String, Value>, String> {
        let method = format!("org.openSUSE.wtmpdb.{method}");
        varlink::call(self.socket, &method, parameters).map_err(|e| {
            if e.not_running() {
                format!(
                    "this needs the wtmpdbd service, which isn't reachable at {} ({e}).\n\
                     wtmp never writes to the database itself. Start wtmpdbd.socket, or use the original wtmpdb.",
                    self.socket.display()
                )
            } else if e.is("org.varlink.service.PermissionDenied") {
                "wtmpdbd only takes changes from root; try again with sudo".into()
            } else {
                format!("wtmpdbd: {e}")
            }
        })
    }

    fn login(&self, kind: i64, user: &str, at: i64, tty: &str, host: &str) -> Result<i64, String> {
        let reply = self.call(
            "Login",
            json!({"Type": kind, "User": user, "LoginTime": at, "TTY": tty, "RemoteHost": host}),
        )?;
        id(&reply)
    }

    fn logout(&self, id: i64, at: i64) -> Result<(), String> {
        self.call("Logout", json!({"ID": id, "LogoutTime": at}))
            .map(drop)
    }
}

fn id(reply: &Map<String, Value>) -> Result<i64, String> {
    let id = reply
        .get("ID")
        .and_then(Value::as_i64)
        .filter(|id| *id >= 0);
    id.ok_or_else(|| "wtmpdbd didn't return an ID".into())
}

fn system(file: &Option<String>) -> Result<Daemon<'static>, String> {
    match file.as_deref() {
        None | Some("varlink") => Ok(Daemon {
            socket: varlink::socket(),
        }),
        Some(_) => Err(
            "--file can't be used here: wtmp only changes the system database, through wtmpdbd"
                .into(),
        ),
    }
}

pub fn boot(file: &Option<String>, quiet: bool) -> Outcome {
    let daemon = system(file)?;
    let kernel =
        std::fs::read_to_string("/proc/sys/kernel/osrelease").map_err(|e| e.to_string())?;
    let uptime = std::fs::read_to_string("/proc/uptime").map_err(|e| e.to_string())?;
    let uptime: f64 = uptime
        .split_whitespace()
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or("can't read /proc/uptime")?;
    let now = when::now();
    let booted = now - (uptime * SEC as f64) as i64;
    let count = soft_reboots();
    let (at, soft) = boot_time(booted, now, count);
    if soft && count.is_none() && !quiet {
        let show = |t| when::strftime("%a %b %e %H:%M:%S %Y", t);
        println!("Boot time too far in the past, using current time:");
        println!("Boot time: {}\nCurrent time: {}", show(booted), show(now));
    }
    let user = if soft { "soft-reboot" } else { "reboot" };
    daemon.login(BOOT_TIME, user, at, "~", kernel.trim())?;
    Ok(ExitCode::SUCCESS)
}

/// A soft reboot keeps the kernel running, so its clock doesn't say when it happened.
fn boot_time(booted: i64, now: i64, soft_reboots: Option<u64>) -> (i64, bool) {
    match soft_reboots {
        Some(0) => (booted, false),
        Some(_) => (now, true),
        None if now - booted > 5 * MIN => (now, true),
        None => (booted, false),
    }
}

/// How many times systemd has soft-rebooted, if it can say.
fn soft_reboots() -> Option<u64> {
    let socket = Path::new("/run/systemd/io.systemd.Manager");
    if let Ok(r) = varlink::call(socket, "io.systemd.Manager.Describe", json!({}))
        && let Some(n) = r
            .get("runtime")
            .and_then(|r| r.get("SoftRebootsCount"))
            .and_then(Value::as_u64)
    {
        return Some(n);
    }
    let out = Command::new("busctl")
        .args([
            "get-property",
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
            "SoftRebootsCount",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8(out.stdout)
        .ok()?
        .trim()
        .strip_prefix("u ")?
        .parse()
        .ok()
}

pub fn shutdown(file: &Option<String>) -> Outcome {
    let daemon = system(file)?;
    let open = id(&daemon.call("GetID", json!({"TTY": "~"}))?)?;
    daemon.logout(open, when::now())?;
    Ok(ExitCode::SUCCESS)
}

pub fn boottime(source: &Source) -> Outcome {
    let source = Source {
        archives: false,
        ..source.clone()
    };
    let rows = db::load(&source)?.rows;
    let Some(boot) = rows.iter().find(|r| r.user == "reboot") else {
        eprintln!("Couldn't read boot entry: Boot time not found");
        return Ok(ExitCode::FAILURE);
    };
    println!(
        "system boot {}",
        when::strftime("%a %b %e %H:%M:%S %Y", boot.login)
    );
    Ok(ExitCode::SUCCESS)
}

pub fn rotate(file: &Option<String>, days: u32) -> Outcome {
    let reply = system(file)?.call("Rotate", json!({"Days": days}))?;
    let entries = reply.get("Entries").and_then(Value::as_u64).unwrap_or(0);
    match reply.get("BackupName").and_then(Value::as_str) {
        Some(name) if entries > 0 => println!("{entries} entries moved to {name}"),
        _ => println!("No old entries found"),
    }
    Ok(ExitCode::SUCCESS)
}

// ---- import --------------------------------------------------------------

const RECORD: usize = 384;
const RUN_LVL: i16 = 1;
const UT_BOOT: i16 = 2;
const UT_USER: i16 = 7;
const UT_DEAD: i16 = 8;

/// The parts of glibc's `struct utmp` that matter here.
#[derive(Clone, PartialEq)]
struct Utmp {
    kind: i16,
    pid: i32,
    line: String,
    reboot_id: bool,
    user: String,
    host: String,
    time: i64,
}

impl Utmp {
    fn read(b: &[u8; RECORD]) -> Utmp {
        let i32_at = |at: usize| i32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        // These fields aren't NUL-terminated when full.
        let text = |at: usize, len: usize| {
            let s = &b[at..at + len];
            let end = s.iter().position(|c| *c == 0).unwrap_or(len);
            String::from_utf8_lossy(&s[..end]).into_owned()
        };
        Utmp {
            kind: i16::from_ne_bytes([b[0], b[1]]),
            pid: i32_at(4),
            line: text(8, 32),
            reboot_id: &b[40..43] == b"~~\0",
            user: text(44, 32),
            host: text(76, 256),
            time: i64::from(i32_at(340)) * SEC + i64::from(i32_at(344)),
        }
    }
}

pub fn import(file: &Option<String>, logs: &[PathBuf]) -> Outcome {
    if !cfg!(any(target_arch = "x86_64", target_arch = "x86")) {
        return Err("import only knows the wtmp layout used on x86".into());
    }
    let daemon = system(file)?;
    for log in logs {
        let fail = |e: String| format!("{}: {e}", log.display());
        let mut f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(log)
            .map_err(|e| fail(e.to_string()))?;
        if !f.metadata().is_ok_and(|m| m.is_file()) {
            return Err(fail("not a regular file".into()));
        }
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).map_err(|e| fail(e.to_string()))?;
        let spare = bytes.len() % RECORD;
        if spare != 0 {
            eprintln!(
                "wtmp: {}: the last {spare} bytes aren't a whole record",
                log.display()
            );
        }
        let records: Vec<_> = bytes
            .as_chunks::<RECORD>()
            .0
            .iter()
            .map(Utmp::read)
            .collect();
        let n = import_records(&daemon, &records).map_err(fail)?;
        println!("{n} entries imported from {}", log.display());
    }
    Ok(ExitCode::SUCCESS)
}

fn import_records(daemon: &Daemon, records: &[Utmp]) -> Result<usize, String> {
    let mut boot = None;
    let mut open: HashMap<usize, i64> = HashMap::new();
    let mut n = 0;
    for (i, u) in records.iter().enumerate() {
        match u.kind {
            RUN_LVL | UT_BOOT if u.reboot_id && u.user == "reboot" => {
                boot = Some(daemon.login(BOOT_TIME, "reboot", u.time, "~", &u.host)?);
                n += 1;
            }
            RUN_LVL | UT_BOOT if u.reboot_id && u.user == "shutdown" => {
                if let Some(id) = boot.take() {
                    daemon.logout(id, u.time)?;
                }
            }
            UT_USER => {
                open.insert(
                    i,
                    daemon.login(USER_PROCESS, &u.user, u.time, &u.line, &u.host)?,
                );
                n += 1;
            }
            UT_DEAD => {
                // The login this ends: same process or terminal, since the last boot.
                let login = records[..i]
                    .iter()
                    .enumerate()
                    .rev()
                    .take_while(|(_, v)| v.kind != UT_BOOT)
                    .find(|(_, v)| {
                        v.kind == UT_USER && ((u.pid != 0 && v.pid == u.pid) || v.line == u.line)
                    });
                if let Some(id) = login.and_then(|(j, _)| open.get(&j)) {
                    daemon.logout(*id, u.time)?;
                }
            }
            _ => {}
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::{Arc, Mutex};

    /// A stand-in for wtmpdbd that records calls and numbers logins from 1.
    fn fake(name: &str, reply: fn(&str, usize) -> Value) -> (PathBuf, Arc<Mutex<Vec<String>>>) {
        let path = std::env::temp_dir().join(format!("wtmp-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut msg = Vec::new();
                BufReader::new(&stream).read_until(0, &mut msg).unwrap();
                msg.pop();
                let v: Value = serde_json::from_slice(&msg).unwrap();
                let method = v["method"]
                    .as_str()
                    .unwrap()
                    .rsplit('.')
                    .next()
                    .unwrap()
                    .to_owned();
                let mut log = log.lock().unwrap();
                log.push(format!("{method} {}", v["parameters"]));
                let logins = log.iter().filter(|l| l.starts_with("Login")).count();
                let mut out = reply(&method, logins).to_string().into_bytes();
                out.push(0);
                stream.write_all(&out).unwrap();
            }
        });
        (path, calls)
    }

    fn utmp(kind: i16, pid: i32, line: &str, user: &str, time: i64) -> Utmp {
        Utmp {
            kind,
            pid,
            line: line.into(),
            reboot_id: line == "~",
            user: user.into(),
            host: String::new(),
            time,
        }
    }

    #[test]
    fn importing() {
        let (socket, calls) = fake("import", |_, n| json!({"parameters": {"ID": n}}));
        let records = [
            utmp(UT_BOOT, 0, "~", "reboot", 1),
            utmp(UT_USER, 10, "tty1", "a", 2),
            utmp(UT_USER, 11, "tty2", "b", 3),
            utmp(UT_DEAD, 10, "tty1", "", 4),
            utmp(RUN_LVL, 0, "~", "shutdown", 5),
            utmp(UT_BOOT, 0, "~", "reboot", 6),
            utmp(UT_DEAD, 11, "tty2", "", 7), // logged in before the reboot
        ];
        assert_eq!(import_records(&Daemon { socket: &socket }, &records), Ok(4));
        let calls = calls.lock().unwrap();
        let logouts: Vec<_> = calls.iter().filter(|c| c.starts_with("Logout")).collect();
        assert_eq!(
            logouts,
            [
                r#"Logout {"ID":2,"LogoutTime":4}"#,
                r#"Logout {"ID":1,"LogoutTime":5}"#
            ]
        );
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn errors_from_the_daemon_are_passed_on() {
        let (socket, _) = fake(
            "error",
            |_, _| json!({"error": "org.openSUSE.wtmpdb.InternalError", "parameters": {"ErrorMsg": "disk full"}}),
        );
        let d = Daemon { socket: &socket };
        assert_eq!(d.logout(1, 2), Err("wtmpdbd: disk full".into()));
        std::fs::remove_file(socket).unwrap();
        let gone = Daemon {
            socket: Path::new("/nonexistent/socket"),
        };
        assert!(gone.logout(1, 2).unwrap_err().contains("never writes"));

        let (socket, _) = fake(
            "denied",
            |_, _| json!({"error": "org.varlink.service.PermissionDenied"}),
        );
        let d = Daemon { socket: &socket };
        assert!(d.logout(1, 2).unwrap_err().contains("sudo"));
        std::fs::remove_file(socket).unwrap();
    }

    #[test]
    fn only_the_system_database_changes() {
        assert!(system(&Some("/tmp/x.db".into())).is_err());
        assert!(system(&None).is_ok());
    }

    #[test]
    fn soft_reboots() {
        let (old, now) = (0, 60 * MIN);
        assert_eq!(boot_time(old, now, Some(0)), (old, false));
        assert_eq!(boot_time(old, now, Some(2)), (now, true));
        assert_eq!(boot_time(old, now, None), (now, true));
        assert_eq!(boot_time(old, MIN, None), (old, false));
    }

    #[test]
    fn utmp_layout() {
        let mut b = [0u8; RECORD];
        b[0] = 7;
        b[4] = 9;
        b[8..40].fill(b'x');
        b[44..46].copy_from_slice(b"me");
        b[340..344].copy_from_slice(&5i32.to_ne_bytes());
        b[344..348].copy_from_slice(&6i32.to_ne_bytes());
        let u = Utmp::read(&b);
        assert_eq!(
            (u.kind, u.pid, u.line.len(), u.user.as_str(), u.time),
            (7, 9, 32, "me", 5 * SEC + 6)
        );
    }
}
