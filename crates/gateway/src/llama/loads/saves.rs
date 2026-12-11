//! The saved conversations before an idle unload and their restore at the
//! next load (S-10.18 to S-10.20).
//!
//! The files are written by the model server itself, into
//! `<home>/.runvil/runtime/llama-slots` (the folder it was told with
//! `--slot-save-path`, S-11.11): the Gateway only asks it to save and
//! restore, and deletes the files. So no file here goes through the safe
//! writer. At most one save is kept ([`Saves`]); it is deleted at every
//! load, by the unload routes, by an apply that turns keeping or idle
//! unload off, and by clearing the working files, and leftovers are
//! deleted at start-up ([`remove_leftovers`]).

use axum::http::header::CONTENT_TYPE;
use rand::TryRng as _;
use serde_json::Value;
use serde_json::json;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::SystemTime;
/// How long a model server may take to answer a save or a restore
/// (S-10.18).
pub(super) const ANSWER: Duration = Duration::from_secs(30);

/// Deletes the leftover `resume-*.bin` files directly in `folder`
/// (S-1.1 step 6, S-10.18); how many. Links and folders are left alone.
pub(crate) fn remove_leftovers(folder: &Path) -> usize {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file
            && name.starts_with("resume-")
            && Path::new(&name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("bin"))
            && fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    if removed > 0 {
        tracing::info!(
            "deleted {removed} leftover saved conversation file(s) in {}",
            folder.display()
        );
    }
    removed
}

/// A file's path and what is kept of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    size: Option<u64>,
    modified: Option<SystemTime>,
}

impl Stamp {
    /// `path` as it is now; its size too when `with_size`.
    fn of(path: &Path, with_size: bool) -> Self {
        let meta = fs::metadata(path).ok();
        Self {
            path: path.to_path_buf(),
            size: meta.as_ref().filter(|_| with_size).map(fs::Metadata::len),
            modified: meta.and_then(|meta| meta.modified().ok()),
        }
    }
}

/// What a save belongs to (S-10.18): the model, its file's path, size and
/// modification time, the program's path and modification time, the
/// command line (the port left out) and the save folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fingerprint {
    pub(super) model: String,
    file: Stamp,
    program: Stamp,
    args: Vec<OsString>,
    folder: Option<PathBuf>,
}

impl Fingerprint {
    /// The save folder its command line names.
    pub(super) fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// Of `model` started from `file` by `program` with `args`.
    pub(super) fn of(model: &str, file: &Path, program: &Path, args: &[OsString]) -> Self {
        let folder = args
            .iter()
            .rposition(|arg| arg == "--slot-save-path")
            .and_then(|at| args.get(at + 1))
            .map(PathBuf::from);
        Self {
            model: model.to_owned(),
            file: Stamp::of(file, true),
            program: Stamp::of(program, false),
            args: args.to_vec(),
            folder,
        }
    }
}

/// A slot saved, and the file it went to in the save folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) id: u32,
    pub(super) file: String,
}

/// A save kept for the next load (S-10.20).
#[derive(Debug)]
pub(super) struct Kept {
    pub(super) fingerprint: Fingerprint,
    pub(super) folder: PathBuf,
    pub(super) slots: Vec<Slot>,
}

/// Deletes the file `path` of a save; one already gone is no failure.
fn remove(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(
            "cannot delete the saved conversation {}: {error}",
            path.display()
        );
    }
}

/// Deletes the files of `slots` in `folder`.
fn remove_all(folder: &Path, slots: &[Slot]) {
    for slot in slots {
        remove(&folder.join(&slot.file));
    }
}

impl Kept {
    /// Deletes its files.
    pub(super) fn delete_files(&self) {
        remove_all(&self.folder, &self.slots);
    }
}

/// What [`Saves`] keeps under one lock: the save, and how many times it
/// was deleted or replaced, so that a save made over a stretch in which a
/// delete happened can tell.
#[derive(Debug, Default)]
struct Inner {
    kept: Option<Kept>,
    generation: u64,
}

/// The one kept save (S-10.20); one per Gateway, inside the loader.
#[derive(Debug, Default)]
pub(crate) struct Saves {
    inner: Mutex<Inner>,
}

impl Saves {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the kept save, if any; a delete for [`Saves::keep_since`].
    fn take(&self) -> Option<Kept> {
        let mut inner = self.inner();
        inner.generation += 1;
        inner.kept.take()
    }

    /// Keeps `kept`, replacing and deleting any earlier save (S-10.20).
    #[cfg(test)]
    pub(super) fn keep(&self, kept: Kept) {
        self.keep_since(kept, self.generation());
    }

    /// How many deletes and keeps there have been.
    pub(super) fn generation(&self) -> u64 {
        self.inner().generation
    }

    /// Keeps `kept`, a save begun when [`Saves::generation`] was `since`,
    /// unless a delete or a keep has happened since: that wins and `kept`'s
    /// files are deleted. A kept save replaces and deletes any earlier one
    /// (S-10.20). The token to [`Saves::withdraw`] it with.
    pub(super) fn keep_since(&self, kept: Kept, since: u64) -> Option<u64> {
        let (earlier, token) = {
            let mut inner = self.inner();
            if inner.generation != since {
                drop(inner);
                kept.delete_files();
                return None;
            }
            inner.generation += 1;
            (inner.kept.replace(kept), inner.generation)
        };
        if let Some(earlier) = earlier {
            earlier.delete_files();
        }
        Some(token)
    }

    /// Deletes the save a keep gave `token` for, unless something has
    /// happened to the kept save since.
    pub(super) fn withdraw(&self, token: u64) {
        let gone = {
            let mut inner = self.inner();
            if inner.generation != token {
                return;
            }
            inner.generation += 1;
            inner.kept.take()
        };
        if let Some(kept) = gone {
            kept.delete_files();
        }
    }

    /// Deletes the kept save, if any, whichever model it belongs to
    /// (S-10.20).
    pub(crate) fn delete(&self) {
        if let Some(kept) = self.take() {
            kept.delete_files();
        }
    }

    /// Whether a save is kept.
    pub(crate) fn is_kept(&self) -> bool {
        self.inner().kept.is_some()
    }

    /// Whether the kept save belongs to `model`.
    fn is_kept_for(&self, model: &str) -> bool {
        self.inner()
            .kept
            .as_ref()
            .is_some_and(|kept| kept.fingerprint.model == model)
    }

    /// Takes the kept save at a load of the model `now` describes whose
    /// model server answers on `port` with `key` (S-10.19): when it
    /// belongs to it and nothing changed, each slot is restored (a failure
    /// is only logged); restored or not, its files are deleted. The
    /// default embedding model's load (`own_only`) takes only a save of its
    /// own and leaves another model's where it is.
    pub(super) async fn restore(
        &self,
        now: &Fingerprint,
        (port, key): (u16, &str),
        answer: Duration,
        own_only: bool,
    ) {
        if own_only && !self.is_kept_for(&now.model) {
            return;
        }
        let Some(kept) = self.take() else {
            return;
        };
        if kept.fingerprint == *now {
            if let Ok(client) = client(answer) {
                for slot in &kept.slots {
                    restore(&client, (port, key), slot).await;
                }
            }
        } else {
            tracing::debug!(
                "model \"{}\": the saved conversations of \"{}\" are not restored: something changed",
                now.model,
                kept.fingerprint.model
            );
        }
        kept.delete_files();
    }

    /// `restore` for a load that runs on a thread of its
    /// own (`Loader::load`): the model `name` started from `file` by
    /// `program` with `args`, its model server on `port` with `key`.
    pub(crate) fn restore_blocking(
        &self,
        (name, file, program, args): (&str, &Path, &Path, &[OsString]),
        (port, key): (u16, &str),
        helper: bool,
    ) {
        if !self.is_kept() {
            return;
        }
        let now = Fingerprint::of(name, file, program, args);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        match runtime {
            Ok(runtime) => runtime.block_on(self.restore(&now, (port, key), ANSWER, helper)),
            Err(error) => {
                tracing::warn!("cannot restore saved conversations: {error}");
                self.delete();
            }
        }
    }
}

/// A client for one model server: no proxy, `answer` for each call.
fn client(answer: Duration) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(answer)
        .build()
}

/// `POST /slots/<id>?action=restore` for `slot`; a failure is only logged.
async fn restore(client: &reqwest::Client, (port, key): (u16, &str), slot: &Slot) {
    let url = format!("http://127.0.0.1:{port}/slots/{}?action=restore", slot.id);
    let sent = client
        .post(url)
        .bearer_auth(key)
        .header(CONTENT_TYPE, "application/json")
        .body(json!({"filename": slot.file}).to_string())
        .send()
        .await;
    match sent {
        Ok(reply) if reply.status().is_success() => {}
        Ok(reply) => tracing::warn!(
            "restoring slot {} failed: the model server answered {}",
            slot.id,
            reply.status()
        ),
        Err(error) => tracing::warn!("restoring slot {} failed: {error}", slot.id),
    }
}

/// The slots the model server lists at `GET /slots`, in its order; slot 0
/// when that fails (S-10.18).
async fn listed(client: &reqwest::Client, (port, key): (u16, &str)) -> Vec<u32> {
    let url = format!("http://127.0.0.1:{port}/slots");
    let body = async {
        let reply = client.get(url).bearer_auth(key).send().await.ok()?;
        if !reply.status().is_success() {
            return None;
        }
        let bytes = reply.bytes().await.ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    }
    .await;
    let ids = body.as_ref().and_then(Value::as_array).map(|slots| {
        slots
            .iter()
            .filter_map(|slot| slot.get("id")?.as_u64()?.try_into().ok())
            .collect::<Vec<u32>>()
    });
    ids.unwrap_or_else(|| vec![0])
}

/// A file name for slot `id`: `resume-<8 random hexadecimal digits>-slot<id>.bin`.
fn file_name(id: u32) -> Option<String> {
    let mut bytes = [0u8; 4];
    rand::rngs::SysRng.try_fill_bytes(&mut bytes).ok()?;
    let number = u32::from_le_bytes(bytes);
    Some(format!("resume-{number:08x}-slot{id}.bin"))
}

/// Saves the conversations of the model server on `port`, with `key`, into
/// `folder` as S-10.18 says: each slot it lists, in order, with `answer`
/// for each call; before each slot `quiet` says whether the model is still
/// unused, else saving stops; once the files total more than `max` bytes,
/// every file of this save is deleted. The slots kept.
pub(super) async fn save(
    (port, key): (u16, &str),
    folder: &Path,
    quiet: &(dyn Fn() -> bool + Sync),
    (answer, max): (Duration, u64),
) -> Vec<Slot> {
    let Ok(client) = client(answer) else {
        return Vec::new();
    };
    let mut kept: Vec<Slot> = Vec::new();
    let mut total = 0u64;
    for id in listed(&client, (port, key)).await {
        if !quiet() {
            break;
        }
        let Some(file) = file_name(id) else {
            break;
        };
        let path = folder.join(&file);
        let url = format!("http://127.0.0.1:{port}/slots/{id}?action=save");
        let sent = client
            .post(url)
            .bearer_auth(key)
            .header(CONTENT_TYPE, "application/json")
            .body(json!({"filename": file}).to_string())
            .send()
            .await;
        let Ok(reply) = sent else {
            // No answer: that slot's file goes and saving stops.
            remove(&path);
            break;
        };
        let status = reply.status();
        let Ok(bytes) = reply.bytes().await else {
            // The connection was lost, or the limit passed, in the body.
            remove(&path);
            break;
        };
        let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
        let saved = status == reqwest::StatusCode::OK
            && body
                .as_object()
                .and_then(|object| object.get("n_saved")?.as_u64())
                .is_some_and(|count| count > 0);
        if !saved {
            remove(&path);
            continue;
        }
        total = total.saturating_add(fs::metadata(&path).map_or(0, |meta| meta.len()));
        kept.push(Slot { id, file });
        if total > max {
            tracing::info!("saved conversations are over the limit of {max} bytes: none kept");
            remove_all(folder, &kept);
            return Vec::new();
        }
    }
    kept
}

use crate::library::gguf::Header;
/// 1 GiB.
pub(super) const GIB: u64 = 1_073_741_824;

/// The limit when nothing else is set: 10 GiB (S-10.21).
const DEFAULT_LIMIT: u64 = 10 * GIB;

/// The limit: `RUNVIL_SLOT_SAVE_MAX_BYTES` when it is a positive whole
/// number (`environment` is its value), else 10 GiB (S-10.21).
pub(super) fn limit(environment: Option<&str>) -> u64 {
    environment
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|bytes| *bytes > 0)
        .unwrap_or(DEFAULT_LIMIT)
}

/// Why nothing is saved for a model server started with `args` and a model
/// file with `header` (S-10.18), or `None` when it may be.
pub(super) fn not_saved(args: &[OsString], header: Option<&Header>) -> Option<&'static str> {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    if !has("--slot-save-path") {
        return Some("its model server was started without a save folder");
    }
    // The last of the two flags decides.
    let cache = args
        .iter()
        .rev()
        .find(|arg| *arg == "--cache-prompt" || *arg == "--no-cache-prompt");
    if cache.is_some_and(|arg| arg == "--no-cache-prompt") {
        return Some("its prompt cache is off");
    }
    if header.is_some_and(|header| header.sliding_window.is_some()) && !has("--swa-full") {
        return Some("its model has a sliding window and --swa-full is not on");
    }
    None
}

/// The value after the option `names` in `args`.
fn after<'a>(args: &'a [OsString], names: &[&str]) -> Option<&'a str> {
    let at = args
        .iter()
        .rposition(|arg| names.iter().any(|name| arg == name))?;
    args.get(at + 1)?.to_str()
}

/// Bytes for 32 numbers of the cache format `name`; f16 when it is not
/// known.
fn per_32(name: Option<&str>) -> u128 {
    match name {
        Some("f32") => 128,
        Some("q8_0") => 34,
        Some("q5_1") => 24,
        Some("q5_0") => 22,
        Some("q4_1") => 20,
        Some("q4_0" | "iq4_nl") => 18,
        _ => 64,
    }
}

/// The size of the model's conversation memory in bytes, from its header,
/// for the context its model server was started with (`-c`, else
/// `reported`) and its memory formats; `None` when the header or the
/// context does not give it.
pub(super) fn estimate(header: &Header, args: &[OsString], reported: Option<u32>) -> Option<u64> {
    let context = match after(args, &["-c", "--ctx-size"]) {
        Some(text) => text.parse::<u64>().ok()?,
        None => u64::from(reported?),
    };
    let heads = header.head_count.filter(|heads| *heads > 0)?;
    let cache_heads = header.head_count_kv.unwrap_or(heads);
    let width = u128::from(header.embedding_length?) / u128::from(heads) * u128::from(cache_heads);
    let formats = per_32(after(args, &["-ctk", "--cache-type-k"]))
        + per_32(after(args, &["-ctv", "--cache-type-v"]));
    let bytes = u128::from(context) * u128::from(header.block_count?) * width * formats / 32;
    if context == 0 || bytes == 0 {
        return None;
    }
    Some(u64::try_from(bytes).unwrap_or(u64::MAX))
}

/// S-10.21's checks: nothing is saved when `estimate` is above `limit`, or
/// when the drive has `free` bytes, less than the estimate plus 1 GiB (the
/// limit plus 1 GiB when the estimate is unknown); free space that cannot
/// be read lets the save go ahead. The reason, for the log.
pub(super) fn allowed(estimate: Option<u64>, limit: u64, free: Option<u64>) -> Result<(), String> {
    if let Some(estimate) = estimate
        && estimate > limit
    {
        return Err(format!(
            "the estimate of {estimate} bytes is above the limit of {limit}"
        ));
    }
    let needed = estimate.unwrap_or(limit).saturating_add(GIB);
    match free {
        Some(free) if free < needed => Err(format!(
            "the drive has {free} bytes free and {needed} are needed"
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "saves-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "saves-save_check-tests.rs"]
mod save_check_tests;
