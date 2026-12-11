//! Where login records come from: the wtmpdbd daemon, or the database file.

use crate::sqlite_ro::{self, Row};
use crate::varlink;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DEFAULT_PATH: &str = "/var/lib/wtmpdb/wtmp.db";
pub const BOOT_TIME: i64 = 1;
pub const USER_PROCESS: i64 = 3;

#[derive(Debug, Clone, Default)]
pub struct Source {
    /// `None` is the system database; "varlink" forces the daemon, as in wtmpdb.
    pub file: Option<String>,
    pub archives: bool,
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub rows: Vec<Row>,
    /// Things the user should know, such as an archive that couldn't be read.
    pub notes: Vec<String>,
}

pub fn load(source: &Source) -> Result<Loaded, String> {
    let mut notes = Vec::new();
    let mut rows = match source.file.as_deref() {
        None | Some("varlink") => match from_daemon(Path::new(varlink::WTMPDBD)) {
            Ok(rows) => rows,
            Err(e) if source.file.is_none() && e.not_running() => {
                from_file(Path::new(DEFAULT_PATH))?
            }
            Err(e) => return Err(format!("wtmpdbd: {e}")),
        },
        Some(path) => from_file(Path::new(path))?,
    };
    if source.archives && source.file.as_deref() != Some("varlink") {
        let path = Path::new(source.file.as_deref().unwrap_or(DEFAULT_PATH));
        for archive in archives(path) {
            match sqlite_ro::read_file(&archive) {
                Ok(more) => rows.extend(more),
                Err(e) => notes.push(e.to_string()),
            }
        }
        let mut seen = HashSet::new();
        rows.retain(|r| seen.insert((r.kind, r.login, r.user.clone(), r.tty.clone())));
    }
    sort(&mut rows);
    Ok(Loaded { rows, notes })
}

/// Newest first; with equal login times, open entries come first.
fn sort(rows: &mut [Row]) {
    rows.sort_by(|a, b| b.login.cmp(&a.login).then(a.logout.cmp(&b.logout)));
}

fn from_file(path: &Path) -> Result<Vec<Row>, String> {
    sqlite_ro::read_file(path).map_err(|e| e.to_string())
}

pub fn from_daemon(socket: &Path) -> Result<Vec<Row>, varlink::Error> {
    let reply = varlink::call(socket, "org.openSUSE.wtmpdb.ReadAll", json!({}))?;
    let data = match reply.get("Data") {
        Some(Value::Array(a)) => a.as_slice(),
        None | Some(Value::Null) => &[],
        _ => return Err(varlink::Error::Protocol("'Data' is not a list".into())),
    };
    data.iter()
        .map(|e| {
            let int = |k| e.get(k).and_then(Value::as_i64);
            let text = |k| e.get(k).and_then(Value::as_str).map(str::to_owned);
            let some = |k| text(k).filter(|s| !s.is_empty());
            match (int("ID"), text("User")) {
                (Some(id), Some(user)) => Ok(Row {
                    id,
                    kind: int("Type").unwrap_or(-1),
                    user,
                    login: int("Login").unwrap_or(0),
                    logout: int("Logout").filter(|t| *t > 0),
                    tty: text("TTY"),
                    host: some("RemoteHost"),
                    service: some("Service"),
                }),
                _ => Err(varlink::Error::Protocol(
                    "an entry has no ID or user".into(),
                )),
            }
        })
        .collect()
}

/// Files `wtmpdb rotate` left next to the database: wtmp_20260131.db, wtmp_20260131_1.db.
/// Rotated files sit next to the database; when it is a link, look beside
/// both the link and the file it points to.
fn archives(path: &Path) -> Vec<PathBuf> {
    let mut found = archives_beside(path);
    if let Ok(real) = std::fs::canonicalize(path) {
        found.extend(archives_beside(&real));
    }
    let mut seen = HashSet::new();
    found.retain(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    found
}

fn archives_beside(path: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let Ok(list) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = list
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| is_archive(n, stem))
        })
        .collect();
    found.sort();
    found
}

fn is_archive(name: &str, stem: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some(rest) = name
        .strip_prefix(stem)
        .and_then(|r| r.strip_prefix('_'))
        .and_then(|r| r.strip_suffix(".db"))
    else {
        return false;
    };
    let (day, n) = rest.split_once('_').unwrap_or((rest, "0"));
    day.len() == 8 && digits(day) && digits(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_names() {
        assert!(is_archive("wtmp_20260131.db", "wtmp"));
        assert!(is_archive("wtmp_20260131_2.db", "wtmp"));
        for no in [
            "wtmp.db",
            "wtmp_old.db",
            "wtmp_2026.db",
            "wtmp_20260131.db-journal",
        ] {
            assert!(!is_archive(no, "wtmp"), "{no}");
        }
    }

    #[test]
    fn entries_from_the_daemon() {
        use std::io::{BufRead, BufReader, Write};
        let path = std::env::temp_dir().join(format!("wtmp-test-{}-readall", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut msg = Vec::new();
            BufReader::new(&s).read_until(0, &mut msg).unwrap();
            let reply = json!({"parameters": {"Data": [
                {"ID": 1, "Type": 3, "User": "a", "Login": 5, "Logout": 0, "TTY": "t", "RemoteHost": ""},
                {"ID": 2, "Type": 1, "User": "reboot", "Login": 1, "Logout": 9, "TTY": "~", "Service": null},
            ]}});
            s.write_all(format!("{reply}\0").as_bytes()).unwrap();
            String::from_utf8(msg).unwrap()
        });
        let rows = from_daemon(&path).unwrap();
        assert!(t.join().unwrap().contains("org.openSUSE.wtmpdb.ReadAll"));
        std::fs::remove_file(&path).unwrap();
        assert_eq!((rows[0].logout, &rows[0].host), (None, &None));
        assert_eq!((rows[1].logout, rows[1].kind), (Some(9), 1));
        assert!(from_daemon(&path).unwrap_err().not_running());
    }
}
