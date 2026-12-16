//! Reading the discovery file `gateway.json` the way a reader does,
//! and waiting for it to go live.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::http::request;
use crate::{GatewayCommand, HarnessError, RunningGateway, TestHome};

/// How often the discovery file is looked at while waiting (Workshop's
/// poll, C-3.4).
const POLL: Duration = Duration::from_millis(25);

/// The six fields of `gateway.json`, with the file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    /// The port.
    pub port: u16,
    /// The bearer key.
    pub api_key: String,
    /// The serving process's id.
    pub pid: u32,
    /// The boot instant in Unix seconds.
    pub epoch: u64,
    /// The version.
    pub version: String,
    /// The boot instant in RFC 3339.
    pub started_at: String,
    /// The file's bytes.
    pub bytes: Vec<u8>,
}

impl Discovery {
    /// Reads `bytes` with the contract's types: `None` when they do
    /// not hold the six fields with the right types.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let number = |name| value.get(name)?.as_u64();
        let text = |name| Some(value.get(name)?.as_str()?.to_owned());
        Some(Self {
            port: u16::try_from(number("port")?).ok()?,
            api_key: text("api_key")?,
            pid: u32::try_from(number("pid")?).ok()?,
            epoch: number("epoch")?,
            version: text("version")?,
            started_at: text("started_at")?,
            bytes: bytes.to_vec(),
        })
    }

    /// The `Authorization` header with this file's key.
    #[must_use]
    pub fn bearer(&self) -> String {
        format!("Authorization: Bearer {}", self.api_key)
    }
}

/// `<home>/.runvil/run`, the run folder.
#[must_use]
pub fn run_dir(home: &TestHome) -> PathBuf {
    home.home().join(".runvil").join("run")
}

/// `<home>/.runvil/run/gateway.json`.
#[must_use]
pub fn discovery_path(home: &TestHome) -> PathBuf {
    run_dir(home).join("gateway.json")
}

/// `<home>/.runvil/logs/gateway.log`.
#[must_use]
pub fn log_path(home: &TestHome) -> PathBuf {
    home.home().join(".runvil").join("logs").join("gateway.log")
}

/// `<home>/.runvil/gateway.toml`, the default settings file.
#[must_use]
pub fn settings_path(home: &TestHome) -> PathBuf {
    home.home().join(".runvil").join("gateway.toml")
}

/// How long a launch may take to publish a live `gateway.json`: Workshop's
/// limit.
pub const LIVE_TIMEOUT: Duration = Duration::from_secs(30);

/// Starts `command`'s Gateway in `home` and waits until it is live.
///
/// # Errors
///
/// As [`GatewayCommand::spawn`] and [`wait_until_live`].
pub fn start_live(
    home: &TestHome,
    command: GatewayCommand<'_>,
) -> Result<(RunningGateway, Discovery), HarnessError> {
    let mut gateway = command.spawn()?;
    match wait_until_live(home, &mut gateway, LIVE_TIMEOUT) {
        Ok(found) => Ok((gateway, found)),
        Err(error) => {
            let output = gateway.kill()?;
            Err(HarnessError::NotLive(format!(
                "{error}; it printed:\n{}{}",
                output.stdout, output.stderr
            )))
        }
    }
}

/// Waits until `gateway.json` names `gateway`'s process and `/health`
/// answers 200 on its port, polling every 25 ms.
///
/// # Errors
///
/// When the Gateway exits first, or `timeout` passes.
pub fn wait_until_live(
    home: &TestHome,
    gateway: &mut RunningGateway,
    timeout: Duration,
) -> Result<Discovery, HarnessError> {
    let path = discovery_path(home);
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(found) = fs::read(&path)
            .ok()
            .and_then(|bytes| Discovery::parse(&bytes))
            && found.pid == gateway.id()
            && request(found.port, "GET", "/health", &[]).is_ok_and(|answer| answer.status == 200)
        {
            return Ok(found);
        }
        if !gateway.is_running() {
            return Err(HarnessError::NotLive(
                "the Gateway exited before its gateway.json was live".to_owned(),
            ));
        }
        if Instant::now() >= deadline {
            return Err(HarnessError::NotLive(format!(
                "no live gateway.json within {timeout:?}"
            )));
        }
        std::thread::sleep(POLL);
    }
}

/// How long [`lock_file_within`] keeps trying: Windows may release a dead
/// process's file lock a moment after the process has exited.
pub const LOCK_RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

/// Takes the lock on `path` as [`try_lock_file`] does, trying again every
/// 25 ms until `timeout` passes; `None` when it stayed held.
///
/// # Errors
///
/// As [`try_lock_file`].
pub fn lock_file_within(path: &Path, timeout: Duration) -> Result<Option<File>, HarnessError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(file) = try_lock_file(path)? {
            return Ok(Some(file));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(POLL);
    }
}

/// Takes the operating-system lock on `path` (creating it, never truncating
/// it) as Workshop takes `gateway.json.lock`; `None` when another
/// process holds it. The lock lasts while the file is open.
///
/// # Errors
///
/// When the file cannot be opened or locked for another reason.
pub fn try_lock_file(path: &Path) -> Result<Option<File>, HarnessError> {
    let io = |source| HarnessError::Io {
        action: "lock",
        path: path.to_path_buf(),
        source,
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(io)?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(io)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(source)) => Err(io(source)),
    }
}
