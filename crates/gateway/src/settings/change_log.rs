//! The change log (E-1.19): every change to the configuration, who made
//! it and what changed, without any secret, in
//! `<home>/.runvil/config-log.jsonl` (a place the test safeguard checks,
//! R-41.3), one JSON object per line, written by appending; the newest
//! `KEPT` entries are kept, within 8 MiB (`file`). An entry is written
//! for each staging write, revert and apply (dry runs and refused writes
//! are not logged), and for each hand edit of `gateway.toml` the Gateway
//! notices. A log that cannot be written never blocks a change: a warning
//! goes to `gateway.log`, once.
//!
//! Each line also keeps `file`, a digest of `gateway.toml` after its
//! change (the conductor's decision), never answered: a hand edit is
//! noticed when the file's digest differs from the newest entry's, at
//! start and on the configuration routes ([`ChangeLog::notice`]); with no
//! entry yet, from the file as it was at start (14.3 review). A hand
//! edit's `by` is `{kind: file, name: null, via: null}` (decision 412).
//! Each named key made or revoked (S-3.16) is an entry too, with the key's
//! id, name and scope and no changes; it keeps no digest, since it changes
//! no settings file ([`ChangeLog::add_key`]).

use crate::http::error::ApiError;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Change;
use crate::settings::stage::review::Kind;
use crate::settings::stage::review::Via;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The field of a line that keeps the digest of `gateway.toml`; never
/// answered.
pub(crate) const DIGEST: &str = "file";
/// How many entries the log keeps.
pub(crate) const KEPT: usize = 1000;

/// The most the log's file may hold, in bytes: the oldest entries go
/// first (the conductor's choice, 14.3 review); nothing reads more.
pub(crate) const CAP: usize = 8 * 1024 * 1024;

/// How many entries `GET /admin/config-log` answers when not told.
pub(crate) const DEFAULT_LIMIT: usize = 100;

/// What an entry records (E-1.19's `action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ConfigLogAction")]
pub(crate) enum Action {
    /// A staging write.
    Stage,
    /// A revert.
    Revert,
    /// An apply.
    Apply,
    /// A hand edit of `gateway.toml`.
    FileChanged,
    /// A named key made (S-3.16).
    ApiKeyCreate,
    /// A named key revoked (S-3.16).
    ApiKeyRevoke,
}

/// Who made a change (E-1.19's `by`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ConfigLogBy")]
pub(crate) struct Author {
    /// `page` for the sign-in cookie, `gateway_key` for the Gateway's own
    /// key (which Workshop's panel also uses), `named_key` for a named key,
    /// `file` for a hand edit.
    kind: AuthorKind,
    /// A named key's name; null otherwise.
    name: Option<String>,
    /// How the change came: `admin_api`; null for a hand edit.
    via: Option<Via>,
}

/// Who made a change, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ConfigLogByKind")]
pub(crate) enum AuthorKind {
    /// The sign-in cookie.
    Page,
    /// The Gateway's own key.
    GatewayKey,
    /// A named key (S-3.16), with its name.
    NamedKey,
    /// A hand edit of `gateway.toml`.
    File,
}

impl Author {
    /// The caller `by`.
    pub(crate) fn of(by: &By) -> Self {
        Self {
            kind: match by.kind {
                Kind::Page => AuthorKind::Page,
                Kind::GatewayKey => AuthorKind::GatewayKey,
                Kind::NamedKey => AuthorKind::NamedKey,
            },
            name: by.name.clone(),
            via: Some(by.via),
        }
    }

    /// A hand edit.
    pub(crate) fn file() -> Self {
        Self {
            kind: AuthorKind::File,
            name: None,
            via: None,
        }
    }
}

/// An entry to add.
pub(crate) struct Entry<'a> {
    /// What it records.
    pub(crate) action: Action,
    /// Who made the change.
    pub(crate) by: Author,
    /// The revision after the change (E-1.1).
    pub(crate) revision: String,
    /// The change set's rows (E-1.15): keys only as `"***"` or null.
    pub(crate) changes: &'a [Change],
    /// For a named key made or revoked, the key (never its text).
    pub(crate) key: Option<KeyFacts>,
}

/// A named key made or revoked, as its change log entry names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyFacts {
    /// Its id.
    pub(crate) id: String,
    /// Its name.
    pub(crate) name: String,
    /// Its scope: `read`, `stage` or `admin`.
    pub(crate) scope: &'static str,
}

/// What the log knows of `gateway.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Newest {
    /// The log is not read yet.
    Unread,
    /// The digest of `gateway.toml` after the newest entry, or, with no
    /// entry yet, as it was at start (remembered, not written).
    Digest(String),
}

/// The log's state, held while the log is written.
#[derive(Debug)]
pub(crate) struct State {
    /// What the log knows of `gateway.toml`.
    newest: Newest,
    /// What was last warned about, so a failure is warned of once.
    warned: Option<String>,
}

impl State {
    /// Warns `message`, unless the last warning was about `about`.
    fn warn_once(&mut self, about: String, message: &str) {
        if self.warned.as_ref() != Some(&about) {
            tracing::warn!("{message}");
            self.warned = Some(about);
        }
    }
}

/// The change log's file and what it knows of `gateway.toml`.
#[derive(Debug)]
pub(crate) struct ChangeLog {
    /// `config-log.jsonl`.
    path: PathBuf,
    /// The most its file may hold, in bytes.
    cap: usize,
    /// What it knows, and its warnings.
    state: Mutex<State>,
}

impl ChangeLog {
    /// The change log at `path`; nothing is read yet.
    pub(crate) fn new(path: PathBuf) -> Self {
        Self::with_cap(path, CAP)
    }

    /// The change log at `path`, its file held under `cap` bytes.
    pub(crate) fn with_cap(path: PathBuf, cap: usize) -> Self {
        Self {
            path,
            cap,
            state: Mutex::new(State {
                newest: Newest::Unread,
                warned: None,
            }),
        }
    }

    /// Adds `entry`, with the digest of `settings_file` now; a log that
    /// cannot be written only warns.
    pub(crate) fn add(&self, settings_file: &Path, entry: &Entry<'_>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.add_holding(&mut state, settings_file, entry);
    }

    /// [`ChangeLog::add`], holding the state. The digest is kept even when
    /// the entry cannot be written, so the next check does not try again;
    /// the failure is warned of once for each digest.
    fn add_holding(&self, state: &mut State, settings_file: &Path, entry: &Entry<'_>) {
        let digest = digest(settings_file);
        let written = line(entry, digest.as_deref())
            .and_then(|line| self::append(&self.path, self.cap, &line));
        if let Some(digest) = &digest {
            state.newest = Newest::Digest(digest.clone());
        }
        if let Err(error) = written {
            let message = format!(
                "the change log {} could not be written: {error}",
                self.path.display()
            );
            state.warn_once(format!("write {}", digest.unwrap_or_default()), &message);
        }
    }

    /// Adds a `file_changed` entry at the revision `revision` gives when
    /// `settings_file` differs from what the log knows of it; whether it
    /// saw a new hand edit. With no entry yet, the file as it is now is
    /// remembered (at start) and nothing is written; a file that cannot be
    /// read now shows no change.
    pub(crate) fn notice(&self, settings_file: &Path, revision: &dyn Fn() -> String) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(now) = digest(settings_file) else {
            return false;
        };
        if state.newest == Newest::Unread {
            match self.newest_digest() {
                Ok(Some(found)) => state.newest = Newest::Digest(found),
                Ok(None) => {
                    state.newest = Newest::Digest(now);
                    return false;
                }
                Err(error) => {
                    let message = format!(
                        "the change log {} could not be read: {error}",
                        self.path.display()
                    );
                    state.warn_once("read".to_owned(), &message);
                    return false;
                }
            }
        }
        if state.newest == Newest::Digest(now) {
            return false;
        }
        tracing::info!("{} was changed by hand", settings_file.display());
        let entry = Entry {
            action: Action::FileChanged,
            by: Author::file(),
            revision: revision(),
            changes: &[],
            key: None,
        };
        self.add_holding(&mut state, settings_file, &entry);
        true
    }

    /// Adds `entry`, a named key made or revoked, with no digest: it
    /// changes no settings file, so a hand edit not noticed yet is still
    /// noticed later. A log that cannot be written only warns.
    pub(crate) fn add_key(&self, entry: &Entry<'_>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let written = line(entry, None).and_then(|line| self::append(&self.path, self.cap, &line));
        if let Err(error) = written {
            let message = format!(
                "the change log {} could not be written: {error}",
                self.path.display()
            );
            state.warn_once("write key".to_owned(), &message);
        }
    }

    /// The newest entry's digest; `None` when the log has none.
    fn newest_digest(&self) -> io::Result<Option<String>> {
        Ok(self.lines()?.into_iter().rev().find_map(|mut entry| {
            entry
                .as_object_mut()
                .and_then(|entry| entry.remove(DIGEST))
                .and_then(|digest| digest.as_str().map(str::to_owned))
        }))
    }

    /// Every entry within the cap, oldest first; damaged lines are
    /// skipped.
    fn lines(&self) -> io::Result<Vec<Value>> {
        let (bytes, _) = self::tail(&self.path, self.cap)?;
        Ok(self::lines(&bytes)
            .into_iter()
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .filter(Value::is_object)
            .collect())
    }

    /// The newest `limit` entries, newest first, without their digests.
    ///
    /// # Errors
    ///
    /// When the file exists but cannot be read.
    pub(crate) fn read(&self, limit: usize) -> io::Result<Vec<Value>> {
        let mut entries = self.lines()?;
        entries.reverse();
        entries.truncate(limit);
        for entry in &mut entries {
            if let Some(entry) = entry.as_object_mut() {
                entry.remove(DIGEST);
            }
        }
        Ok(entries)
    }
}

/// `entry` as a line, with `digest` (none when `gateway.toml` could not
/// be read).
pub(crate) fn line(entry: &Entry<'_>, digest: Option<&str>) -> io::Result<String> {
    let at = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(io::Error::other)?;
    let mut line = json!({
        "at": at,
        "action": entry.action,
        "by": entry.by,
        "revision": entry.revision,
        "changes": entry.changes,
    });
    if let (Some(object), Some(key)) = (line.as_object_mut(), &entry.key) {
        object.insert("id".to_owned(), Value::String(key.id.clone()));
        object.insert("name".to_owned(), Value::String(key.name.clone()));
        object.insert("scope".to_owned(), Value::String(key.scope.to_owned()));
    }
    if let (Some(object), Some(digest)) = (line.as_object_mut(), digest) {
        object.insert(DIGEST.to_owned(), Value::String(digest.to_owned()));
    }
    Ok(line.to_string())
}

/// The digest of `settings_file` now: of its bytes, or `absent`; `None`
/// when it cannot be read.
pub(crate) fn digest(settings_file: &Path) -> Option<String> {
    match std::fs::read(settings_file) {
        Ok(bytes) => Some(gateway_platform::sha256_hex(&bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some("absent".to_owned()),
        Err(_) => None,
    }
}

/// `?limit=` in `query` (E-1.19): 1 to [`KEPT`], [`DEFAULT_LIMIT`] when
/// absent.
///
/// # Errors
///
/// 400 `malformed_request` for anything else.
pub(crate) fn limit(query: &str) -> Result<usize, ApiError> {
    let Some(text) = crate::auth::query_value(query, "limit") else {
        return Ok(DEFAULT_LIMIT);
    };
    text.parse::<usize>()
        .ok()
        .filter(|limit| (1..=KEPT).contains(limit))
        .ok_or_else(|| {
            ApiError::malformed(format!("limit must be a whole number from 1 to {KEPT}"))
        })
}

use std::fs::File;
use std::io::Read as _;
use std::io::Seek as _;
use std::io::SeekFrom;
use std::io::Write as _;
/// The newest whole lines of `path` within `cap` bytes, and the file's
/// whole length; nothing when there is no file.
///
/// # Errors
///
/// When the file exists but cannot be read.
pub(crate) fn tail(path: &Path, cap: usize) -> io::Result<(Vec<u8>, u64)> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(error) => return Err(error),
    };
    let length = file.metadata()?.len();
    let cap = u64::try_from(cap).unwrap_or(u64::MAX);
    let start = length.saturating_sub(cap);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(cap).read_to_end(&mut bytes)?;
    if start > 0 {
        // The first line read may be cut: it starts after the first break.
        let cut = bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |at| at + 1);
        bytes.drain(..cut);
    }
    Ok((bytes, length))
}

/// The lines of `bytes` that are not empty.
pub(crate) fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .collect()
}

/// Adds `line` to the log at `path`, held under `cap` bytes and [`KEPT`]
/// lines.
///
/// # Errors
///
/// When the file cannot be read or written.
pub(crate) fn append(path: &Path, cap: usize, line: &str) -> io::Result<()> {
    let (had, length) = tail(path, cap)?;
    let kept = lines(&had);
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    // A line cut short (a stop while writing) keeps its own line.
    let start = if length == 0 || had.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    let adds = start.len() + line.len() + 1;
    if kept.len() < KEPT && length.saturating_add(adds) <= cap {
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        return file.write_all(format!("{start}{line}\n").as_bytes());
    }
    let mut kept = kept;
    kept.push(line.as_bytes());
    let mut size: usize = kept.iter().map(|line| line.len() + 1).sum();
    let mut first = 0;
    while kept.len() - first > 1 && (kept.len() - first > KEPT || size > cap) {
        size -= kept[first].len() + 1;
        first += 1;
    }
    let mut text = kept[first..].join(&b"\n"[..]);
    text.push(b'\n');
    gateway_platform::atomic_replace_private(path, &text)
        .map_err(gateway_platform::PlatformError::into_io)
}

#[cfg(test)]
#[path = "change_log-tests.rs"]
mod tests;
