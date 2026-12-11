//! Scan folders (S-19.15, S-19.17), only ever read: nothing in them is
//! created, written, renamed or deleted.
//!
//! The folders are `[local] scan_dirs` (each with its `subfolders`
//! switch), then the `--scan-dir` folders of this run (S-1.5), which get
//! S-19.16's steps on disk first ([`checked_on_disk`]). A folder whose
//! text names another computer or a device, or that is, or leads into,
//! another app's private folder, is skipped before any file call; every
//! link on the way is judged by its target's text first ([`followable`]).
//! The folders that exist are kept once each, by the path the disk gives
//! (S-19.1).
//!
//! In each folder, in S-19.17's order, each file found once, at most
//! [`MODELS`] models: (1) Hugging Face caches inside it (the folder itself
//! and its `hub` folder, [`hf_cache`]); (2) the Gateway's download records
//! two levels down ([`super::super::found::recorded`]); (3) the GGUF walk:
//! the folder's own files, and with `subfolders` every folder below it, at
//! most [`ENTRIES`] entries looked at, S-19.9's rules for each folder,
//! skipping the models folder; (4) LM Studio's layout one and two folders
//! down ([`lmstudio`]), also with `subfolders` off; (5) an Ollama layout
//! ([`ollama`]). Each model is named by its first file's full path, except
//! an Ollama tag (`ollama/<repo>:<tag>`); all are `added_by` `scan_folder`
//! (S-19.14). The walk never enters another app's private folder or link
//! folder, nor the Gateway's own folder of links to Ollama's files
//! ([`never_walked`]), and never follows a folder link.

use crate::library::Known;
use crate::library::disk as folder;
use crate::library::disk::FolderModel;
use crate::library::disk::Kind;
use crate::library::disk::followable;
use crate::library::disk::hf_cache;
use crate::library::disk::ollama;
use crate::library::disk::others as lmstudio;
use crate::library::disk::others::by_path;
use crate::library::disk::others::tag;
use crate::library::disk::plain;
use crate::library::normalised;
use crate::settings::folders::NETWORK;
use crate::settings::folders::early_reason;
use crate::settings::folders::early_refusal;
use crate::settings::folders::late_refusal;
use crate::settings::protected::PRIVATE_REASON;
use crate::settings::protected::is_at_or_inside;
use crate::settings::protected::is_private;
use crate::settings::protected::never_walked;
use crate::settings::protected::private_problem;
use crate::settings::protected::system_folders;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// The most models listed from one scan folder (S-19.9, S-19.17).
pub(crate) const MODELS: usize = 200;

/// The most entries the GGUF walk looks at in one scan folder (S-19.17).
pub(crate) const ENTRIES: usize = 2_000;

/// How many folders below a scan folder the GGUF walk goes, as a safety
/// net (the 2,000 entries usually end it first).
const DEPTH: usize = 64;

/// What the library calls a scan folder's model (S-19.14).
const ADDED_BY: &str = "scan_folder";

/// The name `--scan-dir` refusals give the folder's setting.
pub(crate) const COMMAND_LINE: &str = "--scan-dir";

/// Where a scan folder comes from (S-1.5, S-19.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ScanFolderSource")]
pub(crate) enum FolderSource {
    /// `[local] scan_dirs` in the settings file.
    File,
    /// `--scan-dir`, for this run only.
    CommandLine,
}

/// One scan folder (S-19.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScanDir {
    /// The folder, as placed.
    pub(crate) path: PathBuf,
    /// Whether every folder below it is searched too.
    pub(crate) subfolders: bool,
    /// The folder as written, without surrounding spaces (S-19.18).
    pub(crate) written: String,
    /// Where it comes from.
    pub(crate) source: FolderSource,
}

impl ScanDir {
    /// The `[local] scan_dirs` folder at `path`, written as placed, for the
    /// tests.
    #[cfg(test)]
    pub(crate) fn in_file(path: &Path, subfolders: bool) -> Self {
        Self {
            path: path.to_path_buf(),
            subfolders,
            written: path.to_string_lossy().into_owned(),
            source: FolderSource::File,
        }
    }

    /// Whether `path`, written one way (letter case ignored on Windows),
    /// is this folder.
    pub(crate) fn is(&self, path: &Path) -> bool {
        normalised(&self.path) == normalised(path)
    }
}

/// A model found in a scan folder, with what S-19.5 judges it by.
#[derive(Debug, Clone)]
pub(super) struct Found {
    /// The model as the library knows it.
    pub(super) known: Known,
    /// Its repo (`org/repo`), for a cache version or an Ollama tag.
    pub(super) repo: Option<String>,
    /// Its snapshot folder, for a cache version.
    pub(super) snapshot: Option<PathBuf>,
}

/// All of S-19.16's steps, in its order, for the `--scan-dir` folder
/// written `text`, placed at `placed` (`~` read, a relative folder read
/// from its base): 1 to 3 on the text, 5 and 6 on disk, 7 and 8 on the text,
/// 9 and 10 on disk, with the system's variables read through `var`. Gives
/// the folder as the disk resolves it, or the refusal's message. A link on
/// the way that may not be followed is refused with step 2's words, before
/// it is followed.
pub(crate) fn checked_on_disk(
    text: &str,
    placed: &Path,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Result<PathBuf, String> {
    checked_against(
        text,
        placed,
        FolderSource::CommandLine,
        &system_folders(var),
    )
}

/// [`checked_on_disk`] for a folder from `source`, with the system folders
/// `systems` (S-2.19): a `[local] scan_dirs` folder's step 3 message is
/// S-2.19's without its leading `local.scan_dirs (<folder>)`, which its
/// problem starts with. Needs nothing borrowed, so it can run on a thread
/// of its own (a staged folder on a slow drive).
pub(crate) fn checked_against(
    text: &str,
    placed: &Path,
    source: FolderSource,
    systems: &[PathBuf],
) -> Result<PathBuf, String> {
    let text = text.trim();
    let private = || match source {
        FolderSource::CommandLine => private_problem(COMMAND_LINE, text),
        FolderSource::File => PRIVATE_REASON.to_owned(),
    };
    let early = match source {
        FolderSource::CommandLine => early_refusal(COMMAND_LINE, text),
        FolderSource::File => early_reason(text),
    };
    if let Some(message) = early {
        return Err(message);
    }
    // A drive letter with no device now (a network drive not connected) is
    // answered from the table, never touched.
    if crate::library::browse::without_device(placed) {
        return Err("Path does not exist".to_owned());
    }
    if !followable(placed) {
        return Err(NETWORK.to_owned());
    }
    let resolved = match fs::canonicalize(placed) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("Path does not exist".to_owned());
        }
        Err(_) => return Err("Path is not readable".to_owned()),
    };
    let Some(resolved) = plain(&resolved) else {
        return Err(NETWORK.to_owned());
    };
    if is_private(&resolved) {
        return Err(private());
    }
    if !resolved.is_dir() {
        return Err("Path must be a directory, not a file".to_owned());
    }
    if let Some(message) = late_refusal(text) {
        return Err(message);
    }
    if let Some(system) = systems
        .iter()
        .find(|system| is_at_or_inside(&resolved, system))
    {
        return Err(format!("Path under {} is not allowed", system.display()));
    }
    if fs::read_dir(&resolved).is_err() {
        return Err("Path is not readable".to_owned());
    }
    Ok(resolved)
}

/// Every model in the scan folders `dirs`, in order, before S-19.3 and
/// S-19.5, skipping the models folder `models_dir` and never entering the
/// Gateway's own link folder `links`; each folder looked at with no time
/// limit (the library's own looks have one, [`super::scan_looks`]).
#[cfg(test)]
pub(super) fn found(dirs: &[ScanDir], models_dir: &Path, links: &Path) -> Vec<Found> {
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for (real, models) in dirs.iter().filter_map(|dir| look(dir, models_dir, links)) {
        if seen.insert(real) {
            all.extend(models);
        }
    }
    all
}

/// One look at the scan folder `dir`: the folder as the disk gives it and
/// its models (S-19.17), or nothing when it is not looked in (another
/// computer or a device, the Gateway's own link folder, not a folder now).
pub(super) fn look(
    dir: &ScanDir,
    models_dir: &Path,
    links: &Path,
) -> Option<(PathBuf, Vec<Found>)> {
    if !followable(&dir.path) || never_walked(&dir.path, links) {
        return None;
    }
    let real = fs::canonicalize(&dir.path)
        .ok()
        .filter(|real| real.is_dir() && !never_walked(real, links))?;
    Some((real, in_folder(dir, models_dir, links)))
}

/// The models found so far in one scan folder, and their files.
#[derive(Default)]
struct Taken {
    /// The models, in order.
    found: Vec<Found>,
    /// Every file of theirs, written one way.
    files: HashSet<String>,
}

impl Taken {
    /// Whether `path` is a file of a model already found.
    fn has(&self, path: &Path) -> bool {
        self.files.contains(&normalised(path))
    }

    /// Adds `known` with its model files, unless one is already taken. A
    /// projector is never counted: versions may share one.
    fn add(&mut self, known: Known, repo: Option<String>, snapshot: Option<PathBuf>) {
        let all = known.files.as_deref().unwrap_or_default();
        let models = if known.vision {
            all.len().saturating_sub(1)
        } else {
            all.len()
        };
        let files: Vec<String> = all
            .iter()
            .take(models)
            .map(|file| normalised(file))
            .collect();
        if files.iter().any(|file| self.files.contains(file)) {
            return;
        }
        self.files.extend(files);
        self.push(known, repo, snapshot);
    }

    /// Adds `known` whatever files it shares: two Ollama tags sharing one
    /// file are two models (S-19.1).
    fn push(&mut self, known: Known, repo: Option<String>, snapshot: Option<PathBuf>) {
        self.found.push(Found {
            known,
            repo,
            snapshot,
        });
    }

    /// Adds the model found in a folder by its first file's path.
    fn add_file(&mut self, model: &FolderModel) {
        self.add(by_path(model, ADDED_BY), None, None);
    }
}

/// The model files `files` (first file first) and `projector` as a folder
/// model of `size` bytes, when there is a first file.
fn as_folder_model(
    files: &[PathBuf],
    projector: Option<&PathBuf>,
    size: u64,
) -> Option<FolderModel> {
    let (file, parts) = files.split_first()?;
    Some(FolderModel {
        file: file.clone(),
        parts: parts.to_vec(),
        projector: projector.cloned(),
        size,
    })
}

/// The models in the scan folder `dir`, in S-19.17's order, at most
/// [`MODELS`].
fn in_folder(dir: &ScanDir, models_dir: &Path, links: &Path) -> Vec<Found> {
    let folder = dir.path.as_path();
    let mut taken = Taken::default();
    for cache in [folder.to_path_buf(), folder.join("hub")] {
        for version in hf_cache::versions(&cache) {
            let Some(model) =
                as_folder_model(&version.files, version.projector.as_ref(), version.size)
            else {
                continue;
            };
            let repo = format!("{}/{}", version.org, version.repo);
            taken.add(
                by_path(&model, ADDED_BY),
                Some(repo),
                Some(version.snapshot),
            );
        }
    }
    for version in crate::library::found::recorded(folder) {
        if let Some(model) =
            as_folder_model(&version.files, version.projector.as_ref(), version.size)
        {
            taken.add_file(&model);
        }
    }
    let mut budget = ENTRIES;
    let walk = GgufWalk {
        deeper: dir.subfolders,
        models_dir,
        links,
    };
    let mut walked = Vec::new();
    walk.folder(folder, &mut budget, &taken, &mut walked);
    for model in &walked {
        taken.add_file(model);
    }
    for model in lmstudio::models(folder, links) {
        if !is_at_or_inside(&model.file, models_dir) {
            taken.add_file(&model);
        }
    }
    for model in ollama::tags(folder, links) {
        let mut known = tag(&model);
        known.added_by = ADDED_BY;
        taken.push(known, Some(model.tag.repo.clone()), None);
    }
    taken.found.truncate(MODELS);
    for found in &mut taken.found {
        found.known.scan_folder = Some(folder.to_path_buf());
    }
    taken.found
}

/// S-19.17's GGUF walk in one scan folder.
struct GgufWalk<'a> {
    /// Whether every folder below is searched (`subfolders`).
    deeper: bool,
    /// The models folder, whose files and folders are skipped.
    models_dir: &'a Path,
    /// The Gateway's own link folder, never entered.
    links: &'a Path,
}

impl GgufWalk<'_> {
    /// The models in `top` (files `taken` already has left out) and, when
    /// deeper, in every folder below it down to [`DEPTH`] folders, depth
    /// first in name order, into `out`. Walked with a list of folders still
    /// to look at, never by calling itself.
    fn folder(&self, top: &Path, budget: &mut usize, taken: &Taken, out: &mut Vec<FolderModel>) {
        let mut pending = vec![(top.to_path_buf(), 0usize)];
        while let Some((folder, depth)) = pending.pop() {
            if is_at_or_inside(&folder, self.models_dir) {
                continue;
            }
            let listed = folder::entries(&folder, budget);
            let names: Vec<String> = folder::files(&listed)
                .into_iter()
                .filter(|name| !taken.has(&folder.join(name)))
                .collect();
            out.extend(folder::models(&folder, &names, usize::MAX));
            if !self.deeper || depth >= DEPTH {
                continue;
            }
            // Last first, so the first folder is looked at next.
            for (name, kind) in listed.iter().rev() {
                let inner = folder.join(name);
                if *kind == Kind::Folder && !never_walked(&inner, self.links) {
                    pending.push((inner, depth + 1));
                }
            }
        }
    }
}

use crate::library::Library;
use crate::library::disk::Sources;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
/// The scan folders in effect.
#[derive(Debug, Default)]
pub(crate) struct InEffect(RwLock<Lists>);

/// The scan folders, by where they come from, and all of them in order.
#[derive(Debug, Default)]
struct Lists {
    /// `[local] scan_dirs`, as the settings in effect give them.
    file: Vec<ScanDir>,
    /// The `--scan-dir` folders accepted at start-up.
    command_line: Vec<ScanDir>,
    /// The file's, then each `--scan-dir` one not already among them.
    all: Arc<Vec<ScanDir>>,
}

/// `file`, then each folder of `command_line` not already listed.
fn merged(file: &[ScanDir], command_line: &[ScanDir]) -> Vec<ScanDir> {
    let mut all = file.to_vec();
    for dir in command_line {
        if !all.iter().any(|listed| listed.is(&dir.path)) {
            all.push(dir.clone());
        }
    }
    all
}

impl InEffect {
    /// The scan folders `dirs` at start-up: the file's and the
    /// `--scan-dir` ones, told apart by their source.
    pub(crate) fn new(dirs: Vec<ScanDir>) -> Self {
        let (command_line, file): (Vec<ScanDir>, Vec<ScanDir>) = dirs
            .into_iter()
            .partition(|dir| dir.source == FolderSource::CommandLine);
        let all = Arc::new(merged(&file, &command_line));
        Self(RwLock::new(Lists {
            file,
            command_line,
            all,
        }))
    }

    /// Every scan folder in effect, in order.
    pub(crate) fn all(&self) -> Arc<Vec<ScanDir>> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner).all)
    }

    /// Takes `file` as the `[local] scan_dirs` folders; whether they
    /// changed.
    fn set_file(&self, file: Vec<ScanDir>) -> bool {
        let mut lists = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if lists.file == file {
            return false;
        }
        lists.all = Arc::new(merged(&file, &lists.command_line));
        lists.file = file;
        true
    }
}

/// The `[local] scan_dirs` folders written `texts`, each with its
/// `subfolders` switch in `switches`, placed at `placed` (S-19.15).
pub(crate) fn in_file(texts: &[String], switches: &[bool], placed: &[PathBuf]) -> Vec<ScanDir> {
    texts
        .iter()
        .zip(placed)
        .enumerate()
        .map(|(index, (text, path))| ScanDir {
            path: path.clone(),
            subfolders: switches.get(index).copied().unwrap_or(false),
            written: text.clone(),
            source: FolderSource::File,
        })
        .collect()
}

impl Library {
    /// Takes the `[local] scan_dirs` folders `file` into effect at an apply
    /// (S-19.15, S-2.9), the `--scan-dir` ones kept after them; whether
    /// the folders changed.
    pub(crate) fn set_file_scan_dirs(&self, file: Vec<ScanDir>) -> bool {
        self.scan.set_file(file)
    }

    /// Where models are looked for, with the scan folders in effect now.
    pub(crate) fn sources(&self) -> Sources {
        Sources {
            scan: self.scan.all().to_vec(),
            ..self.sources.clone()
        }
    }

    /// After an apply that changed the scan folders: brings the models
    /// found on disk up to date at once, then again each time the models'
    /// requests change while a model no longer found still answers (S-19.2),
    /// until none is left, or the Gateway stops.
    pub(crate) async fn follow_scan_change(self: Arc<Self>) {
        let mut changes = self.models.changes();
        loop {
            changes.borrow_and_update();
            if self.models.is_stopping() {
                return;
            }
            let library = Arc::clone(&self);
            let waiting = tokio::task::spawn_blocking(move || {
                library.update_now();
                library.disk.lingering()
            })
            .await;
            if !matches!(waiting, Ok(true)) {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
}

use std::collections::HashMap;
use std::fmt;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::time::Duration;
use std::time::Instant;
/// How long the library waits for one scan folder's look (decision 531).
pub(crate) const FOLDER_WAIT: Duration = Duration::from_secs(5);

/// What one look at a scan folder gives: the folder as the disk gives it
/// and its models, or nothing when it is not looked in.
pub(super) type Looked = Option<(PathBuf, Vec<Found>)>;

/// What looks at a scan folder: the folder, the models folder skipped and
/// the Gateway's own link folder never entered.
pub(super) type LookFn = Arc<dyn Fn(&ScanDir, &Path, &Path) -> Looked + Send + Sync>;

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One folder's looks.
#[derive(Default)]
struct Slot {
    /// Where its looks stand.
    state: Mutex<State>,
    /// Told each time a look of it ends.
    ended: Condvar,
}

/// Where one folder's looks stand.
#[derive(Default)]
struct State {
    /// What its last finished look found.
    last: Looked,
    /// Whether a look of it runs now.
    running: bool,
    /// How many of its looks have ended.
    ended: u64,
    /// Whether its last look was given up and none has ended since.
    slow: bool,
}

/// Ends a folder's look when dropped: what it found becomes the folder's
/// last look; a look that stopped without an answer (it panicked, or its
/// thread could not start) keeps the last one.
struct Ending {
    /// The folder's looks.
    slot: Arc<Slot>,
    /// What the look found, once it has.
    looked: Option<Looked>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let mut state = locked(&self.slot.state);
        if let Some(looked) = self.looked.take() {
            state.last = looked;
        }
        state.running = false;
        state.ended = state.ended.wrapping_add(1);
        state.slow = false;
        drop(state);
        self.slot.ended.notify_all();
    }
}

impl Slot {
    /// Starts a look of `dir` by `look` unless one runs already; gives how
    /// many looks had ended before, which tells a newer answer.
    fn start(
        self: &Arc<Self>,
        dir: &ScanDir,
        look: &LookFn,
        models_dir: &Path,
        links: &Path,
    ) -> u64 {
        let mut state = locked(&self.state);
        let before = state.ended;
        if state.running {
            return before;
        }
        state.running = true;
        drop(state);
        let ending = Ending {
            slot: Arc::clone(self),
            looked: None,
        };
        let (dir, look) = (dir.clone(), Arc::clone(look));
        let (models_dir, links) = (models_dir.to_path_buf(), links.to_path_buf());
        let started = std::thread::Builder::new()
            .name("scan-folder-look".to_owned())
            .spawn(move || {
                // The whole guard moves here, so it ends the look even if
                // the look panics.
                let mut ending = ending;
                ending.looked = Some(look(&dir, &models_dir, &links));
            });
        if let Err(error) = started {
            // The closure, and with it `ending`, is dropped: the look ends.
            tracing::warn!("a scan folder's look could not start: {error}");
        }
        before
    }

    /// What the folder's look gives by `deadline`: a look ended after
    /// `before` looks, else (given up, the folder now `slow`) the last one.
    /// A folder already `slow` whose look still runs answers at once with
    /// the last one, so a stuck folder never slows every listing.
    fn wait(&self, before: u64, deadline: Instant) -> Looked {
        let mut state = locked(&self.state);
        loop {
            if state.ended != before || state.slow {
                return state.last.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                state.slow = true;
                return state.last.clone();
            }
            state = self
                .ended
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// The scan folders' looks.
pub(crate) struct Looks {
    /// Each folder's looks, by the folder written one way.
    folders: Mutex<HashMap<String, Arc<Slot>>>,
    /// How long one folder's look is waited for.
    limit: Duration,
    /// What looks at a folder.
    look: LookFn,
}

impl fmt::Debug for Looks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Looks")
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            folders: Mutex::new(HashMap::new()),
            limit: FOLDER_WAIT,
            look: Arc::new(look),
        }
    }
}

impl Looks {
    /// Looks waited for `limit` each, made by `look`, for the tests.
    #[cfg(test)]
    pub(super) fn new(limit: Duration, look: LookFn) -> Self {
        Self {
            folders: Mutex::new(HashMap::new()),
            limit,
            look,
        }
    }

    /// How long one folder's look is waited for.
    pub(crate) fn limit(&self) -> Duration {
        self.limit
    }

    /// Whether the last look of `folder` was given up, with none ended
    /// since.
    pub(crate) fn slow(&self, folder: &Path) -> bool {
        locked(&self.folders)
            .get(&normalised(folder))
            .is_some_and(|slot| locked(&slot.state).slow)
    }

    /// Every model in the scan folders `dirs`, in order, before S-19.3 and
    /// S-19.5, skipping the models folder `models_dir` and never entering
    /// the Gateway's own link folder `links`: each folder's look, or what
    /// its last look found when this one is given up. A folder the disk
    /// gives as one already looked at is listed once.
    pub(super) fn found(&self, dirs: &[ScanDir], models_dir: &Path, links: &Path) -> Vec<Found> {
        let mut first = HashSet::new();
        let started: Vec<(Arc<Slot>, u64)> = dirs
            .iter()
            .filter(|dir| first.insert(normalised(&dir.path)))
            .map(|dir| {
                let slot = self.slot(&dir.path);
                let before = slot.start(dir, &self.look, models_dir, links);
                (slot, before)
            })
            .collect();
        self.forget_others(&first);
        let deadline = Instant::now() + self.limit;
        let mut seen = HashSet::new();
        let mut all = Vec::new();
        let mut slow = 0usize;
        for (slot, before) in started {
            let looked = slot.wait(before, deadline);
            if locked(&slot.state).slow {
                slow += 1;
            }
            if let Some((real, models)) = looked
                && seen.insert(real)
            {
                all.extend(models);
            }
        }
        if slow > 0 {
            tracing::warn!(
                "{slow} scan folder(s) did not answer within {} seconds; listing what was found there before",
                self.limit.as_secs()
            );
        }
        all
    }

    /// `folder`'s looks, made now if new.
    fn slot(&self, folder: &Path) -> Arc<Slot> {
        Arc::clone(locked(&self.folders).entry(normalised(folder)).or_default())
    }

    /// Forgets the folders no longer in effect (`kept`, written one way),
    /// except one whose look still runs.
    fn forget_others(&self, kept: &HashSet<String>) {
        locked(&self.folders)
            .retain(|folder, slot| kept.contains(folder) || locked(&slot.state).running);
    }
}

impl crate::library::Library {
    /// The same library, its scan folders looked at by `looks`, for the
    /// tests.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_scan_looks(mut self, looks: Looks) -> Self {
        self.sources.looks = Arc::new(looks);
        self
    }
}

use std::collections::hash_map::Entry;
/// How long a report waits for its folders' walks, in all.
pub(crate) const WALK_WAIT: Duration = Duration::from_secs(10);

/// One scan folder in the report (S-19.18).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "ScanFolder")]
pub(crate) struct Folder {
    /// The folder as written (without surrounding spaces).
    pub(crate) path: String,
    /// Whether every folder below it is searched too.
    pub(crate) subfolders: bool,
    /// `file` for `[local] scan_dirs`, `command_line` for `--scan-dir`.
    pub(crate) source: FolderSource,
    /// Its status, worked out now; `slow` when it was not looked at in time.
    pub(crate) status: Status,
    /// The names of the scan-folder models whose file is inside it, as the
    /// library names them (location codes for a caller with the key).
    pub(crate) models: Vec<String>,
}

/// What works a folder's status out: the folder, and whether models were
/// found in it.
pub(crate) type Walk = Arc<dyn Fn(&Path, bool) -> Status + Send + Sync>;

/// The folders whose walk runs now, written one way.
#[derive(Debug, Default)]
pub(crate) struct Walks {
    /// The folders, written one way.
    running: Arc<Mutex<HashSet<String>>>,
}

/// A folder's walk running; the folder is free again once it is dropped.
struct Claim {
    /// The folders whose walk runs.
    running: Arc<Mutex<HashSet<String>>>,
    /// This folder, written one way.
    folder: String,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.folder);
    }
}

impl Walks {
    /// The right to walk `folder`, unless a walk of it runs already.
    fn claim(&self, folder: &Path) -> Option<Claim> {
        let folder = normalised(folder);
        let fresh = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(folder.clone());
        fresh.then(|| Claim {
            running: Arc::clone(&self.running),
            folder,
        })
    }
}

/// The names of the scan-folder models of `listed` whose file (an Ollama
/// tag's blob) is inside `dir`, in the library's order. Without
/// `subfolders` a file below the folder counts only when the folder's own
/// look found it (its caches, records, LM Studio's and Ollama's layouts,
/// S-19.17) or it lies directly in the folder, never because a look of
/// another scan folder found it there.
fn models_in<'a>(dir: &ScanDir, listed: &'a [Known]) -> Vec<&'a str> {
    let folder = normalised(&dir.path);
    listed
        .iter()
        .filter(|known| known.added_by == "scan_folder")
        .filter(|known| {
            let Some(file) = known.files.as_ref().and_then(|files| files.first()) else {
                return false;
            };
            let own = known
                .scan_folder
                .as_deref()
                .is_some_and(|found_by| normalised(found_by) == folder);
            let directly = file
                .parent()
                .is_some_and(|parent| normalised(parent) == folder);
            is_at_or_inside(file, &dir.path) && (dir.subfolders || own || directly)
        })
        .map(|known| known.name.as_str())
        .collect()
}

/// How a folder's status is found in one report.
enum Look {
    /// By its own walk, running now.
    Walk(tokio::task::JoinHandle<Status>),
    /// As an earlier row's: the same folder, listed again.
    Same(usize),
    /// Not at all: the library's last look of it was given up, or a walk
    /// of it from an earlier report still runs. It reads `slow`.
    Slow,
}

impl Library {
    /// The scan folders' report (S-19.18); `paths` says whether the caller
    /// may see paths (the sign-in cookie may, the key may not, S-3.9).
    pub(crate) async fn scan_folders(self: Arc<Self>, paths: bool) -> Vec<Folder> {
        self.scan_folders_with(paths, WALK_WAIT, Arc::new(status))
            .await
    }

    /// [`Self::scan_folders`], each folder's status worked out by `walk`,
    /// each walk waited for at most the library's limit per folder, and
    /// never past `limit` in all.
    pub(crate) async fn scan_folders_with(
        self: Arc<Self>,
        paths: bool,
        limit: Duration,
        walk: Walk,
    ) -> Vec<Folder> {
        let dirs = self.scan_dirs().to_vec();
        if dirs.is_empty() {
            return Vec::new();
        }
        let listed = match self.current(Instant::now() + self.wait).await {
            Ok(listed) => listed,
            Err(reason) => {
                tracing::warn!("the scan folders' models could not be listed: {reason}");
                Vec::new()
            }
        };
        let looks = Arc::clone(&self.sources.looks);
        let deadline = tokio::time::Instant::now() + limit.min(looks.limit());
        // Every walk starts first; then all are waited for by one deadline.
        // A folder listed twice (written one way) is walked once.
        let mut first: HashMap<String, usize> = HashMap::new();
        let started: Vec<_> = dirs
            .into_iter()
            .enumerate()
            .map(|(index, dir)| {
                let models: Vec<String> = models_in(&dir, &listed)
                    .into_iter()
                    .map(|name| self.shown(name, paths))
                    .collect();
                let has_models = !models.is_empty();
                let look = match first.entry(normalised(&dir.path)) {
                    Entry::Occupied(earlier) => Look::Same(*earlier.get()),
                    Entry::Vacant(place) => {
                        place.insert(index);
                        let claim = (!looks.slow(&dir.path))
                            .then(|| self.walks.claim(&dir.path))
                            .flatten();
                        claim.map_or(Look::Slow, |claim| {
                            let walk = Arc::clone(&walk);
                            let folder = dir.path.clone();
                            Look::Walk(tokio::task::spawn_blocking(move || {
                                let _claim = claim;
                                walk(&folder, has_models)
                            }))
                        })
                    }
                };
                (dir, models, look)
            })
            .collect();
        let mut slow = 0usize;
        let mut report: Vec<Folder> = Vec::with_capacity(started.len());
        for (dir, models, look) in started {
            let status = match look {
                Look::Slow => Status::Slow,
                Look::Same(earlier) => report.get(earlier).map_or(Status::Slow, |row| row.status),
                Look::Walk(walking) => match tokio::time::timeout_at(deadline, walking).await {
                    Ok(Ok(status)) => status,
                    Ok(Err(error)) => {
                        tracing::warn!("a scan folder's walk stopped: {error}");
                        Status::Unreadable
                    }
                    Err(_) => Status::Slow,
                },
            };
            if status == Status::Slow {
                slow += 1;
            }
            report.push(Folder {
                path: dir.written,
                subfolders: dir.subfolders,
                source: dir.source,
                status,
                models,
            });
        }
        if slow > 0 {
            tracing::warn!(
                "{slow} scan folder(s) could not be looked at in time and are reported as slow"
            );
        }
        report
    }
}

use std::io;
/// The most folders opened for one status.
pub(crate) const OPENS: usize = 64;

/// How many levels below the scan folder are opened.
const LEVELS: usize = 2;

/// A scan folder's status (S-19.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ScanFolderStatus")]
pub(crate) enum Status {
    /// Everything opened.
    Ok,
    /// Gone.
    Missing,
    /// Access denied.
    PermissionDenied,
    /// Any other error.
    Unreadable,
    /// A refusal inside the folder, with models found in it.
    Partial,
    /// Not looked at in time (S-19.41): the walk ran past the report's time
    /// limit, or a walk of the folder from an earlier report still runs.
    Slow,
}

/// The Windows system errors S-19.18 reads as `missing`.
const MISSING_CODES: [i32; 11] = [2, 3, 15, 20, 21, 53, 55, 67, 161, 206, 267];

/// The Windows system errors S-19.18 reads as `permission_denied`.
const DENIED_CODES: [i32; 3] = [5, 65, 1314];

/// The status a failure to open a folder gives (S-19.18).
pub(crate) fn refusal(error: &io::Error) -> Status {
    let code = error.raw_os_error();
    if cfg!(windows) && code.is_some_and(|code| MISSING_CODES.contains(&code)) {
        Status::Missing
    } else if cfg!(windows) && code.is_some_and(|code| DENIED_CODES.contains(&code)) {
        Status::PermissionDenied
    } else {
        match error.kind() {
            io::ErrorKind::NotFound => Status::Missing,
            io::ErrorKind::PermissionDenied => Status::PermissionDenied,
            _ => Status::Unreadable,
        }
    }
}

/// One folder's entries: each name with whether it is a folder itself (a
/// link or junction to one is not).
pub(crate) type Opened = io::Result<Vec<(String, bool)>>;

/// Opens `folder` on disk, never following a link.
fn open_on_disk(folder: &Path) -> Opened {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let folder_itself = fs::symlink_metadata(entry.path())
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
        entries.push((name, folder_itself));
    }
    entries.sort_unstable();
    Ok(entries)
}

/// The status of the scan folder `folder`, in which `has_models` says
/// whether models were found.
pub(crate) fn status(folder: &Path, has_models: bool) -> Status {
    status_with(folder, has_models, &mut open_on_disk)
}

/// [`status`], each folder opened with `open`.
pub(crate) fn status_with(
    folder: &Path,
    has_models: bool,
    open: &mut dyn FnMut(&Path) -> Opened,
) -> Status {
    if is_private(folder) {
        return Status::Unreadable;
    }
    // A drive letter with no device now (a network drive not connected):
    // gone, from the table, never opened.
    if crate::library::browse::without_device(folder) {
        return Status::Missing;
    }
    let mut opens = 0;
    let top = match open(folder) {
        Ok(entries) => entries,
        Err(error) => return refusal(&error),
    };
    opens += 1;
    // Depth first: (folder, levels still to open below it).
    let mut pending: Vec<(std::path::PathBuf, usize)> = below(folder, &top, LEVELS, true);
    while let Some((inner, levels)) = pending.pop() {
        if opens >= OPENS {
            break;
        }
        if is_private(&inner) {
            continue;
        }
        opens += 1;
        match open(&inner) {
            Ok(entries) => pending.extend(below(&inner, &entries, levels, false)),
            // A folder that vanished during the walk is passed over.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                let first = refusal(&error);
                return if has_models { Status::Partial } else { first };
            }
        }
    }
    Status::Ok
}

/// The folders among `entries` of `folder` to open next, last first so the
/// first is opened first, with the levels left below each: one fewer, a
/// `snapshots` folder one more, a `hub` folder at the top as deep again.
fn below(
    folder: &Path,
    entries: &[(String, bool)],
    levels: usize,
    top: bool,
) -> Vec<(std::path::PathBuf, usize)> {
    if levels == 0 {
        return Vec::new();
    }
    entries
        .iter()
        .rev()
        .filter(|(_, folder_itself)| *folder_itself)
        .map(|(name, _)| {
            let left = if top && name == "hub" {
                LEVELS
            } else if name == "snapshots" {
                levels
            } else {
                levels.saturating_sub(1)
            };
            (folder.join(name), left)
        })
        .collect()
}

#[cfg(test)]
#[path = "scan-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "scan-scan_live-tests.rs"]
mod scan_live_tests;

#[cfg(test)]
#[path = "scan-scan_looks-tests.rs"]
mod scan_looks_tests;

#[cfg(test)]
#[path = "scan-scan_report-tests.rs"]
mod scan_report_tests;

#[cfg(test)]
#[path = "scan-scan_status-tests.rs"]
mod scan_status_tests;
