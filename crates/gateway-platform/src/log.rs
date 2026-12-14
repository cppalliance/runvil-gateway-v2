//! The Gateway's own log (C-12.5, S-21.1): `<home>/.runvil/logs/gateway.log`
//! and standard output, with keys hidden from every line (S-3.15).
//!
//! Logging starts only once this launch holds the instance lock (S-1.1
//! step 3, DECISIONS.md D-105): the previous runs' files are rotated
//! (`gateway.log` to `gateway.log.1`, and so on, five kept) and
//! `gateway.log` is written from then on. Before that (a launch that lost
//! the lock and waits, or a failure before step 3) lines go to standard
//! error only, so a second launch leaves the running Gateway's log alone.
//! `RUST_LOG` sets how much is written; when it is not set, `[server]
//! log_level` does (E-1.23, [`Level`]); the default is `info`.
//!
//! The log routes (S-21.2 to S-21.10) read this folder's logs: `sources`
//! lists them, `read` reads one and `export` packs them all, every line
//! prepared by `lines` (S-21.8).

pub(crate) mod cursor;
pub(crate) mod mask;
pub(crate) mod sources;

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use tracing::Subscriber;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Layer as _, Registry, reload};

/// How many previous runs' logs are kept (S-21.1).
pub const KEPT_LOGS: usize = 5;

/// Values hidden from every log line by their exact text, such as the
/// Gateway's own key once the settings are read; redacted in [`fmt::Debug`].
#[derive(Clone, Default)]
pub struct Secrets(Arc<RwLock<Vec<String>>>);

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secrets(<redacted>)")
    }
}

impl Secrets {
    /// Hides `value` from every line logged from now on.
    pub fn hide(&self, value: &str) {
        if value.is_empty() {
            return;
        }
        let mut values = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if !values.iter().any(|known| known == value) {
            values.push(value.to_owned());
        }
    }

    /// The values hidden, the Gateway's key among them (S-21.28).
    #[must_use]
    pub fn values(&self) -> Vec<String> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Where lines go.
#[derive(Debug)]
enum Out {
    /// Logging has not started (S-1.1 steps 1 and 2): standard error only.
    StandardError,
    /// Logging has started: the log file, when it could be opened, and
    /// standard output.
    Log(Option<File>),
}

/// Where log lines go: standard error until [`Sink::start`], then the log
/// file and standard output. Clones share where lines go.
#[derive(Debug, Clone)]
pub struct Sink {
    out: Arc<Mutex<Out>>,
    secrets: Secrets,
    level: Level,
}

/// How much the log records once the settings are read: `[server]
/// log_level` (E-1.23), changed while running (at each apply) unless
/// `RUST_LOG` decides (C-12.5). Clones share it; one not yet tied to a
/// subscriber changes nothing.
#[derive(Clone, Default)]
pub struct Level(Arc<OnceLock<Reload>>);

/// The subscriber's filter, reloadable, and whether `RUST_LOG` set it.
struct Reload {
    handle: reload::Handle<Targets, Registry>,
    by_environment: bool,
}

impl fmt::Debug for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Level")
            .field("by_environment", &self.by_environment())
            .finish_non_exhaustive()
    }
}

impl Level {
    /// Logs at `level` from now on, unless `RUST_LOG` decides.
    pub fn set(&self, level: LevelFilter) {
        if let Some(filter) = self.0.get()
            && !filter.by_environment
            && filter
                .handle
                .reload(Targets::new().with_default(level))
                .is_err()
        {
            tracing::warn!("the log level could not be changed");
        }
    }

    /// This level, logging at `level` from now on (the settings read at
    /// start, E-1.23) unless `RUST_LOG` decides.
    #[must_use]
    pub fn started(&self, level: LevelFilter) -> Self {
        self.set(level);
        self.clone()
    }

    /// Whether `RUST_LOG` decides how much is logged (C-12.5).
    #[must_use]
    pub fn by_environment(&self) -> bool {
        self.0.get().is_some_and(|filter| filter.by_environment)
    }
}

impl Sink {
    /// A sink that writes to standard error only, until [`Sink::start`];
    /// no file is touched.
    #[must_use]
    pub fn before_logging() -> Self {
        Self {
            out: Arc::new(Mutex::new(Out::StandardError)),
            secrets: Secrets::default(),
            level: Level::default(),
        }
    }

    /// Starts logging (S-1.1 step 3), for the holder of the instance lock
    /// only: the previous runs' files move up one place, so a new
    /// `gateway.log` is started (when the current file cannot be moved
    /// aside, it is kept and added to), and lines go to it and to standard
    /// output from now on. Started once; later calls do nothing. Returns
    /// the problems met, to be logged now that logging is on.
    pub fn start(&self, logs_dir: &Path, log_file: &Path) -> Vec<String> {
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*out, Out::Log(_)) {
            return Vec::new();
        }
        let mut problems = Vec::new();
        if let Err(error) = fs::create_dir_all(logs_dir) {
            problems.push(format!(
                "cannot make the logs folder {}: {error}",
                logs_dir.display()
            ));
        }
        problems.extend(rotate_logs(logs_dir, log_file));
        // Added to the end, never truncated: rotation has moved the previous
        // run's file aside, and when it could not, that file is continued.
        let file = match OpenOptions::new().append(true).create(true).open(log_file) {
            Ok(file) => Some(file),
            Err(error) => {
                problems.push(format!(
                    "cannot open the log file {}: {error}; logging to standard output only",
                    log_file.display()
                ));
                None
            }
        };
        *out = Out::Log(file);
        problems
    }

    /// The values this sink hides.
    #[must_use]
    pub fn secrets(&self) -> Secrets {
        self.secrets.clone()
    }

    /// How much the log records ([`Level`]).
    #[must_use]
    pub fn level(&self) -> Level {
        self.level.clone()
    }

    /// Writes one masked event payload directly to this sink (`test-support`
    /// only).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn write_event_for_test(&self, bytes: &[u8]) {
        self.emit(bytes);
    }

    /// The subscriber that formats events into this sink, at the level
    /// `rust_log` names (`RUST_LOG` as the environment holds it; `info`
    /// when unset, empty or unreadable, and when unset until
    /// the settings choose one through [`Sink::level`]). Also returns a
    /// warning when `rust_log` could not be read. The first subscriber made
    /// is the one [`Sink::level`] changes.
    #[must_use]
    pub fn subscriber(
        &self,
        rust_log: Option<&std::ffi::OsStr>,
    ) -> (impl Subscriber + Send + Sync + 'static, Option<String>) {
        let default = || Targets::new().with_default(LevelFilter::INFO);
        // Its value is never quoted: it may come from `.env` (S-2.12).
        let (filter, warning) = match rust_log.map(|value| value.to_str().map(str::trim)) {
            None | Some(Some("")) => (default(), None),
            Some(None) => (
                default(),
                Some("RUST_LOG could not be read (it is not text); logging at info".to_owned()),
            ),
            Some(Some(text)) => match text.parse::<Targets>() {
                Ok(filter) => (filter, None),
                Err(_) => (
                    default(),
                    Some("RUST_LOG is not understood; logging at info".to_owned()),
                ),
            },
        };
        let by_environment = set_by_environment(rust_log);
        let (filter, handle) = reload::Layer::new(filter);
        let _ = self.level.0.set(Reload {
            handle,
            by_environment,
        });
        let layer = tracing_subscriber::fmt::layer()
            .with_writer(SinkMakeWriter(self.clone()))
            .with_ansi(false)
            .with_target(false)
            .with_filter(filter);
        (tracing_subscriber::registry().with(layer), warning)
    }

    /// Writes one event's text: each line with keys hidden, to standard
    /// error before logging starts, then to the file and to standard
    /// output. Failures are ignored: the streams may be the null device or
    /// missing, and a log line has nowhere else to go.
    fn emit(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let secrets = self.secrets.values();
        let text = String::from_utf8_lossy(bytes);
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let (body, end) = line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n"));
            let body = body.strip_suffix('\r').unwrap_or(body);
            out.push_str(&self::mask::mask(body, &secrets));
            out.push_str(end);
        }
        let mut to = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut *to {
            Out::StandardError => {
                let mut stderr = io::stderr().lock();
                let _ = stderr.write_all(out.as_bytes());
                let _ = stderr.flush();
            }
            Out::Log(file) => {
                if let Some(file) = file {
                    let _ = file.write_all(out.as_bytes());
                    let _ = file.flush();
                }
                let mut stdout = io::stdout().lock();
                let _ = stdout.write_all(out.as_bytes());
                let _ = stdout.flush();
            }
        }
    }
}

/// Crate-private `MakeWriter` adapter keeping `EventWriter` out of the public
/// API surface.
#[derive(Clone)]
struct SinkMakeWriter(Sink);

impl<'a> MakeWriter<'a> for SinkMakeWriter {
    type Writer = EventWriter;

    fn make_writer(&'a self) -> Self::Writer {
        EventWriter {
            sink: self.0.clone(),
            buffer: Vec::new(),
        }
    }
}

/// Gathers one event's text and writes it when dropped, so each event's
/// lines are masked and written whole.
struct EventWriter {
    sink: Sink,
    buffer: Vec<u8>,
}

impl Write for EventWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let bytes = std::mem::take(&mut self.buffer);
        self.sink.emit(&bytes);
        Ok(())
    }
}

impl Drop for EventWriter {
    fn drop(&mut self) {
        let bytes = std::mem::take(&mut self.buffer);
        self.sink.emit(&bytes);
    }
}

/// Whether `RUST_LOG`, as the environment holds it (`rust_log`), decides
/// how much is logged instead of `[server] log_level` (C-12.5, E-1.23):
/// whenever it is there at all, whatever it holds (14.4 review). Read the
/// same way at start, in `GET /admin/config` and when staging.
#[must_use]
pub fn set_by_environment(rust_log: Option<&std::ffi::OsStr>) -> bool {
    rust_log.is_some()
}

/// The subscriber for a run that only prints its lines (the install
/// command, S-1.6, S-13.16): each message as a plain line on standard
/// output, with no time, level or source, at `info`; no file is touched
/// (OVERNIGHT-DECISIONS.md 169).
pub fn plain_lines() -> impl Subscriber + Send + Sync + 'static {
    tracing_subscriber::fmt()
        .with_writer(io::stdout)
        .with_ansi(false)
        .without_time()
        .with_level(false)
        .with_target(false)
        .with_max_level(LevelFilter::INFO)
        .finish()
}

fn rotated_log(logs_dir: &Path, n: usize) -> PathBuf {
    logs_dir.join(format!("gateway.log.{n}"))
}

/// Moves `gateway.log.<n>` to `gateway.log.<n+1>` (the oldest is deleted)
/// and `gateway.log` to `gateway.log.1`. Returns the problems met.
fn rotate_logs(logs_dir: &Path, log_file: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let mut note = |action: &str, path: &Path, error: io::Error| {
        if error.kind() != io::ErrorKind::NotFound {
            problems.push(format!("cannot {action} {}: {error}", path.display()));
        }
    };
    let oldest = rotated_log(logs_dir, KEPT_LOGS);
    if let Err(error) = fs::remove_file(&oldest) {
        note("delete the oldest log", &oldest, error);
    }
    for n in (1..KEPT_LOGS).rev() {
        let from = rotated_log(logs_dir, n);
        if let Err(error) = fs::rename(&from, rotated_log(logs_dir, n + 1)) {
            note("rotate the log", &from, error);
        }
    }
    if let Err(error) = fs::rename(log_file, rotated_log(logs_dir, 1)) {
        note("rotate the log", log_file, error);
    }
    problems
}

#[cfg(test)]
#[path = "log-tests.rs"]
mod tests;
