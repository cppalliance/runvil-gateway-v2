//! The staged files beside the settings file: `gateway.toml.next`
//! and, when the edit changes the saved keys, `gateway.secrets.toml.next`
//! (the whole store as it will be after the apply, readable by its owner
//! only like the store, S-2.13), with the record of the edit (`record`).
//! Each is written whole through a temporary file renamed into place.
//! Staging writes the keys file, the record, then the staged
//! file; staging again replaces the earlier staged edit, and when it cannot
//! be written the earlier one is put back as it was. Reverting
//! deletes the staged file first, then the keys file and the record.
//! A staged edit is used only whole ([`staged_edit`]).
use crate::settings::stage::review::Who;
use gateway_platform::{PlatformError, atomic_replace_private, sha256_hex};
use gateway_secrets::RawSecret as Raw;
use gateway_secrets::SecretStore as Store;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
/// Why a staged edit cannot be used: its keys file is not the one its
/// record names (a stop while staging, or a revert cut short).
pub(in crate::settings) const INCOMPLETE: &str =
    "the staged change is incomplete: revert and stage again";

/// A staged edit: its settings file's text and its keys (`None` when it
/// changes none).
pub(in crate::settings) type StagedEdit = (String, Option<Vec<Raw>>);

/// Where staging can stop (tests), before the step named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) enum StagePoint {
    /// Writing the record (the keys file is written).
    Record,
    /// Writing the staged file (the keys file and the record are written).
    StagedFile,
}

/// `gateway.toml.next` beside the settings file `settings_file`.
pub(in crate::settings) fn next_file(settings_file: &Path) -> PathBuf {
    let mut name = settings_file
        .file_name()
        .map_or_else(OsString::new, OsString::from);
    name.push(".next");
    settings_file.with_file_name(name)
}

/// The bytes of `path`, `None` when there is no file.
fn bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Removes `path`; there being none is fine.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Stages `text` as the settings file `settings_file`, made from its text
/// `from` (recorded in [`base_file`]), and `keys` (when the edit changes
/// the saved keys) as `store`'s staged store; with no `keys`, an earlier
/// staged store is deleted; the record keeps `who` staged what.
/// The staged files written, or why not (with the file's path), the
/// earlier staged edit put back.
pub(in crate::settings) fn write_by(
    settings_file: &Path,
    store: &Store,
    (text, from): (&str, &str),
    keys: Option<&[Raw]>,
    who: &Who,
) -> Result<Vec<PathBuf>, String> {
    write_stopping(settings_file, store, (text, from), keys, (Some(who), None))
        .map(Option::unwrap_or_default)
}

/// [`write_by`] with no record of who staged it (tests).
#[cfg(test)]
pub(in crate::settings) fn write(
    settings_file: &Path,
    store: &Store,
    (text, from): (&str, &str),
    keys: Option<&[Raw]>,
) -> Result<Vec<PathBuf>, String> {
    write_stopping(settings_file, store, (text, from), keys, (None, None))
        .map(Option::unwrap_or_default)
}

/// [`write_by`]; with `stop` (tests), it ends as a stopped process would
/// before that step: `None`.
pub(in crate::settings) fn write_stopping(
    settings_file: &Path,
    store: &Store,
    (text, from): (&str, &str),
    keys: Option<&[Raw]>,
    (who, stop): (Option<&Who>, Option<StagePoint>),
) -> Result<Option<Vec<PathBuf>>, String> {
    let next = next_file(settings_file);
    let next_store = store.next_file();
    let base = base_file(settings_file);
    let cannot =
        |path: &Path, error: io::Error| format!("cannot write {}: {error}", path.display());
    let earlier = bytes(&next_store).map_err(|error| cannot(&next_store, error))?;
    let earlier_base = bytes(&base).map_err(|error| cannot(&base, error))?;
    let stored = match keys {
        Some(keys) => store
            .write_next(keys, &pairing(text))
            .map_err(gateway_secrets::SecretsError::into_io),
        None => remove(&next_store),
    };
    stored.map_err(|error| cannot(&next_store, error))?;
    let put_back = || {
        let back = match &earlier {
            Some(bytes) => store
                .restore_next(bytes)
                .map_err(gateway_secrets::SecretsError::into_io),
            None => remove(&next_store),
        };
        if let Err(back) = back {
            tracing::warn!("cannot put {} back: {back}", next_store.display());
        }
        let back = match &earlier_base {
            Some(bytes) => atomic_replace_private(&base, bytes).map_err(PlatformError::into_io),
            None => remove(&base),
        };
        if let Err(back) = back {
            tracing::warn!("cannot put {} back: {back}", base.display());
        }
    };
    if stop == Some(StagePoint::Record) {
        return Ok(None);
    }
    // The record names the keys file just written, and keeps the earlier
    // staged file's pair too, so a stop before the staged file is replaced
    // leaves that edit recorded.
    let written = match bytes(&next_store) {
        Ok(written) => written,
        Err(error) => {
            put_back();
            return Err(cannot(&next_store, error));
        }
    };
    let current = bytes(&next).ok().flatten();
    let record = base_text(
        (text, from, &keys_digest(written.as_deref())),
        who,
        earlier_base.as_deref(),
        current.as_deref(),
    );
    if let Err(error) =
        atomic_replace_private(&base, record.as_bytes()).map_err(PlatformError::into_io)
    {
        put_back();
        return Err(cannot(&base, error));
    }
    if stop == Some(StagePoint::StagedFile) {
        return Ok(None);
    }
    if let Err(error) =
        atomic_replace_private(&next, text.as_bytes()).map_err(PlatformError::into_io)
    {
        put_back();
        return Err(cannot(&next, error));
    }
    let mut staged = vec![next];
    if keys.is_some() {
        staged.push(next_store);
    }
    Ok(Some(staged))
}

/// Deletes the staged files of `settings_file` and `store`, with the record
/// of the file the edit was made from: the staged files deleted, or the
/// reason naming the files left. The staged file goes first;
/// while it stays, its keys file and record stay too.
pub(in crate::settings) fn revert(
    settings_file: &Path,
    store: &Store,
) -> Result<Vec<PathBuf>, String> {
    revert_stopping(settings_file, store, false)
}

/// [`revert`]; with `stop` (tests), it ends as a stopped process would once
/// the staged file is deleted.
pub(in crate::settings) fn revert_stopping(
    settings_file: &Path,
    store: &Store,
    stop: bool,
) -> Result<Vec<PathBuf>, String> {
    let mut deleted = Vec::new();
    let mut left = Vec::new();
    let next = next_file(settings_file);
    match fs::remove_file(&next) {
        Ok(()) => deleted.push(next.clone()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => left.push(format!("{} ({error})", next.display())),
    }
    if stop {
        return Ok(deleted);
    }
    if left.is_empty() {
        let next_store = store.next_file();
        match fs::remove_file(&next_store) {
            Ok(()) => deleted.push(next_store),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => left.push(format!("{} ({error})", next_store.display())),
        }
        let base = base_file(settings_file);
        if let Err(error) = remove(&base) {
            left.push(format!("{} ({error})", base.display()));
        }
    }
    if left.is_empty() {
        Ok(deleted)
    } else {
        Err(format!(
            "these staged files could not be deleted: {}",
            left.join(", ")
        ))
    }
}

/// The staged settings file's text, `None` when nothing is staged.
pub(in crate::settings) fn read_next(settings_file: &Path) -> Result<Option<String>, String> {
    let next = next_file(settings_file);
    match bytes(&next) {
        Ok(Some(bytes)) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| format!("{} is not UTF-8 text", next.display())),
        Ok(None) => Ok(None),
        Err(error) => Err(format!("{} cannot be read: {error}", next.display())),
    }
}

/// The digest that pairs a staged store with the staged settings file
/// `text`: SHA-256, as hexadecimal.
pub(in crate::settings) fn pairing(text: &str) -> String {
    keys_digest(Some(text.as_bytes()))
}

/// The staged edit: its settings file's text and its keys (`None` when it
/// changes none); `None` when nothing is staged. [`INCOMPLETE`] when the
/// staged keys file is not exactly the one the record names for the staged
/// file (or no record names it); why, when a file cannot be read.
pub(in crate::settings) fn staged_edit(
    settings_file: &Path,
    store: &Store,
) -> Result<Option<StagedEdit>, String> {
    let Some(text) = read_next(settings_file)? else {
        return Ok(None);
    };
    let next_store = store.next_file();
    let written = bytes(&next_store)
        .map_err(|error| format!("{} cannot be read: {error}", next_store.display()))?;
    let recorded = self::pair_for(settings_file, &text)?;
    if recorded.is_none_or(|pair| pair.keys != keys_digest(written.as_deref())) {
        return Err(INCOMPLETE.to_owned());
    }
    let keys = match written {
        None => None,
        Some(_) => match store.raw_next().map_err(|e| e.to_string())? {
            Some((keys, _)) => Some(keys),
            None => return Err(INCOMPLETE.to_owned()),
        },
    };
    Ok(Some((text, keys)))
}

/// Deletes a staged store left with no staged settings file; why, with its
/// path, when it cannot be. While a staged settings file is there, nothing
/// is deleted: an edit whose keys do not match is incomplete
/// ([`staged_edit`]), and stays for a revert.
pub(crate) fn drop_stale(settings_file: &Path, store: &Store) -> Result<(), String> {
    let next_store = store.next_file();
    if !next_store.exists() || next_file(settings_file).exists() {
        return Ok(());
    }
    tracing::warn!(
        "deleted the staged keys {}: no staged settings edit goes with them",
        next_store.display()
    );
    remove(&next_store).map_err(|error| format!("cannot delete {}: {error}", next_store.display()))
}

/// What a pair records for "no staged keys file".
pub(in crate::settings) const NO_KEYS: &str = "none";

/// One `[[edit]]` of the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::settings) struct Pair {
    /// The staged settings file's digest.
    pub(in crate::settings) staged: String,
    /// The digest of the `gateway.toml` it was made from.
    pub(in crate::settings) from: String,
    /// The staged keys file's digest, or [`NO_KEYS`].
    pub(in crate::settings) keys: String,
    /// Who staged what; `None` in a record written before it
    /// was kept.
    pub(in crate::settings) who: Option<Who>,
}

/// `gateway.toml.next.base` beside the settings file `settings_file`.
pub(in crate::settings) fn base_file(settings_file: &Path) -> PathBuf {
    let mut name = settings_file
        .file_name()
        .map_or_else(OsString::new, OsString::from);
    name.push(".next.base");
    settings_file.with_file_name(name)
}

/// The digest of a staged keys file's `bytes`, or [`NO_KEYS`] for none.
pub(in crate::settings) fn keys_digest(bytes: Option<&[u8]>) -> String {
    bytes.map_or_else(|| NO_KEYS.to_owned(), sha256_hex)
}

/// The text of the record for the staged file `text` made from `from`
/// with the keys file digest `keys`, staged as `who` says; then the pair
/// of the record `earlier` for the staged file there now (`current`), if
/// it has one.
pub(in crate::settings) fn base_text(
    (text, from, keys): (&str, &str, &str),
    who: Option<&Who>,
    earlier: Option<&[u8]>,
    current: Option<&[u8]>,
) -> String {
    let mut record =
        "# Which settings file the staged edit was made from. Written by the Gateway.\n".to_owned();
    let mut add = |pair: &Pair| {
        for (name, value) in [
            ("[[edit]]\nstaged", &pair.staged),
            ("from", &pair.from),
            ("keys", &pair.keys),
        ] {
            record.push_str(name);
            record.push_str(" = \"");
            record.push_str(value);
            record.push_str("\"\n");
        }
        if let Some(who) = &pair.who {
            record.push_str(&who.record());
        }
    };
    let staged = pairing(text);
    add(&Pair {
        staged: staged.clone(),
        from: pairing(from),
        keys: keys.to_owned(),
        who: who.cloned(),
    });
    let current = current.map(|bytes| keys_digest(Some(bytes)));
    let mut earlier = earlier.map_or_else(Vec::new, pairs).into_iter();
    // The staged file still there keeps its pair; staging that same file
    // again keeps the record as it was, so the revision does not move.
    let kept = match current {
        Some(current) if current != staged => earlier.find(|pair| pair.staged == current),
        Some(_) => earlier.find(|pair| pair.staged != staged),
        None => None,
    };
    if let Some(pair) = kept {
        add(&pair);
    }
    record
}

/// The pairs of the record `bytes`; empty when it is not valid TOML.
pub(in crate::settings) fn pairs(bytes: &[u8]) -> Vec<Pair> {
    let Some(table) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
    else {
        return Vec::new();
    };
    table
        .get("edit")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let table = item.as_table()?;
            let digest = |name: &str| table.get(name).and_then(toml::Value::as_str);
            Some(Pair {
                staged: digest("staged")?.to_owned(),
                from: digest("from")?.to_owned(),
                keys: digest("keys")?.to_owned(),
                who: Who::from_record(table),
            })
        })
        .collect()
}

/// The record's pair for the staged file `text`, `None` when there is no
/// record or none is for it; why, when the record cannot be read.
pub(in crate::settings) fn pair_for(
    settings_file: &Path,
    text: &str,
) -> Result<Option<Pair>, String> {
    let base = base_file(settings_file);
    let cannot = |why: String| format!("{} cannot be read: {why}", base.display());
    let Some(bytes) = bytes(&base).map_err(|error| cannot(error.to_string()))? else {
        return Ok(None);
    };
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .ok_or_else(|| cannot("it is not valid TOML".to_owned()))?;
    let staged = pairing(text);
    Ok(pairs(&bytes).into_iter().find(|pair| pair.staged == staged))
}

/// Whether the staged file `text` was made from the settings file's text
/// `now`, as its pair records; false when there is none. Why, when the
/// record cannot be read.
pub(in crate::settings) fn staged_from(
    settings_file: &Path,
    text: &str,
    now: &str,
) -> Result<bool, String> {
    Ok(pair_for(settings_file, text)?.is_some_and(|pair| pair.from == pairing(now)))
}

/// Who staged what in the staged file `text`, as its pair records; `None`
/// when there is no pair or it keeps none. Why, when the record cannot be
/// read.
pub(in crate::settings) fn who_for(
    settings_file: &Path,
    text: &str,
) -> Result<Option<Who>, String> {
    Ok(pair_for(settings_file, text)?.and_then(|pair| pair.who))
}

/// Deletes the record when no edit is staged; a failure is logged.
pub(in crate::settings) fn drop_lone_base(settings_file: &Path) {
    let base = base_file(settings_file);
    if next_file(settings_file).exists() {
        return;
    }
    if let Err(error) = remove(&base) {
        tracing::warn!("cannot delete {}: {error}", base.display());
    }
}

#[cfg(test)]
#[path = "files-tests.rs"]
mod tests;
