//! A read-only reader for the one SQLite table wtmpdb uses.
//!
//! This is deliberately not a SQL engine. It takes the same shared lock SQLite
//! takes, copies the file into memory, releases the lock, and walks the table's
//! b-tree. Anything it cannot read faithfully (an interrupted write, pending WAL
//! data, a damaged page) is an error: wrong login records are worse than none.
//!
//! Format reference: <https://www.sqlite.org/fileformat2.html>

use std::collections::HashSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Error {
    Io(PathBuf, io::Error),
    Busy(PathBuf),
    /// Another program has to finish or recover a write first.
    Pending(PathBuf, &'static str),
    Format(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(p, e) => {
                write!(
                    f,
                    "Cannot open database ({}) read-only: {}",
                    p.display(),
                    io_text(e)
                )
            }
            Error::Busy(p) => write!(
                f,
                "{} is being written to; still locked after 5 seconds",
                p.display()
            ),
            Error::Pending(p, why) => write!(f, "{}: {why}", p.display()),
            Error::Format(m) => write!(f, "Not a readable wtmpdb database: {m}"),
        }
    }
}

impl std::error::Error for Error {}

fn io_text(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "no such file".into(),
        io::ErrorKind::PermissionDenied => "permission denied".into(),
        _ => e.to_string(),
    }
}

/// One row of the `wtmp` table. Times are microseconds since 1970.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub id: i64,
    pub kind: i64,
    pub user: String,
    pub login: i64,
    pub logout: Option<i64>,
    pub tty: Option<String>,
    pub host: Option<String>,
    pub service: Option<String>,
}

pub fn read_file(path: &Path) -> Result<Vec<Row>, Error> {
    // Distributions often link /var/lib/wtmpdb/wtmp.db to /var/log/wtmp.db.
    // SQLite follows the link and keeps its journal next to the real file,
    // so resolve it first and look for the journal there too.
    let real = std::fs::canonicalize(path).map_err(|e| Error::Io(path.to_owned(), e))?;
    parse(&load_locked(&real)?)
}

// ---- locking -------------------------------------------------------------

const PENDING_BYTE: i64 = 0x4000_0000;
const RESERVED_BYTE: i64 = PENDING_BYTE + 1;
const SHARED_FIRST: i64 = PENDING_BYTE + 2;
const SHARED_SIZE: i64 = 510;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Open-file-description locks conflict with SQLite's POSIX locks as usual, but
/// aren't silently dropped when some other descriptor for the file is closed.
fn ofd_lock(
    file: &File,
    cmd: libc::c_int,
    kind: libc::c_int,
    start: i64,
    len: i64,
) -> io::Result<libc::flock> {
    // SAFETY: an all-zero flock is valid, and l_pid must be 0 for OFD locks.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = kind as _;
    lock.l_whence = libc::SEEK_SET as _;
    lock.l_start = start as _;
    lock.l_len = len as _;
    // SAFETY: the descriptor is open for the whole call and `lock` outlives it.
    if unsafe { libc::fcntl(file.as_raw_fd(), cmd, &mut lock) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(lock)
}

fn set_lock(file: &File, kind: libc::c_int, start: i64, len: i64) -> io::Result<()> {
    ofd_lock(file, libc::F_OFD_SETLK, kind, start, len).map(drop)
}

/// SQLite's SHARED lock: briefly hold PENDING so that a waiting writer isn't starved.
fn lock_shared(file: &File) -> io::Result<()> {
    set_lock(file, libc::F_RDLCK as _, PENDING_BYTE, 1)?;
    let got = set_lock(file, libc::F_RDLCK as _, SHARED_FIRST, SHARED_SIZE);
    set_lock(file, libc::F_UNLCK as _, PENDING_BYTE, 1)?;
    got
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = path.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

fn load_locked(path: &Path) -> Result<Vec<u8>, Error> {
    let io_err = |e| Error::Io(path.to_owned(), e);
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(io_err)?;
    if !file.metadata().map_err(io_err)?.is_file() {
        return Err(io_err(io::Error::other("not a regular file")));
    }

    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        match lock_shared(&file) {
            Ok(()) => break,
            Err(e) if matches!(e.raw_os_error(), Some(libc::EAGAIN | libc::EACCES)) => {
                if Instant::now() >= deadline {
                    return Err(Error::Busy(path.to_owned()));
                }
                sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(io_err(e)),
        }
    }

    // A journal without a live writer means a write was interrupted, and the file
    // holds half of it. SQLite repairs that on its next open; we only read.
    let reserved = ofd_lock(
        &file,
        libc::F_OFD_GETLK,
        libc::F_WRLCK as _,
        RESERVED_BYTE,
        1,
    )
    .map_err(io_err)?;
    if reserved.l_type == libc::F_UNLCK as libc::c_short && journal_is_hot(path) {
        return Err(Error::Pending(
            path.to_owned(),
            "a write was interrupted and needs repair; the next login or boot record repairs it",
        ));
    }

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(io_err)?;

    let wal_mode = bytes.get(18..20).is_some_and(|v| v.contains(&2));
    if wal_mode && std::fs::metadata(sibling(path, "-wal")).is_ok_and(|m| m.len() > 0) {
        return Err(Error::Pending(
            path.to_owned(),
            "has unmerged changes in its -wal file, which this tool doesn't read",
        ));
    }
    Ok(bytes)
}

fn journal_is_hot(path: &Path) -> bool {
    let mut first = [0u8; 1];
    match File::open(sibling(path, "-journal")) {
        Ok(mut f) => f.read_exact(&mut first).is_ok() && first[0] != 0,
        Err(e) => e.kind() != io::ErrorKind::NotFound,
    }
}

// ---- file format ---------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Null,
    Int(i64),
    Real,
    Blob,
    Text(String),
}

impl Value {
    fn int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn text(self) -> Option<String> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }
}

type Res<T> = Result<T, Error>;

fn bad<T>(m: impl Into<String>) -> Res<T> {
    Err(Error::Format(m.into()))
}

fn be(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b))
}

fn slice(b: &[u8], at: usize, len: usize) -> Res<&[u8]> {
    match at.checked_add(len).and_then(|end| b.get(at..end)) {
        Some(s) => Ok(s),
        None => bad("a page is truncated"),
    }
}

fn varint(b: &[u8], at: &mut usize) -> Res<u64> {
    let mut n = 0u64;
    for i in 0..9 {
        let byte = slice(b, *at, 1)?[0];
        *at += 1;
        if i == 8 {
            return Ok(n << 8 | u64::from(byte));
        }
        n = n << 7 | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            break;
        }
    }
    Ok(n)
}

struct Db<'a> {
    data: &'a [u8],
    page_size: usize,
    usable: usize,
}

pub fn parse(data: &[u8]) -> Res<Vec<Row>> {
    if data.is_empty() {
        return Ok(Vec::new()); // a freshly created, never written database
    }
    if data.len() < 512 || !data.starts_with(b"SQLite format 3\0") {
        return bad("not a SQLite file");
    }
    let page_size = match be(&data[16..18]) as usize {
        1 => 65536,
        n if n >= 512 && n.is_power_of_two() => n,
        n => return bad(format!("invalid page size {n}")),
    };
    let usable = page_size - data[20] as usize;
    if usable < 480 {
        return bad("invalid reserved space");
    }
    if data[19] > 2 {
        return bad("made by a newer SQLite version");
    }
    if !matches!(be(&data[56..60]), 0 | 1) {
        return bad("text is not UTF-8");
    }
    let db = Db {
        data,
        page_size,
        usable,
    };

    let mut table = None;
    db.walk(1, &mut |_, v| {
        let mut v = v.into_iter();
        let mut next = || v.next().unwrap_or(Value::Null);
        let (kind, name, _, root, sql) = (next(), next(), next(), next(), next());
        if kind.text().as_deref() == Some("table")
            && name.text().is_some_and(|n| n.eq_ignore_ascii_case("wtmp"))
        {
            table = Some((root.int().unwrap_or(0), sql.text().unwrap_or_default()));
        }
        Ok(())
    })?;
    let Some((root, sql)) = table else {
        return bad("no such table: wtmp");
    };
    let cols = column_names(&sql);
    let find = |n: &str| cols.iter().position(|c| c.eq_ignore_ascii_case(n));
    let need = |n: &str| match find(n) {
        Some(i) => Ok(i),
        None => bad(format!("the wtmp table has no {n} column")),
    };
    let (kind, user, login, logout) =
        (need("Type")?, need("User")?, need("Login")?, find("Logout"));
    let (tty, host, service) = (find("TTY"), find("RemoteHost"), find("Service"));

    let mut rows = Vec::new();
    let root = u32::try_from(root).or_else(|_| bad("invalid table location"))?;
    db.walk(root, &mut |id, mut v| {
        let mut take = |i: Option<usize>| match i.and_then(|i| v.get_mut(i)) {
            Some(x) => std::mem::replace(x, Value::Null),
            None => Value::Null,
        };
        rows.push(Row {
            id,
            kind: take(Some(kind)).int().unwrap_or(0),
            user: take(Some(user)).text().unwrap_or_default(),
            login: take(Some(login)).int().unwrap_or(0),
            logout: take(logout).int(),
            tty: take(tty).text(),
            host: take(host).text(),
            service: take(service).text(),
        });
        Ok(())
    })?;
    Ok(rows)
}

/// Column names, in order, from a CREATE TABLE statement.
fn column_names(sql: &str) -> Vec<String> {
    let body = match (sql.find('('), sql.rfind(')')) {
        (Some(a), Some(b)) if a < b => &sql[a + 1..b],
        _ => return Vec::new(),
    };
    let mut depth = 0;
    body.split(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        c == ',' && depth == 0
    })
    .filter_map(|col| col.split_whitespace().next())
    .map(|n| n.trim_matches(['"', '`', '[', ']', '\'']).to_owned())
    .collect()
}

impl Db<'_> {
    fn page(&self, n: u32) -> Res<&[u8]> {
        let start = (n as usize)
            .checked_sub(1)
            .and_then(|n| n.checked_mul(self.page_size));
        match start.and_then(|s| self.data.get(s..s + self.page_size)) {
            Some(p) => Ok(p),
            None => bad(format!("page {n} is missing")),
        }
    }

    /// Calls `f(rowid, values)` for every row of the table rooted at `root`.
    fn walk(&self, root: u32, f: &mut dyn FnMut(i64, Vec<Value>) -> Res<()>) -> Res<()> {
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                return bad(format!("page {n} is linked twice"));
            }
            let page = self.page(n)?;
            let head = if n == 1 { 100 } else { 0 };
            let cells = be(slice(page, head + 3, 2)?) as usize;
            match page[head] {
                0x0d => {
                    for i in 0..cells {
                        let at = be(slice(page, head + 8 + 2 * i, 2)?) as usize;
                        let (id, record) = self.leaf_cell(page, at)?;
                        f(id, values(&record)?)?;
                    }
                }
                0x05 => {
                    stack.push(be(slice(page, head + 8, 4)?) as u32);
                    for i in (0..cells).rev() {
                        let at = be(slice(page, head + 12 + 2 * i, 2)?) as usize;
                        stack.push(be(slice(page, at, 4)?) as u32);
                    }
                }
                t => return bad(format!("page {n} has unexpected type {t:#04x}")),
            }
        }
        Ok(())
    }

    fn leaf_cell(&self, page: &[u8], mut at: usize) -> Res<(i64, Vec<u8>)> {
        let size = varint(page, &mut at)? as usize;
        let id = varint(page, &mut at)? as i64;
        if size > self.data.len() {
            return bad("a record is larger than the file");
        }
        let (u, max) = (self.usable, self.usable - 35);
        let local = if size <= max {
            size
        } else {
            let min = (u - 12) * 32 / 255 - 23;
            let k = min + (size - min) % (u - 4);
            if k <= max { k } else { min }
        };
        let mut record = slice(page, at, local)?.to_vec();
        if local < size {
            let mut next = be(slice(page, at + local, 4)?) as u32;
            // Each page adds at least one byte, so a cycle still ends at `size`.
            while record.len() < size {
                let p = self.page(next)?;
                let n = (size - record.len()).min(u - 4);
                record.extend_from_slice(slice(p, 4, n)?);
                next = be(&p[..4]) as u32;
            }
        }
        Ok((id, record))
    }
}

fn values(record: &[u8]) -> Res<Vec<Value>> {
    let mut at = 0;
    let mut body = varint(record, &mut at)? as usize;
    let head = slice(record, 0, body)?;
    let mut out = Vec::new();
    while at < head.len() {
        let t = varint(head, &mut at)?;
        let len = match t {
            0 | 8 | 9 => 0,
            1..=4 => t as usize,
            5 => 6,
            6 | 7 => 8,
            10 | 11 => return bad("a record uses a reserved type"),
            n => ((n - 12) / 2) as usize,
        };
        let raw = slice(record, body, len)?;
        body += len;
        out.push(match t {
            0 => Value::Null,
            1..=6 => {
                let unused = 64 - 8 * len as u32;
                Value::Int((be(raw) << unused) as i64 >> unused)
            }
            7 => Value::Real,
            8 => Value::Int(0),
            9 => Value::Int(1),
            n if n % 2 == 0 => Value::Blob,
            _ => Value::Text(String::from_utf8_lossy(raw).into_owned()),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints() {
        let mut at = 0;
        assert_eq!(varint(&[0x7f], &mut at).unwrap(), 127);
        at = 0;
        assert_eq!(varint(&[0x81, 0x00], &mut at).unwrap(), 128);
        at = 0;
        assert_eq!(varint(&[0xff; 9], &mut at).unwrap(), u64::MAX);
        at = 0;
        assert!(varint(&[0x80], &mut at).is_err());
    }

    #[test]
    fn integers_are_sign_extended() {
        // header: 3 bytes long, a 1-byte int and a 6-byte int
        let r = [3, 1, 5, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe];
        assert_eq!(values(&r).unwrap(), [Value::Int(-1), Value::Int(-2)]);
    }

    #[test]
    fn columns() {
        let sql = "CREATE TABLE wtmp(ID INTEGER PRIMARY KEY, Type INTEGER NOT NULL, \"User\" TEXT) STRICT";
        assert_eq!(column_names(sql), ["ID", "Type", "User"]);
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"").unwrap().is_empty());
        assert!(parse(b"hello").is_err());
        assert!(parse(&[0; 4096]).is_err());
    }
}
