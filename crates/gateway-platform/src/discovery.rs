//! How Workshop finds the Gateway: the discovery file `gateway.json` (C-1.2,
//! C-1.3) and the instance lock `gateway.instance.lock` (C-3.3).
//!
//! The Gateway never takes `gateway.json.lock` (C-3.4): Workshop holds it
//! while it launches the Gateway.

use crate::atomic_write::{retrying_in_use, save_io};
use crate::error::PlatformError;
use serde::Serialize;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long connecting to the published port may take: short, since a
/// Gateway on this computer accepts at once, and a stale file's port must
/// not stretch the 25 ms poll.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(50);
/// How long the health answer may take (Workshop's per-attempt limit,
/// C-2.1).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
/// The most of the answer that is read: its status line is all that counts.
const READ_LIMIT: usize = 256;

/// Held instance lock guard; dropping it closes the file and releases the OS
/// file lock (C-3.3).
#[derive(Debug)]
pub struct InstanceGuard(#[expect(dead_code, reason = "held open for the lock's lifetime")] File);

/// What the instance lock says about this launch.
#[derive(Debug)]
pub enum InstanceLock {
    /// This process holds the lock for as long as it keeps the guard alive.
    Held(InstanceGuard),
    /// Another process holds it (a normal answer, C-3.3).
    HeldElsewhere,
}

/// Takes the instance lock at `path` without waiting (C-3.3). The file is
/// created when missing and never truncated.
///
/// # Errors
/// Returns [`PlatformError::Io`] if `path` cannot be opened or the OS lock
/// call fails.
pub fn take_instance_lock(path: &Path) -> Result<InstanceLock, PlatformError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(InstanceLock::Held(InstanceGuard(file))),
        Err(fs::TryLockError::WouldBlock) => Ok(InstanceLock::HeldElsewhere),
        Err(fs::TryLockError::Error(error)) => Err(PlatformError::from(error)),
    }
}

/// The contents of `gateway.json` (C-1.2), in the contract's field order,
/// keeping `epoch` and `started_at` consistent and redacting `api_key` in
/// [`fmt::Debug`].
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Published {
    /// The port actually bound.
    port: u16,
    /// The bearer key.
    api_key: String,
    /// This process's id.
    pid: u32,
    /// The boot instant in Unix seconds.
    epoch: u64,
    /// The Gateway's version.
    version: String,
    /// The boot instant in RFC 3339.
    started_at: String,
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

impl Published {
    /// The file for a Gateway serving on `port` with `api_key`, as process
    /// `pid`, booted at `boot`, reporting `version`.
    ///
    /// # Errors
    /// Returns a `BootTime*` [`PlatformError`] variant if `boot` precedes the
    /// Unix epoch or cannot be formatted as RFC 3339.
    pub fn new(
        port: u16,
        api_key: &str,
        pid: u32,
        boot: SystemTime,
        version: &str,
    ) -> Result<Self, PlatformError> {
        let epoch = boot
            .duration_since(UNIX_EPOCH)
            .map_err(PlatformError::BootTimeBeforeEpoch)?
            .as_secs();
        let seconds = i64::try_from(epoch).map_err(PlatformError::BootTimeOutOfRange)?;
        let started_at = time::OffsetDateTime::from_unix_timestamp(seconds)
            .map_err(PlatformError::BootTimeRange)?
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(PlatformError::BootTimeFormat)?;
        Ok(Self {
            port,
            api_key: api_key.to_owned(),
            pid,
            epoch,
            version: version.to_owned(),
            started_at,
        })
    }

    /// Returns a copy with `port` updated.
    #[must_use]
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Returns a copy with `api_key` updated.
    #[must_use]
    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = api_key.into();
        self
    }

    /// The port actually bound.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The bearer key.
    #[must_use]
    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    /// This process's id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The boot instant in Unix seconds.
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The Gateway's version.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The boot instant in RFC 3339.
    #[must_use]
    pub fn started_at(&self) -> &str {
        &self.started_at
    }
}

/// Writes `gateway.json` so no reader ever sees half of it (C-1.3): a
/// uniquely named file beside it, synced, then renamed over it, retrying
/// while Windows reports it in use. A failed write leaves the previous
/// contents.
///
/// # Errors
/// Returns [`PlatformError::FileIo`] if writing or replacing `discovery_file`
/// fails.
pub fn publish(discovery_file: &Path, published: &Published) -> Result<(), PlatformError> {
    let mut bytes = serde_json::to_vec(published).map_err(|error| PlatformError::FileIo {
        action: "write",
        path: discovery_file.to_path_buf(),
        source: io::Error::other(error),
    })?;
    bytes.push(b'\n');
    save_io(discovery_file, &bytes).map_err(|source| PlatformError::FileIo {
        action: "replace",
        path: discovery_file.to_path_buf(),
        source,
    })
}

/// Removes `gateway.json` only if its `pid` is `pid`, so a replacement's
/// file is never removed (C-1.3). Says whether it was removed.
///
/// # Errors
/// Returns [`PlatformError::FileIo`] if reading or removing `discovery_file`
/// fails for reasons other than `NotFound`.
pub fn withdraw(discovery_file: &Path, pid: u32) -> Result<bool, PlatformError> {
    let text = match fs::read(discovery_file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(PlatformError::FileIo {
                action: "read",
                path: discovery_file.to_path_buf(),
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
    match retrying_in_use(|| fs::remove_file(discovery_file)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(PlatformError::FileIo {
            action: "remove",
            path: discovery_file.to_path_buf(),
            source,
        }),
    }
}

/// Another Gateway, serving now, as its `gateway.json` names it, with
/// `api_key` redacted in [`fmt::Debug`].
#[derive(Clone, PartialEq, Eq)]
pub struct Live {
    /// Its port.
    port: u16,
    /// Its key.
    api_key: String,
}

impl Live {
    /// Constructs a [`Live`] endpoint record.
    pub fn new(port: u16, api_key: impl Into<String>) -> Self {
        Self {
            port,
            api_key: api_key.into(),
        }
    }

    /// Its port.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Its key.
    #[must_use]
    pub fn api_key(&self) -> &str {
        &self.api_key
    }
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
#[must_use]
pub fn live_elsewhere(discovery_file: &Path, own_pid: u32) -> Option<Live> {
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
#[path = "discovery-tests.rs"]
mod tests;
