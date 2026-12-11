//! Checks the database reader against the real SQLite, through its command-line
//! program. Without `sqlite3` installed these tests pass without checking anything.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use wtmp::sqlite_ro::{Error, Row, parse, read_file};

const TABLE: &str = "CREATE TABLE wtmp(ID INTEGER PRIMARY KEY, Type INTEGER NOT NULL, \
    User TEXT NOT NULL, Login INTEGER NOT NULL, Logout INTEGER, TTY TEXT, RemoteHost TEXT, Service TEXT) STRICT;";

fn have_sqlite() -> bool {
    let ok = Command::new("sqlite3")
        .arg("-version")
        .stdout(Stdio::null())
        .status()
        .is_ok();
    if !ok {
        eprintln!("sqlite3 isn't installed; skipping");
    }
    ok
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("wtmp-db-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        Temp(dir)
    }
    fn db(&self) -> PathBuf {
        self.0.join("wtmp.db")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sql(db: &Path, script: &str) -> String {
    let out = Command::new("sqlite3")
        .arg("-bail")
        .arg(db)
        .arg(script)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// An interactive sqlite3, to hold locks open.
struct Session(Child);

impl Session {
    fn start(db: &Path, script: &str) -> Session {
        let mut c = Command::new("sqlite3")
            .arg(db)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = c.stdin.as_mut().unwrap();
        writeln!(stdin, "{script}\nSELECT 'ready';").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        let mut out = BufReader::new(c.stdout.as_mut().unwrap());
        while line.trim() != "ready" {
            line.clear();
            assert!(out.read_line(&mut line).unwrap() > 0, "sqlite3 stopped");
        }
        Session(c)
    }
    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

fn as_sqlite_prints(rows: &[Row]) -> String {
    let mut rows = rows.to_vec();
    rows.sort_by_key(|r| r.id);
    let opt = |s: &Option<String>| s.clone().unwrap_or("NULL".into());
    rows.iter()
        .map(|r| {
            let out = r.logout.map_or("NULL".into(), |t| t.to_string());
            format!(
                "{}|{}|{}|{}|{out}|{}|{}|{}\n",
                r.id,
                r.kind,
                r.user,
                r.login,
                opt(&r.tty),
                opt(&r.host),
                opt(&r.service)
            )
        })
        .collect()
}

fn agrees(db: &Path) -> usize {
    let want = sql(
        db,
        "SELECT ID,Type,User,Login,ifnull(Logout,'NULL'),ifnull(TTY,'NULL'),ifnull(RemoteHost,'NULL'),ifnull(Service,'NULL') FROM wtmp ORDER BY ID",
    );
    let rows = read_file(db).unwrap();
    assert!(as_sqlite_prints(&rows) == want, "differs from sqlite3");
    rows.len()
}

/// `n` rows with numbers of every size and text from short to very long.
fn fill(n: usize) -> String {
    format!(
        "WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM c WHERE i<{n}) \
         INSERT INTO wtmp(Type,User,Login,Logout,TTY,RemoteHost,Service) SELECT i%4, 'user'||(i%7), \
         CASE i%9 WHEN 0 THEN 0 WHEN 1 THEN 1 WHEN 2 THEN -i WHEN 3 THEN i*300 WHEN 4 THEN i*100000 WHEN 5 THEN i*5000000000 \
         WHEN 6 THEN 1765000000000000+i WHEN 7 THEN 9223372036854775807 ELSE -9223372036854775807-1 END, \
         CASE WHEN i%3=0 THEN NULL ELSE i*i END, 'pts/'||i, \
         CASE WHEN i%50=0 THEN printf('%.*c', i*13 % 9000, 'h') WHEN i%5=0 THEN NULL ELSE '' END, 'sérvice→' FROM c;"
    )
}

#[test]
fn ordinary_databases() {
    if !have_sqlite() {
        return;
    }
    for page in [512, 1024, 4096, 65536] {
        let t = Temp::new(&format!("page{page}"));
        sql(
            &t.db(),
            &format!("PRAGMA page_size={page}; {TABLE} {}", fill(5000)),
        );
        assert_eq!(agrees(&t.db()), 5000);
        sql(
            &t.db(),
            "DELETE FROM wtmp WHERE ID%3=0 OR ID BETWEEN 1000 AND 2500; INSERT INTO wtmp(Type,User,Login) VALUES(3,'new',1)",
        );
        agrees(&t.db());
        sql(&t.db(), "DELETE FROM wtmp");
        assert_eq!(agrees(&t.db()), 0);
    }
}

#[test]
fn other_layouts() {
    if !have_sqlite() {
        return;
    }
    // An index, other tables, reserved space, columns in another order and one added later.
    let t = Temp::new("layout");
    sql(
        &t.db(),
        "CREATE TABLE other(x); CREATE TABLE wtmp(Service TEXT, ID INTEGER PRIMARY KEY, User TEXT, Type INT DEFAULT (1+2), Login INT, Logout INT, TTY TEXT); \
         CREATE INDEX i ON wtmp(Login); INSERT INTO wtmp VALUES('sshd',7,'me',3,10,20,'t'); \
         ALTER TABLE wtmp ADD COLUMN RemoteHost TEXT; CREATE VIEW v AS SELECT 1;",
    );
    agrees(&t.db());
    let t = Temp::new("none");
    sql(&t.db(), "CREATE TABLE x(y)");
    assert!(
        read_file(&t.db())
            .unwrap_err()
            .to_string()
            .contains("no such table")
    );
}

#[test]
fn someone_else_writing() {
    if !have_sqlite() {
        return;
    }
    let t = Temp::new("writing");
    sql(&t.db(), &format!("{TABLE} {}", fill(50)));
    // A write that hasn't been committed is invisible, but not in the way.
    let s = Session::start(
        &t.db(),
        "BEGIN IMMEDIATE; INSERT INTO wtmp(Type,User,Login) VALUES(3,'half',1);",
    );
    let rows = read_file(&t.db()).unwrap();
    assert_eq!(rows.len(), 50);
    s.kill();
    // During the commit itself, we wait and then give up.
    let s = Session::start(&t.db(), "BEGIN EXCLUSIVE;");
    assert!(matches!(read_file(&t.db()), Err(Error::Busy(_))));
    s.kill();
    agrees(&t.db());
}

#[test]
fn an_interrupted_write_is_refused() {
    if !have_sqlite() {
        return;
    }
    let t = Temp::new("hot");
    sql(&t.db(), &format!("{TABLE} {}", fill(5000)));
    // A tiny cache forces half-finished changes into the file; then the writer dies.
    let s = Session::start(
        &t.db(),
        "PRAGMA cache_size=5; BEGIN; UPDATE wtmp SET User='corrupted', TTY='xxxxxxxxxxxxxxxxxxxxxxxx';",
    );
    s.kill();
    assert!(t.0.join("wtmp.db-journal").exists(), "the test's premise");
    assert!(matches!(read_file(&t.db()), Err(Error::Pending(..))));
    agrees(&t.db_after_repair());
}

impl Temp {
    fn db_after_repair(&self) -> PathBuf {
        sql(&self.db(), "SELECT count(*) FROM wtmp");
        self.db()
    }
}

#[test]
fn unmerged_wal_is_refused() {
    if !have_sqlite() {
        return;
    }
    let t = Temp::new("wal");
    sql(&t.db(), &format!("PRAGMA journal_mode=WAL; {TABLE}"));
    agrees(&t.db());
    let s = Session::start(
        &t.db(),
        "INSERT INTO wtmp(Type,User,Login) VALUES(3,'a',1);",
    );
    assert!(matches!(read_file(&t.db()), Err(Error::Pending(..))));
    s.kill();
}

#[test]
fn not_files() {
    let t = Temp::new("files");
    assert!(read_file(&t.db()).is_err());
    assert!(read_file(&t.0).is_err());
    std::os::unix::fs::symlink("/dev/zero", t.db()).unwrap();
    assert!(read_file(&t.db()).is_err(), "a link to a device isn't read");
}

/// Ubuntu links /var/lib/wtmpdb/wtmp.db to /var/log/wtmp.db.
#[test]
fn a_linked_database_is_followed() {
    if !have_sqlite() {
        return;
    }
    let t = Temp::new("link");
    fs::create_dir(t.0.join("log")).unwrap();
    fs::create_dir(t.0.join("lib")).unwrap();
    let real = t.0.join("log/wtmp.db");
    let link = t.0.join("lib/wtmp.db");
    std::os::unix::fs::symlink("../log/wtmp.db", &link).unwrap();
    sql(&real, &format!("{TABLE} {}", fill(5000)));
    assert_eq!(read_file(&link).unwrap().len(), agrees(&real));

    // SQLite keeps the journal beside the real file, not the link.
    let s = Session::start(
        &link,
        "PRAGMA cache_size=5; BEGIN; UPDATE wtmp SET User='corrupted', TTY='xxxxxxxxxxxxxxxxxxxxxxxx';",
    );
    s.kill();
    assert!(
        t.0.join("log/wtmp.db-journal").exists(),
        "the test's premise"
    );
    assert!(matches!(read_file(&link), Err(Error::Pending(..))));
}

/// Damaged files give an error or odd rows, but never a crash or a hang.
#[test]
fn damage() {
    if !have_sqlite() {
        return;
    }
    let t = Temp::new("damage");
    sql(
        &t.db(),
        &format!("PRAGMA page_size=512; {TABLE} {}", fill(400)),
    );
    let good = fs::read(t.db()).unwrap();
    let mut seed = 12345u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for _ in 0..3000 {
        let mut b = good.clone();
        for _ in 0..1 + random() % 8 {
            let i = random() % b.len();
            b[i] = random() as u8;
        }
        if random() % 4 == 0 {
            b.truncate(random() % b.len());
        }
        let _ = parse(&b);
    }
}
