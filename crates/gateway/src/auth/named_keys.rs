//! Named API keys (S-3.16): the owner gives each program its own key, with
//! an expiry date and a scope (`read`, `stage` or `admin`, E-1.17), and
//! revokes one without changing the others. Their routes are `routes`.
//!
//! A key is `rvgw-` followed by 48 lower-case hexadecimal digits (192
//! random bits from the operating system) and is shown only once, in the
//! answer that creates it. `<home>/.runvil/api-keys.toml` keeps each key
//! only as its SHA-256 hash, with its id (16 random hexadecimal digits;
//! names may repeat), name, hint (S-2.12), scope, creation time, expiry and
//! when it last admitted a request, to the minute (`file`); it is
//! written through the safe writer, readable by its owner only on Linux and
//! macOS (S-2.33). A presented key is hashed and compared in constant time
//! with every stored hash. Keys are created and revoked at once, not
//! staged: the list in memory changes only once the file is written, so a
//! failed write changes nothing. A file that cannot be read at start is
//! kept as it is: no named key works and creating or revoking one is
//! refused, so it is never overwritten.
//!
//! When a key was last used is saved at most once a minute per key, off the
//! request's path: a failed write only logs a warning (proposed decision 4).

use crate::http::key::KeyId;
use crate::http::key::Named;
use crate::http::registry::Scope;
use gateway_platform::{PlatformError, atomic_replace_private, hex_encode, sha256};
use rand::TryRng as _;
use schemars::JsonSchema;
use serde::Serialize;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use subtle::ConstantTimeEq as _;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
/// The file's name, in the state folder.
pub(crate) const FILE_NAME: &str = "api-keys.toml";

/// What every named key starts with.
pub(crate) const PREFIX: &str = "rvgw-";

/// How many random bytes a key holds (192 bits, 48 hexadecimal digits).
const KEY_BYTES: usize = 24;

/// How many random bytes an id holds (16 hexadecimal digits).
const ID_BYTES: usize = 8;

/// A named key's scope (E-1.17): what it may do (E-1.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ApiKeyScope")]
pub(crate) enum KeyScope {
    /// What changes nothing, and dry runs.
    Read,
    /// `read`, plus the configuration writes that stage, carrying no key.
    Stage,
    /// Everything.
    Admin,
}

impl KeyScope {
    /// Its name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Stage => "stage",
            Self::Admin => "admin",
        }
    }

    /// The scope named `text`.
    pub(crate) fn named(text: &str) -> Option<Self> {
        [Self::Read, Self::Stage, Self::Admin]
            .into_iter()
            .find(|scope| scope.name() == text)
    }

    /// The same as a route's scope.
    pub(crate) const fn scope(self) -> Scope {
        match self {
            Self::Read => Scope::Read,
            Self::Stage => Scope::Stage,
            Self::Admin => Scope::Admin,
        }
    }
}

/// One stored key.
#[derive(Clone)]
struct Entry {
    id: KeyId,
    name: String,
    hash: [u8; 32],
    hint: String,
    scope: KeyScope,
    created_at: OffsetDateTime,
    expires_at: Option<OffsetDateTime>,
    last_used_at: Option<OffsetDateTime>,
}

/// One key as the list shows it: never the key or its hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "NamedKey")]
pub(crate) struct Row {
    /// The key's id, which revokes it.
    pub(crate) id: String,
    /// The name the owner gave it.
    pub(crate) name: String,
    /// Its first 3 characters, `…` and its last 4.
    pub(crate) hint: String,
    /// When it was made (RFC 3339).
    pub(crate) created_at: String,
    /// When it stops working (RFC 3339), or null for never.
    pub(crate) expires_at: Option<String>,
    /// Whether it has expired.
    pub(crate) expired: bool,
    /// What it may do (E-1.17, E-1.18).
    pub(crate) scope: KeyScope,
    /// When it last admitted a request (RFC 3339, to the minute), or null
    /// if never.
    pub(crate) last_used_at: Option<String>,
}

/// A key just made: shown once, never logged.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct NewKey(String);

impl NewKey {
    /// The key's text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NewKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NewKey(<redacted>)")
    }
}

/// A key just made, with its row.
#[derive(Debug, Clone)]
pub(crate) struct Created {
    /// Its row, as the list will show it.
    pub(crate) row: Row,
    /// The key itself.
    pub(crate) key: NewKey,
}

/// What revoking found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Revoked {
    /// The key is gone: its name and scope, for the change log (E-1.19).
    Done(String, KeyScope),
    /// No key has that id.
    NotFound,
}

/// Why the file was not written (nothing changed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WriteError(pub(crate) String);

/// What is held: the keys, or why the file could not be read at start.
struct State {
    keys: Vec<Entry>,
    unreadable: Option<String>,
}

/// The named keys and their file.
pub(crate) struct NamedKeys {
    path: PathBuf,
    state: Mutex<State>,
    /// Held while the file is written, taken before `state`: writes run
    /// one at a time, each from the keys as they are once it holds this,
    /// so none lands out of order, and `state` is never held while the
    /// disk is slow.
    writer: Mutex<()>,
    /// How many saves run in the background, and the signal each gives
    /// when done ([`NamedKeys::wait_for_saves`]).
    saves: (Mutex<usize>, Condvar),
}

impl fmt::Debug for NamedKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NamedKeys")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl NamedKeys {
    /// The keys in the file at `path`: none when there is no file; none,
    /// and writes refused, when it cannot be read (logged).
    pub(crate) fn load(path: PathBuf) -> Self {
        let state = match self::read(&path) {
            Ok(keys) => State {
                keys,
                unreadable: None,
            },
            Err(why) => {
                tracing::warn!("{why}: no named key works until the file is fixed or removed");
                State {
                    keys: Vec::new(),
                    unreadable: Some(why),
                }
            }
        };
        Self {
            path,
            state: Mutex::new(state),
            writer: Mutex::new(()),
            saves: (Mutex::new(0), Condvar::new()),
        }
    }

    /// No keys and nowhere to write them, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self {
            path: PathBuf::new(),
            state: Mutex::new(State {
                keys: Vec::new(),
                unreadable: None,
            }),
            writer: Mutex::new(()),
            saves: (Mutex::new(0), Condvar::new()),
        }
    }

    /// What `presented` is now.
    pub(crate) fn judge(&self, presented: &[u8]) -> Named {
        self.judge_at(presented, OffsetDateTime::now_utc())
    }

    /// What `presented` is at `now`: its SHA-256 compared in constant time
    /// with every stored hash.
    pub(crate) fn judge_at(&self, presented: &[u8], now: OffsetDateTime) -> Named {
        let hash = sha256(presented);
        let state = self.state();
        let mut found = None;
        // Every stored hash is compared, whichever matches.
        for entry in &state.keys {
            if bool::from(entry.hash.ct_eq(&hash)) {
                found = Some(entry);
            }
        }
        match found {
            None => Named::Unknown,
            Some(entry) if entry.expired(now) => Named::Expired,
            Some(entry) => Named::Valid(entry.id, entry.scope.scope()),
        }
    }

    /// Every key's row now, oldest first.
    pub(crate) fn rows(&self) -> Vec<Row> {
        self.rows_at(OffsetDateTime::now_utc())
    }

    /// Every key's row at `now`, oldest first.
    pub(crate) fn rows_at(&self, now: OffsetDateTime) -> Vec<Row> {
        self.state()
            .keys
            .iter()
            .map(|entry| entry.row(now))
            .collect()
    }

    /// Makes a key named `name` with `scope` that expires at
    /// `expires_at` (never for `None`), once the file holds it.
    pub(crate) fn create(
        &self,
        name: &str,
        scope: KeyScope,
        expires_at: Option<OffsetDateTime>,
    ) -> Result<Created, WriteError> {
        let digits: [u8; KEY_BYTES] = random()?;
        let key = NewKey(format!("{PREFIX}{}", hex_encode(&digits)));
        let _writing = self.writing();
        let state = self.state();
        if let Some(why) = &state.unreadable {
            return Err(refused(why));
        }
        let id = loop {
            let text = hex_encode(&random::<ID_BYTES>()?);
            let mut id = [0u8; 16];
            id.copy_from_slice(text.as_bytes());
            if state.keys.iter().all(|entry| entry.id.0 != id) {
                break KeyId(id);
            }
        };
        let now = OffsetDateTime::now_utc();
        let entry = Entry {
            id,
            name: name.to_owned(),
            hash: sha256(key.as_str().as_bytes()),
            hint: hint(key.as_str()),
            scope,
            created_at: now.replace_nanosecond(0).unwrap_or(now),
            expires_at,
            last_used_at: None,
        };
        let mut keys = state.keys.clone();
        keys.push(entry.clone());
        drop(state);
        self::write(&self.path, &keys, true)?;
        self.state().keys.push(entry.clone());
        Ok(Created {
            row: entry.row(now),
            key,
        })
    }

    /// Revokes the key with `id`, once the file no longer holds it.
    pub(crate) fn revoke(&self, id: &str) -> Result<Revoked, WriteError> {
        let _writing = self.writing();
        let state = self.state();
        let known = state.keys.iter().find(|entry| entry.id.as_str() == id);
        let Some((name, scope)) = known.map(|entry| (entry.name.clone(), entry.scope)) else {
            // A file that could not be read refuses (never overwritten).
            if let Some(why) = &state.unreadable {
                return Err(refused(why));
            }
            return Ok(Revoked::NotFound);
        };
        let keys: Vec<Entry> = state
            .keys
            .iter()
            .filter(|entry| entry.id.as_str() != id)
            .cloned()
            .collect();
        drop(state);
        self::write(&self.path, &keys, true)?;
        self.state().keys.retain(|entry| entry.id.as_str() != id);
        Ok(Revoked::Done(name, scope))
    }

    /// Notes that the key `id` admitted a request now (E-1.17): its name,
    /// for who staged a change; it is saved off the request's path, at
    /// most once a minute ([`NamedKeys::used_at`]).
    pub(crate) fn note_use(self: &Arc<Self>, id: KeyId) -> Option<String> {
        let (name, save) = self.used_at(id, OffsetDateTime::now_utc());
        if save && let Ok(runtime) = tokio::runtime::Handle::try_current() {
            *self.pending() += 1;
            let keys = Arc::clone(self);
            drop(runtime.spawn_blocking(move || {
                keys.save_uses();
                *keys.pending() -= 1;
                keys.saves.1.notify_all();
            }));
        }
        name
    }

    /// Waits up to `limit` for the saves running in the background to end
    /// (at the stop, and before a test removes its folder); whether none
    /// is left.
    pub(crate) fn wait_for_saves(&self, limit: Duration) -> bool {
        let pending = self.pending();
        let (pending, _) = self
            .saves
            .1
            .wait_timeout_while(pending, limit, |pending| *pending > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *pending == 0
    }

    /// The count of saves running in the background.
    fn pending(&self) -> std::sync::MutexGuard<'_, usize> {
        self.saves.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that the key `id` admitted a request at `now`, kept to the
    /// minute: its name (`None` for a key revoked since), and whether the
    /// file needs saving, which it does only when the minute is new.
    pub(crate) fn used_at(&self, id: KeyId, now: OffsetDateTime) -> (Option<String>, bool) {
        let minute = now
            .replace_second(0)
            .and_then(|time| time.replace_nanosecond(0))
            .unwrap_or(now);
        let mut state = self.state();
        let Some(entry) = state.keys.iter_mut().find(|entry| entry.id == id) else {
            return (None, false);
        };
        let save = entry.last_used_at != Some(minute);
        entry.last_used_at = Some(minute);
        (Some(entry.name.clone()), save)
    }

    /// Saves when each key was last used; a failed write only logs a
    /// warning (proposed decision 4).
    pub(crate) fn save_uses(&self) {
        let _writing = self.writing();
        let keys = {
            let state = self.state();
            if state.unreadable.is_some() {
                return;
            }
            state.keys.clone()
        };
        if let Err(failed) = self::write(&self.path, &keys, false) {
            tracing::warn!(
                "when the named API keys were last used was not saved: {}",
                failed.0
            );
        }
    }

    /// The right to write the file, waiting for a write in progress.
    pub(crate) fn writing(&self) -> std::sync::MutexGuard<'_, ()> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state, even after a panic elsewhere.
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Entry {
    /// Whether it has expired at `now`.
    fn expired(&self, now: OffsetDateTime) -> bool {
        self.expires_at.is_some_and(|expires_at| expires_at <= now)
    }

    /// Its row at `now`.
    fn row(&self, now: OffsetDateTime) -> Row {
        Row {
            id: self.id.as_str().to_owned(),
            name: self.name.clone(),
            hint: self.hint.clone(),
            created_at: rfc3339(self.created_at),
            expires_at: self.expires_at.map(rfc3339),
            expired: self.expired(now),
            scope: self.scope,
            last_used_at: self.last_used_at.map(rfc3339),
        }
    }
}

/// Why nothing is written while the file could not be read at start
/// (`why`).
fn refused(why: &str) -> WriteError {
    WriteError(format!("{why}: fix or remove it, then restart the Gateway"))
}

/// The key's hint (S-2.12).
fn hint(key: &str) -> String {
    crate::settings::view::hint(Some(key)).unwrap_or_default()
}

/// `time` as RFC 3339.
fn rfc3339(time: OffsetDateTime) -> String {
    time.format(&Rfc3339).unwrap_or_default()
}

/// `bytes` from the operating system's random source.
fn random<const N: usize>() -> Result<[u8; N], WriteError> {
    let mut bytes = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| WriteError(format!("no random bytes: {error}")))?;
    Ok(bytes)
}

use serde::Deserialize;
use std::path::Path;

/// The file's opening comment.
const HEADER: &str = "# Named API keys (S-3.16), written by the Gateway: each key is kept only as\n\
                      # its SHA-256 hash. Create and revoke them from the Gateway, not here.\n\n";

/// One key as the file holds it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    id: String,
    name: String,
    sha256: String,
    hint: String,
    #[serde(default)]
    scope: Option<String>,
    created_at: String,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    last_used_at: Option<String>,
}

/// The file.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    key: Vec<Written>,
}

/// The keys in the file at `path`; none when there is none.
fn read(path: &Path) -> Result<Vec<Entry>, String> {
    let unreadable = |why: String| format!("{} cannot be read: {why}", path.display());
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(unreadable(error.to_string())),
    };
    let file: File =
        toml::from_str(&text).map_err(|error| unreadable(error.message().to_owned()))?;
    let keys: Vec<Entry> = file
        .key
        .into_iter()
        .map(entry)
        .collect::<Result<_, _>>()
        .map_err(unreadable)?;
    // Two keys with one id (a hand edit) cannot be told apart to revoke.
    for (at, entry) in keys.iter().enumerate() {
        if keys[..at].iter().any(|earlier| earlier.id == entry.id) {
            return Err(unreadable(format!(
                "two keys have the id {}",
                entry.id.as_str()
            )));
        }
    }
    Ok(keys)
}

/// Writes `keys` as the whole file at `path`, making its folder when
/// `make_folder` (a save of when keys were last used never makes one: a
/// folder removed since is not made again in the background).
fn write(path: &Path, keys: &[Entry], make_folder: bool) -> Result<(), WriteError> {
    let mut tables = toml_edit::ArrayOfTables::new();
    for entry in keys {
        tables.push(table(entry));
    }
    let mut file = toml_edit::DocumentMut::new();
    file.insert("key", toml_edit::Item::ArrayOfTables(tables));
    let failed = |error: std::io::Error| {
        WriteError(format!("{} could not be written: {error}", path.display()))
    };
    if let Some(folder) = path
        .parent()
        .filter(|folder| make_folder && !folder.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let bytes = format!("{HEADER}{file}");
    atomic_replace_private(path, bytes.as_bytes())
        .map_err(PlatformError::into_io)
        .map_err(failed)
}

/// `entry` as the file writes it: no `expires_at` for never, no
/// `last_used_at` for never used.
fn table(entry: &Entry) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    table.insert("id", toml_edit::value(entry.id.as_str()));
    table.insert("name", toml_edit::value(entry.name.as_str()));
    table.insert("sha256", toml_edit::value(hex_encode(&entry.hash)));
    table.insert("hint", toml_edit::value(entry.hint.as_str()));
    table.insert("scope", toml_edit::value(entry.scope.name()));
    table.insert("created_at", toml_edit::value(rfc3339(entry.created_at)));
    if let Some(expires_at) = entry.expires_at {
        table.insert("expires_at", toml_edit::value(rfc3339(expires_at)));
    }
    if let Some(last_used_at) = entry.last_used_at {
        table.insert("last_used_at", toml_edit::value(rfc3339(last_used_at)));
    }
    table
}

/// The entry `written` gives, or why it cannot be one.
fn entry(written: Written) -> Result<Entry, String> {
    let id: [u8; 16] = written
        .id
        .as_bytes()
        .try_into()
        .ok()
        .filter(|id: &[u8; 16]| id.iter().all(u8::is_ascii_hexdigit))
        .ok_or_else(|| format!("the id {:?} is not 16 hexadecimal digits", written.id))?;
    let hash = decode_hash(&written.sha256)
        .ok_or_else(|| format!("the key {} has no SHA-256 hash", written.id))?;
    let time = |text: &str| {
        OffsetDateTime::parse(text, &Rfc3339)
            .map_err(|_| format!("the key {}: {text:?} is not an RFC 3339 time", written.id))
    };
    let scope = match written.scope.as_deref() {
        None => KeyScope::Admin,
        Some(text) => KeyScope::named(text).ok_or_else(|| {
            format!(
                "the key {}: its scope {text:?} is not read, stage or admin",
                written.id
            )
        })?,
    };
    Ok(Entry {
        id: KeyId(id),
        created_at: time(&written.created_at)?,
        expires_at: written.expires_at.as_deref().map(time).transpose()?,
        last_used_at: written.last_used_at.as_deref().map(time).transpose()?,
        scope,
        name: written.name,
        hash,
        hint: written.hint,
    })
}

/// The 32 bytes that 64 hexadecimal digits give.
fn decode_hash(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut hash = [0u8; 32];
    for (at, pair) in bytes.chunks(2).enumerate() {
        let pair = std::str::from_utf8(pair).ok()?;
        *hash.get_mut(at)? = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(hash)
}

#[cfg(test)]
#[path = "named_keys-tests.rs"]
mod tests;
