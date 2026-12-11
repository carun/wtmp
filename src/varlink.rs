//! A minimal varlink client: NUL-terminated JSON over a Unix socket.

use serde_json::{Map, Value, json};
use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub const WTMPDBD: &str = "/run/wtmpdb/socket";

/// wtmpdbd's socket. `WTMP_SOCKET` names another, to try wtmp against a
/// private wtmpdbd without touching the system's records.
pub fn socket() -> &'static Path {
    static SOCKET: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    SOCKET.get_or_init(|| {
        std::env::var_os("WTMP_SOCKET")
            .filter(|s| !s.is_empty())
            .map_or_else(|| WTMPDBD.into(), Into::into)
    })
}
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The service answered with an error.
    Service {
        id: String,
        message: Option<String>,
    },
    Protocol(String),
}

impl Error {
    /// Nothing usable is listening, so reading the file directly is right. These
    /// are the same cases libwtmpdb falls back on.
    pub fn not_running(&self) -> bool {
        matches!(self, Error::Io(e) if matches!(
            e.raw_os_error(),
            Some(libc::ECONNREFUSED | libc::ENOENT | libc::ECONNRESET | libc::EACCES)
        ))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Service { id, message } => f.write_str(message.as_deref().unwrap_or(id)),
            Error::Protocol(m) => write!(f, "unexpected reply: {m}"),
        }
    }
}

impl Error {
    /// Whether the service answered with this error.
    pub fn is(&self, name: &str) -> bool {
        matches!(self, Error::Service { id, .. } if id == name)
    }
}

impl std::error::Error for Error {}

pub fn call(socket: &Path, method: &str, parameters: Value) -> Result<Map<String, Value>, Error> {
    let mut stream = UnixStream::connect(socket).map_err(Error::Io)?;
    stream.set_read_timeout(Some(TIMEOUT)).map_err(Error::Io)?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(Error::Io)?;
    let mut msg = json!({"method": method, "parameters": parameters})
        .to_string()
        .into_bytes();
    msg.push(0);
    stream.write_all(&msg).map_err(Error::Io)?;

    let mut reply = Vec::new();
    BufReader::new(stream)
        .read_until(0, &mut reply)
        .map_err(Error::Io)?;
    if reply.pop() != Some(0) {
        return Err(Error::Protocol("the connection was closed early".into()));
    }
    let mut reply: Map<String, Value> =
        serde_json::from_slice(&reply).map_err(|e| Error::Protocol(e.to_string()))?;
    let params = match reply.remove("parameters") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    match reply.remove("error") {
        Some(Value::String(id)) if !id.is_empty() => Err(Error::Service {
            id,
            message: params
                .get("ErrorMsg")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }),
        _ => Ok(params),
    }
}
