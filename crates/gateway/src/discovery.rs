//! How Workshop finds the Gateway: the discovery file `gateway.json` (C-1.2,
//! C-1.3) and the instance lock `gateway.instance.lock` (C-3.3).
//!
//! The Gateway never takes `gateway.json.lock` (C-3.4): Workshop holds it
//! while it launches the Gateway.

use crate::startup::places::Places;
use serde::Serialize;
use std::fmt;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/// How many times renaming a new discovery file into place, or removing
/// it, is tried while Windows reports it as in use (a reader has it open).
const RENAME_TRIES: usize = 100;
/// The pause between those tries.
const RENAME_PAUSE: Duration = Duration::from_millis(10);

/// The Windows errors for a file in use: access denied and sharing
/// violation.
const IN_USE_ERRORS: [i32; 2] = [5, 32];

/// What the instance lock says about this launch.
#[derive(Debug)]
pub(crate) enum InstanceLock {
    /// This process holds the lock for as long as it keeps the file open.
    Held(File),
    /// Another process holds it (a normal answer, C-3.3).
    HeldElsewhere,
}

/// Takes the instance lock at `path` without waiting (C-3.3). The file is
/// created when missing and never truncated.
pub(crate) fn take_instance_lock(path: &Path) -> io::Result<InstanceLock> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(InstanceLock::Held(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(InstanceLock::HeldElsewhere),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// The contents of `gateway.json` (C-1.2), in the contract's field order.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Published {
    /// The port actually bound.
    pub(crate) port: u16,
    /// The bearer key.
    pub(crate) api_key: String,
    /// This process's id.
    pub(crate) pid: u32,
    /// The boot instant in Unix seconds.
    pub(crate) epoch: u64,
    /// The Gateway's version.
    pub(crate) version: String,
    /// The boot instant in RFC 3339.
    pub(crate) started_at: String,
}

impl fmt::Debug for Published {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Published")
            .field("port", &self.port)
            .field("api_key", &"<redacted>")
            .field("pid", &self.pid)
            .field("epoch", &self.epoch)
            .field("version", &self.version)
            .field("started_at", &self.started_at)
            .finish()
    }
}

/// Why the discovery file could not be written or removed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DiscoveryError {
    /// The boot instant cannot be written as Unix seconds and RFC 3339.
    #[error("the boot time cannot be written: {0}")]
    Time(String),
    /// A file operation failed.
    #[error("cannot {action} {}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// Where.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl Published {
    /// The file for a Gateway serving on `port` with `api_key`, as process
    /// `pid`, booted at `boot`.
    pub(crate) fn new(
        port: u16,
        api_key: &str,
        pid: u32,
        boot: SystemTime,
    ) -> Result<Self, DiscoveryError> {
        let epoch = boot
            .duration_since(UNIX_EPOCH)
            .map_err(|error| DiscoveryError::Time(error.to_string()))?
            .as_secs();
        let seconds =
            i64::try_from(epoch).map_err(|error| DiscoveryError::Time(error.to_string()))?;
        let started_at = time::OffsetDateTime::from_unix_timestamp(seconds)
            .map_err(|error| DiscoveryError::Time(error.to_string()))?
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|error| DiscoveryError::Time(error.to_string()))?;
        Ok(Self {
            port,
            api_key: api_key.to_owned(),
            pid,
            epoch,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            started_at,
        })
    }
}

/// Writes `gateway.json` so no reader ever sees half of it (C-1.3): a
/// uniquely named file beside it, synced, then renamed over it. A failed
/// write leaves the previous contents.
pub(crate) fn publish(places: &Places, published: &Published) -> Result<(), DiscoveryError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let temp = places.discovery_temp(published.pid, COUNTER.fetch_add(1, Ordering::Relaxed));
    let io_error = |action, path: &Path| {
        let path = path.to_path_buf();
        move |source| DiscoveryError::Io {
            action,
            path,
            source,
        }
    };
    let mut bytes = serde_json::to_vec(published).map_err(|error| DiscoveryError::Io {
        action: "write",
        path: temp.clone(),
        source: io::Error::other(error),
    })?;
    bytes.push(b'\n');
    let written = write_new(&temp, &bytes).map_err(io_error("write", &temp));
    let renamed = written.and_then(|()| {
        rename_retrying(&temp, &places.discovery_file)
            .map_err(io_error("replace", &places.discovery_file))
    });
    if renamed.is_err() {
        let _ = fs::remove_file(&temp);
    }
    renamed
}

/// Writes `bytes` at `path` through [`write_replacing`], with a new file
/// beside it named after `path`, this process and a counter
/// (`<name>.<pid>-<n>.tmp`), so a stop half-way leaves the file as it was.
/// The download record and mark and the llama.cpp install record are saved
/// here (milestone 8.1); `gateway.json` through [`write_replacing`]; the
/// first-run settings file is written whole, then linked into place only
/// if no file is there.
pub(crate) fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    write_replacing(path, Path::new(&temp), bytes)
}

/// Writes `bytes` so no reader ever sees half of them, as `gateway.json`
/// is written: into `temp`, a new file beside `target`, synced, then
/// renamed over `target`, retrying while Windows says `target` is in use.
/// On failure `temp` is removed and `target` keeps what it held (the
/// download record and mark, WHAT-TO-STEAL-CHECK.md item 2).
pub(crate) fn write_replacing(target: &Path, temp: &Path, bytes: &[u8]) -> io::Result<()> {
    let written = write_new(temp, bytes).and_then(|()| rename_retrying(temp, target));
    if written.is_err() {
        let _ = fs::remove_file(temp);
    }
    written
}

/// Creates `path` (owner-only on Unix), writes `bytes` and syncs. A file
/// left there by a killed earlier process with the same id is removed
/// first, so it never blocks publishing and never keeps its own
/// permissions.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Renames `from` over `to`, retrying while Windows says `to` is in use.
fn rename_retrying(from: &Path, to: &Path) -> io::Result<()> {
    retrying(|| fs::rename(from, to))
}

/// Runs `step`, again while Windows says a file it needs is in use (a
/// reader such as Workshop has it open), up to [`RENAME_TRIES`] times.
fn retrying(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match step() {
            Ok(()) => return Ok(()),
            Err(error)
                if tries < RENAME_TRIES
                    && error
                        .raw_os_error()
                        .is_some_and(|code| cfg!(windows) && IN_USE_ERRORS.contains(&code)) =>
            {
                tries += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
            Err(error) => return Err(error),
        }
    }
}

/// Removes `gateway.json` only if its `pid` is `pid`, so a replacement's
/// file is never removed (C-1.3). Says whether it was removed.
pub(crate) fn withdraw(places: &Places, pid: u32) -> Result<bool, DiscoveryError> {
    let path = &places.discovery_file;
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(DiscoveryError::Io {
                action: "read",
                path: path.clone(),
                source,
            });
        }
    };
    let owner = serde_json::from_slice::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| value.get("pid").and_then(serde_json::Value::as_u64));
    if owner != Some(u64::from(pid)) {
        return Ok(false);
    }
    match retrying(|| fs::remove_file(path)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(DiscoveryError::Io {
            action: "remove",
            path: path.clone(),
            source,
        }),
    }
}

use std::io::Read as _;

use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpStream;

/// How long connecting to the published port may take: short, since a
/// Gateway on this computer accepts at once, and a stale file's port must
/// not stretch the 25 ms poll.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(50);
/// How long the health answer may take (Workshop's per-attempt limit,
/// C-2.1).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
/// The most of the answer that is read: its status line is all that counts.
const READ_LIMIT: usize = 256;

/// Another Gateway, serving now, as its `gateway.json` names it.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Live {
    /// Its port.
    pub(crate) port: u16,
    /// Its key.
    pub(crate) api_key: String,
}

impl fmt::Debug for Live {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Live")
            .field("port", &self.port)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// The live Gateway `discovery_file` names, unless it is `own_pid`, or the
/// file is missing, unreadable, has no key, or names a Gateway that does
/// not answer `/health` with 200.
pub(crate) fn live_elsewhere(discovery_file: &Path, own_pid: u32) -> Option<Live> {
    let bytes = fs::read(discovery_file).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let pid = value.get("pid")?.as_u64()?;
    let port = u16::try_from(value.get("port")?.as_u64()?).ok()?;
    let api_key = value.get("api_key")?.as_str()?.to_owned();
    if pid == u64::from(own_pid) || port == 0 {
        return None;
    }
    healthy(port).then_some(Live { port, api_key })
}

/// Whether `GET /health` on `127.0.0.1:port`, sent as Workshop's probe
/// sends it (HTTP/1.0, C-2.2), answers 200.
fn healthy(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) else {
        return false;
    };
    if stream.set_read_timeout(Some(ANSWER_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(ANSWER_TIMEOUT)).is_err()
    {
        return false;
    }
    let request = format!("GET /health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = Vec::new();
    let mut chunk = [0u8; READ_LIMIT];
    while answer.len() < READ_LIMIT && !answer.contains(&b'\n') {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => answer.extend_from_slice(&chunk[..read]),
        }
    }
    let status_line = answer
        .split(|&byte| byte == b'\n')
        .next()
        .unwrap_or_default()
        .trim_ascii_end();
    let mut parts = status_line.split(|&byte| byte == b' ');
    parts
        .next()
        .is_some_and(|version| version.starts_with(b"HTTP/1."))
        && parts.next() == Some(b"200")
}

#[cfg(test)]
mod live_tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use super::healthy;

    /// A one-request server on a free port answering `answer`.
    fn answering(answer: &'static str) -> (u16, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = vec![0u8; 1024];
            let read = stream.read(&mut request).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        (port, server)
    }

    #[test]
    fn a_200_is_healthy_and_the_probe_is_workshops() {
        let (port, server) = answering("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        assert!(healthy(port));
        assert_eq!(
            server.join().unwrap(),
            format!("GET /health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n")
        );
    }

    #[test]
    fn other_answers_are_not_healthy() {
        for answer in [
            "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 2000 OK\r\n\r\n",
            "nonsense\r\n\r\n",
        ] {
            let (port, server) = answering(answer);
            assert!(!healthy(port), "{answer}");
            server.join().unwrap();
        }
    }
}

#[cfg(test)]
#[path = "discovery-tests.rs"]
mod tests;
