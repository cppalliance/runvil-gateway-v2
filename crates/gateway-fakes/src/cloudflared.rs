//! The stand-in for Cloudflare's `cloudflared` (`fake-cloudflared`), so no
//! test ever runs a real tunnel.
//!
//! A test copies the built program where the Gateway keeps its own copy,
//! `<home>/.runvil/cloudflared/cloudflared.exe` ([`install`]), or serves it
//! from the fake GitHub as the release file, and may write beside it
//! `cloudflared.json` ([`TunnelConfig`]). Each run binds a loopback port of
//! its own, the "alive port", which answers connections for as long as the
//! process lives, and appends one [`Run`] to `cloudflared.runs.jsonl`
//! ([`runs`]): its arguments, its process id and that port, so a test can
//! find the Gateway's public listener (the `--url` argument) and tell
//! whether the process is still running ([`alive`]). It then prints a few
//! log lines on standard error, the address line among them unless told
//! not to, and runs until it is ended, or until `exit_after_ms`, or, at the
//! latest, `lifetime_ms`, so it never outlives a test by long even if
//! nothing ends it.

use std::ffi::OsString;
use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::FakeError;

/// The address it reports when the settings name none.
pub const DEFAULT_ADDRESS: &str = "https://fake-quick-tunnel.trycloudflare.com";

/// The stand-in's settings, read at each run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TunnelConfig {
    /// The public address it reports.
    pub address: String,
    /// Lines it prints on standard error before the address (error
    /// lines naming other addresses, say).
    pub lines: Vec<String>,
    /// Whether it reports the address at all.
    pub report: bool,
    /// How long it waits before reporting, in milliseconds.
    pub delay_ms: u64,
    /// Ends by itself this long after starting, in milliseconds, with
    /// `exit_code`; runs until ended when left out.
    pub exit_after_ms: Option<u64>,
    /// Its exit code when it ends by itself.
    pub exit_code: u8,
    /// The longest it ever runs, in milliseconds.
    pub lifetime_ms: u64,
}

impl Default for TunnelConfig {
    fn default() -> Self {
        Self {
            address: DEFAULT_ADDRESS.to_owned(),
            lines: Vec::new(),
            report: true,
            delay_ms: 0,
            exit_after_ms: None,
            exit_code: 1,
            lifetime_ms: 300_000,
        }
    }
}

/// One run, as recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Its arguments.
    pub args: Vec<String>,
    /// Its process id.
    pub pid: u32,
    /// The loopback port that answers while it lives.
    pub alive_port: u16,
}

impl Run {
    /// The port of the address given with `--url`
    /// (`http://127.0.0.1:<port>`), if any.
    #[must_use]
    pub fn url_port(&self) -> Option<u16> {
        let at = self.args.iter().position(|arg| arg == "--url")?;
        let url = self.args.get(at + 1)?;
        url.rsplit(':').next()?.trim_end_matches('/').parse().ok()
    }
}

/// `tool` with its extension replaced by `ending`.
fn beside(tool: &Path, ending: &str) -> PathBuf {
    let stem = tool
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    tool.with_file_name(format!("{stem}{ending}"))
}

/// Copies the built stand-in `exe` into `dir` (made if needed) as
/// `cloudflared` (with `.exe` added on Windows) and writes `config` and
/// the Gateway's record of its checksum ([`write_record`]) beside it;
/// returns the copy's path.
///
/// # Errors
///
/// When the folder cannot be made, the program copied or the settings
/// written.
pub fn install(exe: &Path, dir: &Path, config: &TunnelConfig) -> Result<PathBuf, FakeError> {
    std::fs::create_dir_all(dir).map_err(|source| FakeError::Io {
        action: "make",
        path: dir.to_path_buf(),
        source,
    })?;
    let tool = dir.join(format!("cloudflared{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(exe, &tool).map_err(|source| FakeError::Io {
        action: "copy the stand-in cloudflared to",
        path: tool.clone(),
        source,
    })?;
    write_config(&tool, config)?;
    let bytes = std::fs::read(&tool).map_err(|source| FakeError::Io {
        action: "read",
        path: tool.clone(),
        source,
    })?;
    write_record(&tool, &crate::sha256_hex(&bytes))?;
    Ok(tool)
}

/// Writes the record the Gateway keeps beside its program, `<program>.sha256`,
/// holding `sum`: the checksum the program was checked against.
///
/// # Errors
///
/// When it cannot be written.
pub fn write_record(tool: &Path, sum: &str) -> Result<(), FakeError> {
    let mut record = tool.as_os_str().to_owned();
    record.push(".sha256");
    let record = PathBuf::from(record);
    std::fs::write(&record, format!("{sum}\n")).map_err(|source| FakeError::Io {
        action: "write",
        path: record,
        source,
    })
}

/// Writes the settings of the copy at `tool`.
///
/// # Errors
///
/// When they cannot be written.
pub fn write_config(tool: &Path, config: &TunnelConfig) -> Result<(), FakeError> {
    crate::write_json(&beside(tool, ".json"), config)
}

/// Each run of the copy at `tool` so far, in order.
///
/// # Errors
///
/// When the record cannot be read.
pub fn runs(tool: &Path) -> Result<Vec<Run>, FakeError> {
    let path = beside(tool, ".runs.jsonl");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(FakeError::Io {
                action: "read",
                path,
                source,
            });
        }
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line).map_err(|source| FakeError::Json {
                path: path.clone(),
                source,
            })
        })
        .collect()
}

/// Whether the run is still alive: its alive port takes a connection.
#[must_use]
pub fn alive(run: &Run) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], run.alive_port));
    TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok()
}

/// The program's entry point; `args` is its command line without its name.
pub fn main(args: impl Iterator<Item = OsString>) -> ExitCode {
    let args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
    let Ok(tool) = std::env::current_exe() else {
        return ExitCode::from(2);
    };
    let config: TunnelConfig =
        crate::read_json_or_default(&beside(&tool, ".json")).unwrap_or_default();
    let Ok(alive) = TcpListener::bind(("127.0.0.1", 0)) else {
        return ExitCode::from(2);
    };
    let alive_port = alive.local_addr().map_or(0, |address| address.port());
    std::thread::spawn(move || {
        for connection in alive.incoming() {
            drop(connection);
        }
    });
    let run = Run {
        args,
        pid: std::process::id(),
        alive_port,
    };
    if let Ok(line) = serde_json::to_string(&run) {
        let record = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(beside(&tool, ".runs.jsonl"));
        if let Ok(mut file) = record {
            let _ = writeln!(file, "{line}");
        }
    }
    let mut err = std::io::stderr();
    let _ = writeln!(err, "fake-cloudflared: starting a stand-in quick tunnel");
    for line in &config.lines {
        let _ = writeln!(err, "{line}");
    }
    std::thread::sleep(Duration::from_millis(config.delay_ms));
    if config.report {
        let _ = writeln!(err, "fake-cloudflared: your stand-in tunnel is at");
        let _ = writeln!(err, "fake-cloudflared: |  {}  |", config.address);
    }
    let _ = writeln!(err, "fake-cloudflared: registered");
    let _ = err.flush();
    match config.exit_after_ms {
        Some(after) if after < config.lifetime_ms => {
            std::thread::sleep(Duration::from_millis(after));
            ExitCode::from(config.exit_code)
        }
        _ => {
            std::thread::sleep(Duration::from_millis(config.lifetime_ms));
            ExitCode::SUCCESS
        }
    }
}
