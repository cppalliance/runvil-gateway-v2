//! The log sources (S-21.3 to S-21.5): the 10 most recently changed model
//! server logs (`llama-*.log`, regular files only, newest first), then
//! `gateway.log` and its rotated copies, newest first. Each has an id, its
//! family then `:` and the first 16 hexadecimal digits of the SHA-256 of
//! its full path; a caller's id is only compared with the ids of a list
//! made afresh, never turned into a path.

use crate::digest::{hex_encode, sha256};
use crate::error::PlatformError;
use crate::log::cursor::{self, Cursor as LogCursor, Reset};
use crate::log::mask::mask;
use crate::log::{KEPT_LOGS, Secrets};
use schemars::JsonSchema;
use serde::Serialize;
use std::fmt::{self, Write as _};
use std::fs::{self, File};
use std::io::{self, Cursor, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// How many model server logs are listed (S-21.3).
pub(crate) const MODEL_LOGS: usize = 10;

/// Reason message returned when a log read exceeds its timeout.
pub(crate) const TOO_LONG: &str = "Reading the log took too long.";

/// The reason given when no log has been written (S-21.9).
pub(crate) const NONE_WRITTEN: &str = "No log files have been written yet.";

/// The member naming the logs left out.
pub(crate) const WARNINGS: &str = "EXPORT_WARNINGS.txt";

/// The longest line returned, in bytes (S-21.8).
const LONG_LINE: usize = 32 * 1024;
/// How much of a log's end a first read looks at (S-21.6).
const WINDOW: u64 = 1024 * 1024;
/// How much a follow read returns at most (S-21.7).
const FOLLOW: u64 = 512 * 1024;

/// Gives the log files the running model servers write now.
pub(crate) type Writing = Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

/// A log's family (S-21.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) enum Family {
    /// A model server's log (S-1.12).
    #[serde(rename = "llama-server")]
    LlamaServer,
    /// The Gateway's own log (S-21.1).
    #[serde(rename = "gateway")]
    Gateway,
}

impl Family {
    /// Its name, as ids and export folders write it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::LlamaServer => "llama-server",
            Self::Gateway => "gateway",
        }
    }
}

/// One log source (S-21.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Source {
    /// Its id: the family, `:`, then 16 hexadecimal digits.
    pub(crate) id: String,
    /// Which program writes it.
    pub(crate) family: Family,
    /// Its file name.
    pub(crate) label: String,
    /// Its full path.
    pub(crate) path: String,
    /// Its size in bytes.
    pub(crate) size_bytes: u64,
    /// When it last changed, in seconds since 1970.
    pub(crate) modified_at: u64,
    /// Whether a running model server writes it, or it is the current
    /// `gateway.log`.
    pub(crate) is_current: bool,
}

/// `GET /admin/logs/sources`'s answer (S-21.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Listed {
    /// The model server logs, then the Gateway's own.
    pub(crate) sources: Vec<Source>,
    /// The log shown when none is asked for: the newest log of a running
    /// model server, else the newest model server log, else
    /// `gateway.log`, else null.
    pub(crate) default_source_id: Option<String>,
    /// The log folder.
    pub(crate) log_dir: String,
}

/// The log routes' time limits and the export's sizes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Listing or reading a log.
    pub(crate) read: Duration,
    /// Building the export.
    pub(crate) export: Duration,
    /// The most of one log an export holds (S-21.10).
    pub(crate) per_log: u64,
    /// The most of all logs an export holds (S-21.10).
    pub(crate) total: u64,
}

impl Limits {
    /// The spec's.
    pub(crate) const SPEC: Self = Self {
        read: Duration::from_secs(10),
        export: Duration::from_secs(60),
        per_log: 8 * 1024 * 1024,
        total: 32 * 1024 * 1024,
    };
}

/// The log routes' service: the log folder, the values hidden by value
/// (S-21.28), what the model servers write now, this run's cursor tag and
/// the one export at a time (S-21.10); all fields are private.
pub struct Logs {
    /// The log folder, `<home>/.runvil/logs`.
    dir: PathBuf,
    /// The Gateway's key and the saved secrets, hidden by value.
    secrets: Secrets,
    /// The logs the running model servers write.
    writing: Writing,
    /// This run's cursor tag (decision 573).
    tag: u64,
    /// Whether an export is being built.
    exporting: AtomicBool,
    /// The time limits and sizes.
    limits: Limits,
}

impl fmt::Debug for Logs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Logs")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

/// Lets the export go when dropped. The export's own work holds it, so an
/// export past its time limit still keeps another from starting until its
/// work has ended; a work that never runs drops it too.
struct Exporting(Arc<Logs>);

impl Drop for Exporting {
    fn drop(&mut self) {
        self.0.exporting.store(false, Ordering::Release);
    }
}

impl Logs {
    /// The logs in `dir`, hiding `secrets`, the running model servers'
    /// logs given by `writing`.
    pub fn new(
        dir: PathBuf,
        secrets: Secrets,
        writing: Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    ) -> Self {
        Self {
            dir,
            secrets,
            writing,
            tag: run_tag(),
            exporting: AtomicBool::new(false),
            limits: Limits::SPEC,
        }
    }

    /// Overrides the read and export timeouts (default: 10 s read, 60 s export).
    #[must_use]
    pub fn with_timeouts(mut self, read: Duration, export: Duration) -> Self {
        self.limits.read = read;
        self.limits.export = export;
        self
    }

    /// The sources as they are now (S-21.5).
    pub fn list(&self) -> Listed {
        let writing = (self.writing)();
        // A folder that cannot be read lists no model server log.
        let mut models: Vec<(PathBuf, fs::Metadata)> = fs::read_dir(&self.dir).map_or_else(
            |_| Vec::new(),
            |entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        let name = entry.file_name();
                        let name = name.to_string_lossy();
                        name.starts_with("llama-") && name.ends_with(".log")
                    })
                    .filter_map(|entry| regular(&entry.path()).map(|meta| (entry.path(), meta)))
                    .collect()
            },
        );
        models.sort_by_key(|(path, meta)| (std::cmp::Reverse(meta.modified().ok()), path.clone()));
        models.truncate(MODEL_LOGS);
        let mut sources: Vec<Source> = models
            .iter()
            .map(|(path, meta)| source(Family::LlamaServer, path, meta, writing.contains(path)))
            .collect();
        let current = self.dir.join("gateway.log");
        let gateway = std::iter::once(current.clone())
            .chain((1..=KEPT_LOGS).map(|n| self.dir.join(format!("gateway.log.{n}"))));
        for path in gateway {
            if let Some(meta) = regular(&path) {
                let is_current = path == current;
                sources.push(source(Family::Gateway, &path, &meta, is_current));
            }
        }
        let default_source_id = sources
            .iter()
            .find(|one| one.family == Family::LlamaServer && one.is_current)
            .or_else(|| sources.iter().find(|one| one.family == Family::LlamaServer))
            .or_else(|| sources.iter().find(|one| one.is_current))
            .map(|one| one.id.clone());
        Listed {
            sources,
            default_source_id,
            log_dir: self.dir.display().to_string(),
        }
    }

    /// Runs [`Logs::list`] off the request threads within the configured read
    /// timeout.
    ///
    /// # Errors
    /// Returns [`PlatformError::LogTaskTimedOut`] if listing exceeds the read
    /// timeout, or [`PlatformError::LogTaskPanicked`] /
    /// [`PlatformError::LogTaskCancelled`] if the worker task fails to join.
    pub async fn list_within(self: &Arc<Self>) -> Result<Listed, PlatformError> {
        off_thread(self, self.limits.read, "log list", Self::list)
            .await
            .map_err(OffThreadError::into_task_error)
    }

    /// Reads `source` (the default when left out) with `cursor` and at most
    /// `wanted` lines off the request threads within the read timeout.
    /// Returns `Ok(Some(read))` when read (including an unreadable [`LogRead`]
    /// with `TOO_LONG` if the read timed out, S-21.9), or `Ok(None)` when no
    /// listed source has that id.
    ///
    /// # Errors
    /// Returns [`PlatformError::LogTaskPanicked`] or
    /// [`PlatformError::LogTaskCancelled`] if the worker task panics or is
    /// cancelled.
    pub async fn read_within(
        self: &Arc<Self>,
        source: Option<String>,
        cursor: Option<String>,
        wanted: usize,
    ) -> Result<Option<LogRead>, PlatformError> {
        let asked = source.clone();
        let limit = self.limits.read;
        let found = off_thread(self, limit, "log read", move |logs| {
            logs.read_one(source.as_deref(), cursor.as_deref(), wanted)
        })
        .await;
        match found {
            Ok(result) => Ok(result),
            Err(OffThreadError::TimedOut) => {
                let mut read = LogRead::unreadable(None, TOO_LONG, &self.secrets.values());
                read.source_id = asked;
                Ok(Some(read))
            }
            Err(other) => Err(other.into_task_error()),
        }
    }

    /// Builds a ZIP export of all listed logs off the request threads,
    /// enforcing one export at a time (S-21.10).
    ///
    /// # Errors
    /// Returns [`PlatformError::LogExportBusy`] if an export is already
    /// running, [`PlatformError::LogExportTimedOut`] on timeout,
    /// [`PlatformError::LogTaskPanicked`] /
    /// [`PlatformError::LogTaskCancelled`] if the worker task fails to join,
    /// or `LogExportZip` / `LogExportIo` on archive failure.
    pub async fn export_within(self: &Arc<Self>) -> Result<Vec<u8>, PlatformError> {
        if self.exporting.swap(true, Ordering::AcqRel) {
            return Err(PlatformError::LogExportBusy);
        }
        let exporting = Exporting(Arc::clone(self));
        let limit = self.limits.export;
        let built = off_thread(self, limit, "log export", move |logs| {
            let _exporting = exporting;
            build(&logs.list().sources, &logs.limits, &logs.secrets.values())
        })
        .await;
        match built {
            Ok(result) => result,
            Err(OffThreadError::TimedOut) => Err(PlatformError::LogExportTimedOut),
            Err(other) => Err(other.into_task_error()),
        }
    }

    /// The read of `source` (the default when left out) with `cursor`;
    /// `None` when no listed source has that id.
    fn read_one(
        &self,
        source: Option<&str>,
        cursor: Option<&str>,
        wanted: usize,
    ) -> Option<LogRead> {
        let listed = self.list();
        let id = match source {
            Some(id) => id.to_owned(),
            None => match listed.default_source_id {
                Some(id) => id,
                None => return Some(LogRead::none_written()),
            },
        };
        let found = listed.sources.iter().find(|one| one.id == id)?;
        Some(read(
            found,
            (cursor, wanted),
            self.tag,
            &self.secrets.values(),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OffThreadError {
    TimedOut,
    Panicked,
    Cancelled,
}

impl OffThreadError {
    const fn into_task_error(self) -> PlatformError {
        match self {
            Self::TimedOut => PlatformError::LogTaskTimedOut,
            Self::Panicked => PlatformError::LogTaskPanicked,
            Self::Cancelled => PlatformError::LogTaskCancelled,
        }
    }
}

/// Runs `work` off the request threads within `limit`, distinguishing timeouts
/// from worker panics and cancellations.
async fn off_thread<T: Send + 'static>(
    logs: &Arc<Logs>,
    limit: Duration,
    label: &'static str,
    work: impl FnOnce(&Logs) -> T + Send + 'static,
) -> Result<T, OffThreadError> {
    let logs = Arc::clone(logs);
    let job = tokio::task::spawn_blocking(move || work(&logs));
    match tokio::time::timeout(limit, job).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(join_error)) if join_error.is_panic() => {
            tracing::error!("{label} blocking task panicked");
            Err(OffThreadError::Panicked)
        }
        Ok(Err(join_error)) => {
            debug_assert!(join_error.is_cancelled());
            tracing::warn!("{label} blocking task was cancelled");
            Err(OffThreadError::Cancelled)
        }
        Err(_) => Err(OffThreadError::TimedOut),
    }
}

/// `path`'s facts when it is a regular file, not a link.
fn regular(path: &Path) -> Option<fs::Metadata> {
    fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.file_type().is_file())
}

/// The source of `family` at `path`.
fn source(family: Family, path: &Path, meta: &fs::Metadata, is_current: bool) -> Source {
    let full = path.display().to_string();
    Source {
        id: id(family, &full),
        family,
        label: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        path: full,
        size_bytes: meta.len(),
        modified_at: meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs()),
        is_current,
    }
}

/// The id of the log of `family` at `full` (S-21.3, S-21.4).
pub(crate) fn id(family: Family, full: &str) -> String {
    let digest = sha256(full.as_bytes());
    format!("{}:{}", family.name(), hex_encode(&digest[..8]))
}

/// A random tag for this run's cursors; the time when the system gives no
/// random bytes.
fn run_tag() -> u64 {
    use rand::TryRng as _;
    let mut bytes = [0u8; 8];
    if rand::rngs::SysRng.try_fill_bytes(&mut bytes).is_ok() {
        return u64::from_le_bytes(bytes);
    }
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1, |since| u64::try_from(since.as_nanos()).unwrap_or(1))
}

/// The ZIP of `sources`, within `limits`, hiding `secrets`; or why it
/// could not be built.
pub(crate) fn build(
    sources: &[Source],
    limits: &Limits,
    secrets: &[String],
) -> Result<Vec<u8>, PlatformError> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut left = limits.total;
    let mut warnings = Vec::new();
    for source in sources {
        let member = format!("{}/{}", source.family.name(), source.label);
        let budget = limits.per_log.min(left);
        if budget == 0 {
            warnings.push(format!(
                "{member}: left out, the export holds at most {} bytes of logs.",
                limits.total
            ));
            continue;
        }
        let Ok(text) = member_text(source, budget, secrets, &mut left) else {
            warnings.push(format!("{member}: could not be read."));
            continue;
        };
        zip.start_file(member, options)
            .map_err(PlatformError::LogExportZip)?;
        zip.write_all(text.as_bytes())
            .map_err(PlatformError::LogExportIo)?;
    }
    if !warnings.is_empty() {
        zip.start_file(WARNINGS, options)
            .map_err(PlatformError::LogExportZip)?;
        let mut text = warnings.join("\n");
        text.push('\n');
        zip.write_all(text.as_bytes())
            .map_err(PlatformError::LogExportIo)?;
    }
    zip.finish()
        .map(Cursor::into_inner)
        .map_err(PlatformError::LogExportZip)
}

/// The member's text for `source`: its last `budget` bytes at most, from a
/// line boundary; what it takes is counted off `left`.
fn member_text(
    source: &Source,
    budget: u64,
    secrets: &[String],
    left: &mut u64,
) -> io::Result<String> {
    let mut file = File::open(&source.path)?;
    let size = file.metadata()?.len();
    let start = size.saturating_sub(budget);
    let begin = if start > 0 {
        let bytes = range(&mut file, start - 1, size)?;
        first_line_start(&bytes).map_or(size, |at| start - 1 + export_u64(at))
    } else {
        0
    };
    let bytes = range(&mut file, begin, size)?;
    let (raw, used) = whole(&bytes);
    *left = left.saturating_sub(export_u64(used));
    let mut text = String::new();
    if begin > 0 {
        let _ = writeln!(text, "[skipped the first {begin} bytes of this log]");
    }
    for line in raw {
        for piece in prepare(line, secrets) {
            text.push_str(&piece);
            text.push('\n');
        }
    }
    Ok(text)
}

/// The export's file name for the time `now` (in UTC):
/// `runvil-gateway-logs-YYYYmmdd-HHMMSS.zip` (S-21.10).
#[must_use]
pub fn file_name(now: time::OffsetDateTime) -> String {
    let now = now.to_offset(time::UtcOffset::UTC);
    format!(
        "runvil-gateway-logs-{:04}{:02}{:02}-{:02}{:02}{:02}.zip",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// `n` as a `u64`.
fn export_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// The whole lines of `bytes` (each without its line break) and how many
/// bytes they take, line breaks included; what follows the last line break
/// is held back.
pub(crate) fn whole(bytes: &[u8]) -> (Vec<&[u8]>, usize) {
    let Some(last) = bytes.iter().rposition(|&byte| byte == b'\n') else {
        return (Vec::new(), 0);
    };
    let used = last + 1;
    let lines = bytes[..last].split(|&byte| byte == b'\n').collect();
    (lines, used)
}

/// Where the first whole line of `bytes` starts, when `bytes` may start in
/// the middle of a line: `bytes` begins with the byte before the place
/// wanted, so a place right after a line break is kept. `None` when it
/// holds no line break.
pub(crate) fn first_line_start(bytes: &[u8]) -> Option<usize> {
    bytes
        .iter()
        .position(|&byte| byte == b'\n')
        .map(|at| at + 1)
}

/// One line of a log as returned: invalid UTF-8 replaced, a trailing
/// carriage return dropped, colour codes removed, keys hidden with
/// `secrets` by value first, then cut into pieces of at most
/// [`LONG_LINE`] bytes.
pub(crate) fn prepare(line: &[u8], secrets: &[String]) -> Vec<String> {
    let text = String::from_utf8_lossy(line);
    let text = text.strip_suffix('\r').unwrap_or(&text);
    let masked = mask(&without_colours(text), secrets);
    cut(&masked)
}

/// `text` without terminal escape sequences: `ESC [` up to its final byte
/// (`@` to `~`), `ESC ]` up to `BEL` or `ESC \`, and `ESC` with the one
/// character after it.
pub(crate) fn without_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// `text` in pieces of at most [`LONG_LINE`] bytes, cut where a character
/// starts; an empty line is one empty piece.
fn cut(text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while rest.len() > LONG_LINE {
        let mut at = LONG_LINE;
        while !rest.is_char_boundary(at) {
            at -= 1;
        }
        let (piece, after) = rest.split_at(at);
        pieces.push(piece.to_owned());
        rest = after;
    }
    pieces.push(rest.to_owned());
    pieces
}

/// What a read found (S-21.6, S-21.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    /// Lines were read (perhaps none new).
    Ok,
    /// No log at all, or an empty file.
    Empty,
    /// The file could not be read; `reason` says why.
    Unreadable,
}

/// `GET /admin/logs`'s answer (S-21.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LogRead {
    /// What was found.
    pub(crate) status: Status,
    /// Why there are no lines, with keys hidden, or null.
    pub(crate) reason: Option<String>,
    /// The log read, or null when there is none.
    pub(crate) source_id: Option<String>,
    /// Its full path, or null.
    pub(crate) path: Option<String>,
    /// The lines, oldest first, prepared as S-21.8 says.
    pub(crate) lines: Vec<String>,
    /// The cursor for the next read, or null.
    pub(crate) cursor: Option<String>,
    /// Whether the read started again from the log's end.
    pub(crate) reset: bool,
    /// Why it started again, or null when the cursor fitted.
    pub(crate) reset_reason: Option<Reset>,
    /// Bytes added since the cursor that were skipped (over 512 KiB).
    pub(crate) dropped_bytes: u64,
    /// Whether lines before these were left out.
    pub(crate) truncated_head: bool,
    /// Whether more whole lines wait for the next read.
    pub(crate) more_pending: bool,
    /// The file's size in bytes.
    pub(crate) size_bytes: u64,
}

impl LogRead {
    /// An answer with no lines.
    fn bare(status: Status, reason: Option<String>, source: Option<&Source>) -> Self {
        Self {
            status,
            reason,
            source_id: source.map(|one| one.id.clone()),
            path: source.map(|one| one.path.clone()),
            lines: Vec::new(),
            cursor: None,
            reset: true,
            reset_reason: Some(Reset::Initial),
            dropped_bytes: 0,
            truncated_head: false,
            more_pending: false,
            size_bytes: 0,
        }
    }

    /// No log files at all (S-21.9).
    pub(crate) fn none_written() -> Self {
        Self::bare(Status::Empty, Some(NONE_WRITTEN.to_owned()), None)
    }

    /// `source` could not be read, for `reason` (keys hidden, S-21.9).
    pub(crate) fn unreadable(source: Option<&Source>, reason: &str, secrets: &[String]) -> Self {
        Self::bare(Status::Unreadable, Some(mask(reason, secrets)), source)
    }
}

/// Reads `source` with the cursor `sent` and at most `wanted` lines,
/// for the run tagged `tag`, hiding `secrets`.
pub(crate) fn read(
    source: &Source,
    (sent, wanted): (Option<&str>, usize),
    tag: u64,
    secrets: &[String],
) -> LogRead {
    match try_read(source, (sent, wanted), tag, secrets) {
        Ok(read) => read,
        Err(error) => LogRead::unreadable(
            Some(source),
            &format!("The log could not be read: {error}"),
            secrets,
        ),
    }
}

/// [`read`], or the reading error.
fn try_read(
    source: &Source,
    (sent, wanted): (Option<&str>, usize),
    tag: u64,
    secrets: &[String],
) -> io::Result<LogRead> {
    let mut file = File::open(&source.path)?;
    let meta = file.metadata()?;
    let size = meta.len();
    let created = meta
        .created()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
        });
    let mut next = LogCursor {
        tag,
        created,
        place: 0,
        source: source.id.clone(),
    };
    let fitted = cursor::fit(sent, &next, size);
    let (from, limit) = match fitted {
        Ok(place) => (place, FOLLOW),
        Err(_) => (0, WINDOW),
    };
    let start = from.max(size.saturating_sub(limit));
    // Lines are only ever taken from a line start: the byte before `start`
    // tells whether it is one, else the next line start is looked for, so
    // the rest of a line (a key's tail, say) never comes back alone. With
    // no line break after `start`, no line starts there yet (`None`).
    let (base, window) = if start > 0 {
        (start - 1, range(&mut file, start - 1, size)?)
    } else {
        (0, range(&mut file, 0, size)?)
    };
    let found = if start > 0 {
        first_line_start(&window)
    } else {
        Some(0)
    };
    let begin = found.map(|at| base + as_u64(at));
    let (raw, used) = whole(found.map_or(&[][..], |at| &window[at..]));
    let mut read = LogRead::bare(
        if size == 0 { Status::Empty } else { Status::Ok },
        None,
        Some(source),
    );
    read.size_bytes = size;
    match (fitted, begin) {
        (Ok(place), None) => {
            // No line starts after the cursor yet: wait for one.
            read.reset = false;
            read.reset_reason = None;
            next.place = place;
        }
        (Ok(place), Some(begin)) => {
            read.reset = false;
            read.reset_reason = None;
            read.dropped_bytes = begin - place;
            let taken = raw.len().min(wanted);
            read.more_pending = raw.len() > wanted;
            let length: usize = raw[..taken].iter().map(|line| line.len() + 1).sum();
            next.place = begin + as_u64(if read.more_pending { length } else { used });
            read.lines = prepared(&raw[..taken], secrets);
        }
        (Err(reason), begin) => {
            // With no line start at all, the cursor points at the end, and
            // the next read skips to the next line start.
            let begin = begin.unwrap_or(size);
            read.reset_reason = Some(reason);
            let skip = raw.len().saturating_sub(wanted);
            read.truncated_head = begin > 0 || skip > 0;
            next.place = begin + as_u64(used);
            read.lines = prepared(&raw[skip..], secrets);
        }
    }
    read.cursor = Some(next.text());
    Ok(read)
}

/// `raw` lines as returned (S-21.8).
fn prepared(raw: &[&[u8]], secrets: &[String]) -> Vec<String> {
    raw.iter().flat_map(|line| prepare(line, secrets)).collect()
}

/// The bytes of `file` from `start` to `end`.
fn range(file: &mut File, start: u64, end: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(end.saturating_sub(start))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `n` as a `u64`.
fn as_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod lines_tests {
    use super::{first_line_start, whole, without_colours};

    #[test]
    fn s21_8_whole_lines_and_line_starts() {
        assert_eq!(whole(b"a\nb\nhal"), (vec![&b"a"[..], &b"b"[..]], 4));
        assert_eq!(whole(b"half"), (Vec::<&[u8]>::new(), 0));
        assert_eq!(whole(b"\n"), (vec![&b""[..]], 1));
        assert_eq!(first_line_start(b"\nabc"), Some(1));
        assert_eq!(first_line_start(b"xy\nabc"), Some(3));
        assert_eq!(first_line_start(b"xyz"), None);
        // A link's title ends with ESC then a backslash (char 0x5c).
        let text = "\u{1b}[1;31mA\u{1b}[0m\u{1b}]8;;x\u{1b}\u{5c}B\u{1b}(C";
        assert_eq!(without_colours(text), "ABC");
    }
}

#[cfg(test)]
#[path = "sources-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "sources-export-tests.rs"]
mod export_tests;

#[cfg(test)]
#[path = "sources-read-tests.rs"]
mod read_tests;
