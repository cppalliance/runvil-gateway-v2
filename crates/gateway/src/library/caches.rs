//! Cache sizes, `GET /admin/caches` (S-19.36), and one Hugging Face cache
//! in detail, `GET /admin/caches/{key}` (S-19.37): the rows of S-19.33 and
//! S-19.34 (`rows`, pip's and npm's answers from `ask`, S-19.48), each
//! folder judged first (`plan`) and walked read only (`measure`,
//! S-19.35); the answers are made in `answer`, the routes in `routes`.
//!
//! Sizes are kept a minute per row and set of places, then measured again
//! when asked; `refresh` measures every row again. A row whose last
//! measuring took over 2 seconds is answered with its last size and
//! measured again in the background, with `refreshing` true (S-19.49). One
//! measuring runs per row at a time ([`Shared`]); a request waits at most
//! the library's wait, and a row not measured by then is answered with its
//! last size (0 before its first) and `refreshing` true while its
//! measuring goes on. A walk stops after [`WALK_LIMIT`]. Nothing is
//! created, written or deleted anywhere.

mod keep;
pub(crate) mod measure;

use self::measure::Env;
use self::measure::Judge;
use self::measure::Os;
use crate::library::Library;
use crate::library::browse::Place;
use crate::library::browse::drive_letter;
use crate::library::browse::finished;
use crate::library::browse::place_of;
use crate::library::shared::Outcome;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
/// How long sizes are kept (S-19.35).
pub(crate) const KEEP: Duration = Duration::from_secs(60);

/// A row whose last measuring took longer is measured in the background
/// (S-19.49).
pub(crate) const SLOW: Duration = Duration::from_secs(2);

/// The longest one row's walk goes on; past it, what was counted so far is
/// its size, and a warning is logged.
pub(crate) const WALK_LIMIT: Duration = Duration::from_secs(120);

/// How long before the request's end a breakdown's walk stops, so what was
/// counted is answered in time (S-19.37).
pub(crate) const ENTRIES_MARGIN: Duration = Duration::from_secs(1);

/// The most earlier Hugging Face cache locations read (S-2.17).
const EARLIER: usize = 16;

/// What reads the environment's variables.
pub(crate) type Variables = Arc<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// What the rows are worked out from, set at start-up.
#[derive(Clone)]
pub(crate) struct Setup {
    /// The home folder.
    pub(crate) home: PathBuf,
    /// The computer's temporary folder.
    pub(crate) temp: PathBuf,
    /// The Hugging Face cache in use (S-2.17).
    pub(crate) hf_cache: PathBuf,
    /// Whether `[hf] cache_dir` places it.
    pub(crate) hf_setting: bool,
    /// The program's own folders.
    pub(crate) own: self::measure::Own,
    /// The environment's variables.
    pub(crate) var: Variables,
    /// What asks pip and npm (S-19.48).
    pub(crate) ask: self::Ask,
    /// The system the usual folders are worked out for.
    pub(crate) os: Os,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            home: PathBuf::new(),
            temp: PathBuf::new(),
            hf_cache: PathBuf::new(),
            hf_setting: false,
            own: self::measure::Own::default(),
            var: Arc::new(|_| None),
            ask: self::nobody(),
            os: Os::current(),
        }
    }
}

impl fmt::Debug for Setup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Setup")
            .field("home", &self.home)
            .field("hf_cache", &self.hf_cache)
            .finish_non_exhaustive()
    }
}

/// One row's sizes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Measured {
    /// Its size.
    size: u64,
    /// Its entries.
    entries: u64,
    /// The bytes on the system's drive.
    system_disk: u64,
    /// What a clear would free now (S-19.34), for the program's own caches.
    clear_size: u64,
    /// The entries a clear would remove now, for the program's own caches.
    clear_entries: u64,
}

/// A row's last measuring.
#[derive(Debug, Clone)]
struct Kept {
    /// The folders measured.
    roots: Vec<PathBuf>,
    /// When it ended.
    at: Instant,
    /// How long it took.
    took: Duration,
    /// What it found.
    measured: Measured,
}

/// The last measurings, by row.
type KeptRows = Arc<Mutex<HashMap<&'static str, Kept>>>;

/// The cache sizes' state.
#[derive(Debug)]
pub(crate) struct Caches {
    setup: Setup,
    kept: KeptRows,
    jobs: crate::library::shared::Shared<&'static str, Measured>,
    /// The breakdowns under way, one per row (S-19.37).
    breakdowns: crate::library::shared::Shared<&'static str, (Vec<Entry>, bool)>,
    asked: Mutex<Option<(Instant, self::Asked)>>,
    /// Held while pip and npm are asked, so only one ask runs at a time.
    asking: Mutex<()>,
    keep: Duration,
    slow: Duration,
}

impl Default for Caches {
    fn default() -> Self {
        Self::new(Setup::default())
    }
}

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Caches {
    /// No sizes known yet, for `setup`.
    pub(crate) fn new(setup: Setup) -> Self {
        Self {
            setup,
            kept: Arc::new(Mutex::new(HashMap::new())),
            jobs: crate::library::shared::Shared::new(),
            breakdowns: crate::library::shared::Shared::new(),
            asked: Mutex::new(None),
            asking: Mutex::new(()),
            keep: KEEP,
            slow: SLOW,
        }
    }

    /// pip's and npm's answers (S-19.48): asked when `ask` and the last
    /// answers are older than a minute or `refresh`, one ask at a time; a
    /// request finding an ask under way waits for it and shares its
    /// answers. Without `ask`, the last answers, if any.
    fn asked(&self, ask: bool, refresh: bool) -> self::Asked {
        let wanted = Instant::now();
        let usable = |last: Option<(Instant, self::Asked)>| match last {
            Some((_, asked)) if !ask => Some(asked),
            Some((at, asked)) if at >= wanted || (!refresh && at.elapsed() < self.keep) => {
                Some(asked)
            }
            _ if !ask => Some(self::Asked::default()),
            _ => None,
        };
        if let Some(asked) = usable(locked(&self.asked).clone()) {
            return asked;
        }
        let _one_at_a_time = locked(&self.asking);
        if let Some(asked) = usable(locked(&self.asked).clone()) {
            return asked;
        }
        let asked = self::both(&self.setup.ask);
        *locked(&self.asked) = Some((Instant::now(), asked.clone()));
        asked
    }

    /// The Gateway's own folder of links to Ollama's files, which walks
    /// never enter (R-56).
    fn links(&self) -> PathBuf {
        crate::llama::links::folder(&self.setup.own.runtime)
    }
}

/// The measuring of `roots` for the row `key`, kept in `kept` when done;
/// for the program's own caches, `clearing` also counts what a clear would
/// remove now (S-19.34).
fn measuring(
    kept: KeptRows,
    key: &'static str,
    roots: Vec<PathBuf>,
    patterns: bool,
    (links, system): (PathBuf, Option<char>),
    clearing: Option<(Arc<Library>, Planned)>,
) -> impl FnOnce() -> Measured + Send + 'static {
    move || {
        let started = Instant::now();
        let deadline = started + WALK_LIMIT;
        let mut measured = Measured::default();
        for root in &roots {
            let walked = self::measure::walk(root, patterns, &links, deadline);
            if !walked.whole {
                tracing::warn!(
                    "measuring the cache {key} stopped after {} s; its size counts what was seen",
                    WALK_LIMIT.as_secs()
                );
            }
            measured.size = measured.size.saturating_add(walked.size);
            measured.entries = measured.entries.saturating_add(walked.entries);
            if system.is_some() && drive_letter(root) == system {
                measured.system_disk = measured.system_disk.saturating_add(walked.size);
            }
        }
        if let Some((library, plan)) = clearing {
            (measured.clear_size, measured.clear_entries) = library.clear_sizes(&plan);
        }
        locked(&kept).insert(
            key,
            Kept {
                roots,
                at: Instant::now(),
                took: started.elapsed(),
                measured,
            },
        );
        measured
    }
}

impl Library {
    /// The same library, listing the caches of `setup` (S-19.33).
    #[must_use]
    pub(crate) fn with_caches(mut self, setup: Setup) -> Self {
        self.caches = Caches::new(setup);
        self
    }

    /// The same library, keeping sizes `keep` and measuring in the
    /// background a row that took over `slow`.
    #[cfg(test)]
    pub(crate) fn with_cache_timing(mut self, keep: Duration, slow: Duration) -> Self {
        self.caches.keep = keep;
        self.caches.slow = slow;
        self
    }

    /// Whether a row is being measured, for unit tests.
    #[cfg(test)]
    pub(crate) fn measuring(&self, key: &'static str) -> bool {
        self.caches.jobs.running(&key)
    }

    /// The rows, each folder judged, and the home drive's size and free
    /// space; pip and npm asked when `ask` and their answers are older than
    /// a minute or `refresh`.
    fn plan(&self, ask: bool, refresh: bool) -> (Vec<Planned>, Option<(u64, u64)>) {
        let setup = &self.caches.setup;
        let drives = Arc::clone(&self.folders.drives);
        let local = move |place: &Path| place_of(drives.as_ref(), place) == Place::Local;
        let links = self.caches.links();
        let judge = Judge {
            local: &local,
            links: &links,
        };
        let asked = self.caches.asked(ask, refresh);
        let earlier = self::earlier(&setup.own.state.join("hf-cache-history.toml"), &judge);
        let var = |name: &str| (setup.var)(name);
        let is_folder = |path: &Path| judge.is_folder(path);
        let env = Env {
            var: &var,
            home: &setup.home,
            temp: &setup.temp,
            os: setup.os,
            hf_cache: &setup.hf_cache,
            hf_setting: setup.hf_setting,
            earlier: &earlier,
            own: &setup.own,
            asked: &asked,
            is_folder: &is_folder,
        };
        let rows = self::measure::rows(&env);
        let guard = self::guard(&env, &rows, &judge);
        let planned = rows
            .into_iter()
            .map(|row| self::planned(row, &guard, &judge))
            .collect();
        let space = [&setup.own.state, &setup.home]
            .into_iter()
            .find(|folder| judge.is_folder(folder))
            .and_then(|folder| crate::system::drive_space(folder));
        (planned, space)
    }

    /// The cache sizes (S-19.36), every row measured again when `refresh`;
    /// or why the disk work failed.
    pub(crate) async fn cache_sizes(self: Arc<Self>, refresh: bool) -> Result<Sizes, String> {
        let deadline = Instant::now() + self.wait;
        let library = Arc::clone(&self);
        let work = tokio::task::spawn_blocking(move || library.plan(true, refresh));
        let (planned, space) = finished(work, deadline).await?;
        let system = (self.caches.setup.var)("SystemDrive")
            .and_then(|drive| drive_letter(Path::new(&format!("{}\\", drive.to_string_lossy()))));
        let links = self.caches.links();
        let mut answers: Vec<Option<(Measured, bool)>> = vec![None; planned.len()];
        let mut waits = Vec::new();
        for (at, plan) in planned.iter().enumerate() {
            let key = plan.row.key;
            let last = locked(&self.caches.kept).get(key).cloned();
            let work = measuring(
                Arc::clone(&self.caches.kept),
                key,
                plan.roots.clone(),
                plan.row.patterns,
                (links.clone(), system),
                (plan.row.owner == self::measure::Owner::OwnCache)
                    .then(|| (Arc::clone(&self), plan.clone())),
            );
            match last {
                Some(last)
                    if !refresh
                        && last.roots == plan.roots
                        && last.at.elapsed() < self.caches.keep =>
                {
                    answers[at] = Some((last.measured, false));
                }
                Some(last) if last.took > self.caches.slow => {
                    let _ = self.caches.jobs.run(key, Duration::ZERO, work).await;
                    answers[at] = Some((last.measured, true));
                }
                last => {
                    let jobs = &self.caches.jobs;
                    let fallback = last.map_or_else(Measured::default, |last| last.measured);
                    waits.push(async move {
                        let outcome = jobs.run(key, crate::library::left(deadline), work).await;
                        (at, outcome, fallback)
                    });
                }
            }
        }
        for (at, outcome, fallback) in futures_util::future::join_all(waits).await {
            answers[at] = Some(match outcome {
                Outcome::Done(measured) => (measured, false),
                Outcome::TimedOut => (fallback, true),
                Outcome::Failed(reason) => {
                    tracing::warn!("measuring a cache failed: {reason}");
                    (fallback, false)
                }
            });
        }
        let mut refreshing = false;
        let caches: Vec<CacheRow> = planned
            .iter()
            .zip(answers)
            .map(|(plan, answer)| {
                let (measured, busy) = answer.unwrap_or_default();
                refreshing |= busy;
                self::answered(plan, measured)
            })
            .collect();
        Ok(self::sizes(caches, space, refreshing))
    }

    /// What is directly in the measured folders of the Hugging Face row
    /// `key` (S-19.37), largest first, then by path; `None` for another
    /// key; or why the disk work failed or ran out of time.
    pub(crate) async fn cache_entries(
        self: Arc<Self>,
        key: String,
    ) -> Result<Option<(Vec<Entry>, bool)>, String> {
        let Some(key) = self::measure::HF_KEYS
            .into_iter()
            .find(|known| *known == key)
        else {
            return Ok(None);
        };
        let deadline = Instant::now() + self.wait;
        // The walk stops a little before the request's end, so what was
        // counted is answered, marked `truncated`.
        let walk_until = deadline
            .checked_sub(ENTRIES_MARGIN)
            .unwrap_or_else(Instant::now);
        let library = Arc::clone(&self);
        let work = move || library.breakdown(key, walk_until);
        match self
            .caches
            .breakdowns
            .run(key, crate::library::left(deadline), work)
            .await
        {
            Outcome::Done(found) => Ok(Some(found)),
            Outcome::Failed(reason) => Err(reason),
            Outcome::TimedOut => Err("the disk did not answer in time".to_owned()),
        }
    }

    /// The breakdown of the Hugging Face row `key`, measured by
    /// `deadline`, and whether it ran out of time.
    fn breakdown(&self, key: &str, deadline: Instant) -> (Vec<Entry>, bool) {
        let (planned, _) = self.plan(false, false);
        let links = self.caches.links();
        let mut truncated = false;
        let mut entries: Vec<(String, PathBuf, u64)> = Vec::new();
        // A Hugging Face row's measured paths and roots go together; each
        // entry is shown under the measured path as written.
        for plan in planned.iter().filter(|plan| plan.row.key == key) {
            for (shown, root) in plan.measured_paths.iter().zip(&plan.roots) {
                let (found, whole) = self::measure::entries(root, &links, deadline);
                truncated |= !whole;
                entries.extend(
                    found
                        .into_iter()
                        .map(|(name, _, size)| (name.clone(), shown.join(&name), size)),
                );
                if truncated {
                    break;
                }
            }
        }
        entries.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
        let entries = entries
            .into_iter()
            .map(|(name, path, size)| self::entry(name, &path, size))
            .collect();
        (entries, truncated)
    }
}

use self::measure::Owner;
use schemars::JsonSchema;
use serde::Serialize;
/// One row of `GET /admin/caches` (S-19.36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
// Written in place, not as a named shape, so the page's generated types
// (`web/src/types/api.ts`) stay under 500 lines.
#[schemars(inline)]
pub(crate) struct CacheRow {
    /// The row's name.
    key: &'static str,
    /// `packages`, `compile`, `models` or `gateway`.
    group: &'static str,
    /// Whether it is only ever cleared when named.
    opt_in: bool,
    /// Its folders that are folders now, each once.
    paths: Vec<String>,
    /// The folders measured.
    measured_paths: Vec<String>,
    /// The bytes of every file below its measured folders.
    size_bytes: u64,
    /// The entries directly in its measured folders.
    entry_count: u64,
    /// For the Hugging Face rows, the bytes on the drive the system runs
    /// from; else null.
    system_disk_bytes: Option<u64>,
    /// Whether it has any folder.
    present: bool,
    /// Whether "clear" may empty it (the program's own caches only).
    clearable: bool,
    /// What a clear would remove now, in bytes.
    clear_size_bytes: u64,
    /// What a clear would remove now, in entries.
    clear_entry_count: u64,
    /// Why it is not cleared, or null.
    blocked_reason: Option<String>,
}

/// `GET /admin/caches`'s answer (S-19.36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct Sizes {
    /// The rows, in order.
    caches: Vec<CacheRow>,
    /// The sizes of the present rows, added up.
    total_bytes: u64,
    /// The clear sizes of the present, clearable rows that are not opt-in.
    clearable_bytes: u64,
    /// The free space on the drive of `<home>/.runvil`, else of the home
    /// folder; null when neither can be read.
    free_bytes: Option<u64>,
    /// That drive's size, or null.
    total_disk_bytes: Option<u64>,
    /// Whether a row is still being measured in the background.
    refreshing: bool,
}

/// One entry of `GET /admin/caches/{key}` (S-19.37).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct Entry {
    /// Its name.
    name: String,
    /// Its path.
    path: String,
    /// Its size (a folder's being its walk).
    size_bytes: u64,
}

/// One result of `POST /admin/caches/clear` (S-19.38).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct ClearResult {
    /// The cache's key.
    key: String,
    /// The bytes freed.
    freed_bytes: u64,
    /// The entries directly in its folder that were removed.
    removed_entries: u64,
    /// Why it was not cleared, each entry kept because it is in use
    /// (`<path> is in use`), and each that could not be deleted.
    errors: Vec<String>,
}

impl ClearResult {
    /// The result for `key` of `report`.
    pub(crate) fn new(key: &str, report: self::Report) -> Self {
        Self {
            key: key.to_owned(),
            freed_bytes: report.freed,
            removed_entries: report.removed,
            errors: report.errors,
        }
    }

    /// The bytes freed.
    pub(crate) fn freed(&self) -> u64 {
        self.freed_bytes
    }
}

/// `POST /admin/caches/clear`'s answer (S-19.38).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct Cleared {
    /// One result per cache named, in the order first named.
    results: Vec<ClearResult>,
    /// The bytes freed, added up.
    freed_bytes: u64,
    /// The cache sizes, measured again.
    sizes: Sizes,
}

impl Cleared {
    /// The answer of `results`, with the sizes measured again `sizes`.
    pub(crate) fn new(results: Vec<ClearResult>, sizes: Sizes) -> Self {
        let freed_bytes = results
            .iter()
            .fold(0u64, |total, result| total.saturating_add(result.freed()));
        Self {
            results,
            freed_bytes,
            sizes,
        }
    }
}

/// `planned`'s `blocked_reason` (S-19.36): a failed check, else the row's
/// own reason; none for the program's own caches.
pub(crate) fn blocked_reason(planned: &Planned) -> Option<String> {
    planned.blocked.clone().or_else(|| match planned.row.owner {
        Owner::HuggingFace => {
            Some("The Gateway never deletes from the Hugging Face cache.".to_owned())
        }
        Owner::Other => Some(
            "This cache belongs to another program; the Gateway only clears its own.".to_owned(),
        ),
        Owner::OwnKept(reason) => Some(reason.to_owned()),
        Owner::OwnCache => None,
    })
}

/// `planned`'s row of the answer, with `measured`.
pub(crate) fn answered(planned: &Planned, measured: Measured) -> CacheRow {
    let text = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect()
    };
    let row = &planned.row;
    let clearable = row.owner == Owner::OwnCache;
    let blocked_reason = blocked_reason(planned);
    CacheRow {
        key: row.key,
        group: row.group,
        opt_in: row.opt_in,
        paths: text(&planned.paths),
        measured_paths: text(&planned.measured_paths),
        size_bytes: measured.size,
        entry_count: measured.entries,
        system_disk_bytes: (row.owner == Owner::HuggingFace).then_some(measured.system_disk),
        present: !planned.paths.is_empty() || !planned.measured_paths.is_empty(),
        clearable,
        clear_size_bytes: if clearable { measured.clear_size } else { 0 },
        clear_entry_count: if clearable { measured.clear_entries } else { 0 },
        blocked_reason,
    }
}

/// The answer of `caches`, with the home drive's size and free space
/// `space` and `refreshing`: `total_bytes` adds up the present rows' sizes,
/// `clearable_bytes` the clear sizes of the present, clearable rows that
/// are not opt-in.
pub(crate) fn sizes(caches: Vec<CacheRow>, space: Option<(u64, u64)>, refreshing: bool) -> Sizes {
    let present = caches.iter().filter(|row| row.present);
    let total_bytes = present.clone().map(|row| row.size_bytes).sum();
    let clearable_bytes = present
        .filter(|row| row.clearable && !row.opt_in)
        .map(|row| row.clear_size_bytes)
        .sum();
    Sizes {
        caches,
        total_bytes,
        clearable_bytes,
        free_bytes: space.map(|(_, free)| free),
        total_disk_bytes: space.map(|(total, _)| total),
        refreshing,
    }
}

/// The breakdown's entry `name` at `path`, of `size_bytes`.
pub(crate) fn entry(name: String, path: &Path, size_bytes: u64) -> Entry {
    Entry {
        name,
        path: path.to_string_lossy().into_owned(),
        size_bytes,
    }
}

use crate::library::browse::Table;
use crate::library::disk::followable_where;
use crate::llama::place::Bounds;
use crate::llama::place::run_bounded;
use crate::settings::protected::is_at_or_inside;
use crate::settings::protected::is_private;
use std::ffi::OsStr;
use std::process::Command;
/// How long each program is given to answer (PLAN-22.md question 9).
pub(crate) const LIMIT: Duration = Duration::from_secs(5);

/// How long its output is waited for after it ends.
const GRACE: Duration = Duration::from_secs(1);

/// The most bytes of an answer read.
const MOST: u64 = 64 * 1024;

/// The two programs asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Program {
    /// `pip cache dir`.
    Pip,
    /// `npm config get cache`.
    Npm,
}

impl Program {
    /// The program's name, without an extension.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Pip => "pip",
            Self::Npm => "npm",
        }
    }

    /// The question asked.
    pub(crate) const fn args(self) -> &'static [&'static str] {
        match self {
            Self::Pip => &["cache", "dir"],
            Self::Npm => &["config", "get", "cache"],
        }
    }
}

/// What asks a program its question: its output when it answered, else
/// `None`.
pub(crate) type Ask = Arc<dyn Fn(Program) -> Option<String> + Send + Sync>;

/// The folders the two programs named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    /// pip's cache folder.
    pub(crate) pip: Option<PathBuf>,
    /// npm's cache folder (`<base>`).
    pub(crate) npm: Option<PathBuf>,
}

/// An asker that never asks: no program is run.
pub(crate) fn nobody() -> Ask {
    Arc::new(|_| None)
}

/// Both programs asked through `ask`, pip on a thread of its own, each
/// answer read as a folder ([`folder`]).
pub(crate) fn both(ask: &Ask) -> Asked {
    let pip_ask = Arc::clone(ask);
    let pip = std::thread::Builder::new()
        .name("pip cache dir".to_owned())
        .spawn(move || pip_ask(Program::Pip));
    let npm = ask(Program::Npm);
    let pip = match pip {
        Ok(thread) => thread.join().ok().flatten(),
        Err(_) => ask(Program::Pip),
    };
    Asked {
        pip: pip.as_deref().and_then(folder),
        npm: npm.as_deref().and_then(folder),
    }
}

/// The folder an answer names: its first line without surrounding spaces,
/// when that is an absolute path.
pub(crate) fn folder(answer: &str) -> Option<PathBuf> {
    let line = answer.lines().next()?.trim();
    let path = PathBuf::from(line);
    (!line.is_empty() && path.is_absolute()).then_some(path)
}

/// The file names `program` may have: on Windows `<name>.exe`, `.cmd` and
/// `.bat`, in that order; elsewhere `<name>`.
fn file_names(program: Program) -> Vec<String> {
    if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|extension| format!("{}.{extension}", program.name()))
            .collect()
    } else {
        vec![program.name().to_owned()]
    }
}

/// `program` in the first of `path`'s folders that has it; each folder
/// judged first: absolute, not another app's private folder, on this
/// computer's own drives (`local`), links on the way judged by their
/// stored targets. Nothing is run.
pub(crate) fn find(
    program: Program,
    path: Option<&OsStr>,
    local: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let names = file_names(program);
    path.into_iter()
        .flat_map(std::env::split_paths)
        .filter(|folder| {
            folder.is_absolute()
                && !is_private(folder)
                && local(folder)
                && followable_where(folder, local)
        })
        .flat_map(|folder| {
            names
                .iter()
                .map(|name| folder.join(name))
                .collect::<Vec<_>>()
        })
        .find(|candidate| followable_where(candidate, local) && candidate.is_file())
}

/// Runs `program` with `which`'s question, allowed [`LIMIT`] then stopped
/// by its handle; its output when it ended well.
fn run(program: &Path, which: Program, dir: &Path) -> Option<String> {
    let mut command = Command::new(program);
    command.args(which.args()).current_dir(dir);
    let bounds = Bounds {
        limit: LIMIT,
        grace: GRACE,
        most: MOST,
        stdout_only: true,
        tree: true,
    };
    match run_bounded(command, bounds) {
        Ok((status, output)) if status.success() => Some(output),
        Ok(_) | Err(_) => None,
    }
}

/// The real asker: each program looked for on `path` (`PATH`) with the
/// drives of `drives`, then run. Test builds run only a program inside the
/// temporary folder.
pub(crate) fn system(path: Option<OsString>, drives: Arc<dyn Table>, dir: PathBuf) -> Ask {
    Arc::new(move |which| {
        let local = |place: &Path| place_of(drives.as_ref(), place) == Place::Local;
        let program = find(which, path.as_deref(), &local)?;
        if cfg!(debug_assertions) && !may_run(&program, &std::env::temp_dir()) {
            return None;
        }
        // The folder it runs in is judged like any other place first.
        let usable = dir.is_absolute()
            && !is_private(&dir)
            && local(&dir)
            && followable_where(&dir, &local)
            && dir.is_dir();
        if !usable {
            return None;
        }
        run(&program, which, &dir)
    })
}

/// Whether a test build may run `program`: only inside the temporary
/// folder `temp`, never in another app's private folder.
fn may_run(program: &Path, temp: &Path) -> bool {
    is_at_or_inside(program, temp) && !is_private(program)
}

use self as answer;
use self::keep::Inputs;
use self::keep::Keeper;
use crate::library as known;
use crate::library::Known;
use crate::library::remove::compared;
use crate::library::remove::resolved;
/// Why `folder` (as written) may not be emptied now because of a link: the
/// first link or junction on its way from the Gateway's state folder
/// `state` down to it, `state` included, when it lies there; for another
/// folder, `folder` itself when it is a link. Each folder on the way is
/// compared with `state` by what it is (the same folder however it is
/// spelled, letter case and 8.3 names included). A folder whose text says
/// it lies in `state` while no folder on its way is `state` is refused too:
/// when the way cannot be worked out, nothing is cleared.
fn link_on_the_way(state: &Path, folder: &Path) -> Result<(), String> {
    let is_link = |path: &Path| {
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
    };
    let refused = |link: &Path| Err(format!("Cache root is a symlink: {}", link.display()));
    // Where each really leads: the same long name for the same folder.
    let real = |path: &Path| std::fs::canonicalize(path).ok().map(|real| compared(&real));
    let state_real = real(state);
    let mut first_link: Option<&Path> = None;
    for place in folder.ancestors().filter(|place| place.parent().is_some()) {
        if first_link.is_none() && is_link(place) {
            first_link = Some(place);
        }
        if state_real.is_some() && real(place) == state_real {
            return first_link.map_or(Ok(()), refused);
        }
    }
    if is_at_or_inside(folder, state) {
        return Err(format!(
            "Cache root cannot be resolved: {}",
            folder.display()
        ));
    }
    if is_link(folder) {
        return refused(folder);
    }
    Ok(())
}

impl Library {
    /// The local models: freshly read from the disk when `fresh`, else the
    /// last list read when there is one.
    fn known_now(&self, fresh: bool) -> Vec<Known> {
        if !fresh && let Some(last) = locked(&self.last).clone() {
            return last;
        }
        known::scan(&self.models_dir, &self.sources(), &self.local_models())
    }

    /// What clearing the resolved `folder` keeps, with the local models
    /// `known`.
    fn keeper_for(&self, folder: &Path, known: &[Known]) -> Keeper {
        let sources = self.sources();
        let drives = Arc::clone(&self.folders.drives);
        let local = move |place: &Path| place_of(drives.as_ref(), place) == Place::Local;
        let links = self.caches.links();
        let judge = Judge {
            local: &local,
            links: &links,
        };
        let may_touch = |path: &Path| judge.may_touch(path);
        keep::keeper(&Inputs {
            folder,
            own: &self.caches.setup.own,
            models_dir: &self.models_dir,
            sources: &sources,
            known,
            models: &self.models,
            may_touch: &may_touch,
        })
    }

    /// The folder `written` (a row's folder as written) leads to, with what
    /// clearing it keeps, checked right before it is emptied: a link or
    /// junction on its way from the state folder, a folder that no longer
    /// leads where its judged root `root` does, or one that is or lies in a
    /// place Clear never empties, refuses it with why.
    fn checked(
        &self,
        written: &Path,
        root: &Path,
        known: &[Known],
    ) -> Result<(PathBuf, Keeper), String> {
        let state = &self.caches.setup.own.state;
        link_on_the_way(state, written)?;
        let changed = || format!("Cache root cannot be resolved: {}", written.display());
        let folder = resolved(written).map_err(|_| changed())?;
        if resolved(root).map_or(true, |real| compared(&real) != compared(&folder)) {
            return Err(changed());
        }
        let keeper = self.keeper_for(&folder, known);
        match keeper.refusal(&folder, written) {
            Some(reason) => Err(reason),
            None => Ok((folder, keeper)),
        }
    }

    /// What clearing the row `plan` would remove now (S-19.34): bytes and
    /// entries; counting stops after [`WALK_LIMIT`].
    pub(crate) fn clear_sizes(&self, plan: &Planned) -> (u64, u64) {
        let known = self.known_now(false);
        let deadline = Instant::now() + WALK_LIMIT;
        plan.row
            .folders
            .iter()
            .zip(&plan.roots)
            .filter_map(|(written, root)| self.checked(written, root, &known).ok())
            .map(|(folder, keeper)| empty(&folder, &keeper, false, Some(deadline)))
            .fold((0, 0), |(size, entries), report| {
                (
                    size.saturating_add(report.freed),
                    entries.saturating_add(report.removed),
                )
            })
    }

    /// Clears the cache `key` (S-19.38), its row judged again now.
    fn clear_one(&self, key: &str, known: &mut Option<Vec<Known>>) -> Report {
        let (planned, _) = self.plan(false, false);
        let Some(plan) = planned.iter().find(|plan| plan.row.key == key) else {
            return Report::refused(format!("Unknown cache key: '{key}'"));
        };
        if plan.row.owner != Owner::OwnCache || plan.blocked.is_some() {
            let reason = answer::blocked_reason(plan).unwrap_or_default();
            tracing::info!("the cache {key} was not cleared: {reason}");
            return Report::refused(reason);
        }
        let known = known.get_or_insert_with(|| self.known_now(true));
        let mut report = Report::default();
        for (written, root) in plan.row.folders.iter().zip(&plan.roots) {
            match self.checked(written, root, known) {
                Ok((folder, keeper)) => report.add(empty(&folder, &keeper, true, None)),
                Err(reason) => {
                    tracing::info!("the cache {key} was not cleared: {reason}");
                    report.errors.push(reason);
                }
            }
        }
        report
    }

    /// Clears the caches `keys` (S-19.38), each once, in order: the results,
    /// with what each freed.
    pub(crate) fn clear_now(&self, keys: &[String]) -> Vec<answer::ClearResult> {
        let mut known: Option<Vec<Known>> = None;
        keys.iter()
            .map(|key| {
                let report = self.clear_one(key, &mut known);
                tracing::info!(
                    "cleared the cache {key}: {} bytes freed, {} entries removed, {} kept, refused or failed",
                    report.freed,
                    report.removed,
                    report.errors.len()
                );
                answer::ClearResult::new(key, report)
            })
            .collect()
    }

    /// [`Self::clear_now`] on a thread of its own, holding `holds` (loads
    /// and downloads held back) until it ends, also when the request goes
    /// away; or why the disk work stopped. Not limited in time (see the
    /// module's notes).
    pub(crate) async fn clear_caches<H: Send + 'static>(
        self: Arc<Self>,
        keys: Vec<String>,
        holds: H,
    ) -> Result<Vec<answer::ClearResult>, String> {
        self.clear_held(keys, holds, || ()).await
    }

    /// [`Self::clear_caches`], the disk work first waiting for `gate`.
    #[cfg(test)]
    pub(crate) async fn clear_caches_paused<H: Send + 'static>(
        self: Arc<Self>,
        keys: Vec<String>,
        holds: H,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Result<Vec<answer::ClearResult>, String> {
        self.clear_held(keys, holds, move || {
            let _ = gate.recv();
        })
        .await
    }

    /// [`Self::clear_caches`], `before` run first on the disk work's thread.
    async fn clear_held<H: Send + 'static>(
        self: Arc<Self>,
        keys: Vec<String>,
        holds: H,
        before: impl FnOnce() + Send + 'static,
    ) -> Result<Vec<answer::ClearResult>, String> {
        tokio::task::spawn_blocking(move || {
            // Held until the disk work ends, whatever became of the request.
            let _holds = holds;
            before();
            self.clear_now(&keys)
        })
        .await
        .map_err(|error| format!("the disk work stopped: {error}"))
    }
}

use self::keep::Why;
use self::measure::DEPTH;
use crate::library::remove::Gone;
use crate::library::remove::Refused;
use crate::library::remove::delete_entry_inside;
use crate::library::remove::measure_entry_inside;
use crate::library::remove::plain;
use crate::settings::protected::other_apps_folder;
use std::collections::HashSet;
use std::fs;
use std::io;
/// What clearing one folder did, or would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// The bytes freed.
    pub(crate) freed: u64,
    /// The entries directly in the folder removed entirely.
    pub(crate) removed: u64,
    /// Each entry kept because it is in use, and each that could not be
    /// deleted.
    pub(crate) errors: Vec<String>,
}

impl Report {
    /// `other` added to this one.
    pub(crate) fn add(&mut self, other: Self) {
        self.freed = self.freed.saturating_add(other.freed);
        self.removed = self.removed.saturating_add(other.removed);
        self.errors.extend(other.errors);
    }

    /// A report of `error` alone.
    pub(crate) fn refused(error: String) -> Self {
        Self {
            errors: vec![error],
            ..Self::default()
        }
    }
}

/// The bytes of files with several names, counted once all their names
/// went: by identity, how many went.
#[derive(Debug, Default)]
struct Shared(HashMap<(u64, u64), u64>);

impl Shared {
    /// What `gone` frees, counting a file with several names once its last
    /// name inside went.
    fn frees(&mut self, gone: Gone) -> u64 {
        let Some((id, names, size)) = gone.shared else {
            return gone.frees;
        };
        let seen = self.0.entry(id).or_insert(0);
        *seen += 1;
        if *seen == names { size } else { 0 }
    }
}

/// Empties the resolved `folder` but what `keeper` keeps (`delete`), or
/// only counts what that would remove, stopping at `deadline` when given
/// (what was counted so far then stands).
pub(crate) fn empty(
    folder: &Path,
    keeper: &Keeper,
    delete: bool,
    deadline: Option<Instant>,
) -> Report {
    let keep = |real: &Path| keeper.why(real).is_some();
    let erase = |path: &Path| {
        if delete {
            delete_entry_inside(folder, &keep, path)
        } else {
            measure_entry_inside(folder, &keep, path)
        }
    };
    let mut report = Report::default();
    let fail = |report: &mut Report, message: String| {
        tracing::warn!("clearing {}: {message}", plain(folder));
        report.errors.push(message);
    };
    let mut shared = Shared::default();
    // The folders below, in the order found (a folder before those in it),
    // and those that keep something, so stay.
    let mut folders: Vec<(PathBuf, usize)> = Vec::new();
    let mut staying: HashSet<String> = HashSet::new();
    let mut pending = vec![(folder.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        let read = match fs::read_dir(&dir) {
            Ok(read) => read,
            Err(error) => {
                fail(
                    &mut report,
                    format!("could not delete {}: {error}", plain(&dir)),
                );
                staying.insert(compared(&dir));
                continue;
            }
        };
        for entry in read.flatten() {
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                tracing::warn!(
                    "counting what clearing {} would remove stopped at its time limit",
                    plain(folder)
                );
                return report;
            }
            let path = entry.path();
            // Another app's private or link folder: never entered, never
            // deleted (S-2.19, R-56).
            if other_apps_folder(&path) {
                staying.insert(compared(&dir));
                continue;
            }
            match keeper.why(&path) {
                Some(Why::InUse) => {
                    fail(&mut report, format!("{} is in use", plain(&path)));
                    staying.insert(compared(&dir));
                    continue;
                }
                Some(Why::Kept) => {
                    staying.insert(compared(&dir));
                    continue;
                }
                None => {}
            }
            let real_folder = entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink());
            if real_folder {
                if depth < DEPTH {
                    folders.push((path.clone(), depth + 1));
                    pending.push((path, depth + 1));
                } else {
                    staying.insert(compared(&dir));
                }
                continue;
            }
            // A file, or a link or junction: deleted as itself.
            match erase(&path) {
                Ok(gone) => {
                    let frees = gone.map_or(0, |gone| shared.frees(gone));
                    report.freed = report.freed.saturating_add(frees);
                    if depth == 0 {
                        report.removed += 1;
                    }
                }
                Err(refused) => {
                    staying.insert(compared(&dir));
                    refusal(keeper, refused, &mut |message| fail(&mut report, message));
                }
            }
        }
    }
    let mut errors = Vec::new();
    let gone = remove_emptied(&folders, &mut staying, keeper, &erase, &mut |message| {
        errors.push(message);
    });
    for message in errors {
        fail(&mut report, message);
    }
    report.removed += gone;
    report
}

/// The folders found in an emptied folder, deleted when nothing in them
/// stayed, those in a folder before it: how many directly in it went.
/// `fail` hears what could not be deleted.
fn remove_emptied(
    folders: &[(PathBuf, usize)],
    staying: &mut HashSet<String>,
    keeper: &Keeper,
    erase: &dyn Fn(&Path) -> Result<Option<Gone>, Refused>,
    fail: &mut dyn FnMut(String),
) -> u64 {
    let mut removed = 0;
    for (dir, depth) in folders.iter().rev() {
        let parent = dir.parent().map_or_else(String::new, compared);
        if staying.contains(&compared(dir)) || keeper.keeps_folder(dir) {
            staying.insert(parent);
            continue;
        }
        match erase(dir) {
            Ok(_) => {
                if *depth == 1 {
                    removed += 1;
                }
            }
            Err(Refused::Failed(_, error)) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {
                staying.insert(parent);
            }
            Err(refused) => {
                staying.insert(parent);
                refusal(keeper, refused, fail);
            }
        }
    }
    removed
}

/// The error text of `refused`, given to `fail`: none for what Clear keeps
/// quietly.
fn refusal(keeper: &Keeper, refused: Refused, fail: &mut dyn FnMut(String)) {
    match refused {
        Refused::Kept(real) => {
            if keeper.why(&real) == Some(Why::InUse) {
                fail(format!("{} is in use", plain(&real)));
            }
        }
        Refused::Outside(real) => fail(format!(
            "could not delete {}: it leads outside the folder being cleared",
            plain(&real)
        )),
        Refused::Failed(path, error) => fail(format!("could not delete {}: {error}", plain(&path))),
    }
}

use self::measure as rows;
use self::measure::Guard;
use self::measure::Named;
use self::measure::Root;
use self::measure::Row;
use crate::library::disk::read_judged;
/// A row once its folders are judged.
#[derive(Debug, Clone)]
pub(crate) struct Planned {
    /// The row.
    pub(crate) row: Row,
    /// Its `paths`.
    pub(crate) paths: Vec<PathBuf>,
    /// Its `measured_paths`.
    pub(crate) measured_paths: Vec<PathBuf>,
    /// The folders to walk, as the disk names them.
    pub(crate) roots: Vec<PathBuf>,
    /// The first failed check's message.
    pub(crate) blocked: Option<String>,
}

/// The earlier Hugging Face cache locations in `history`
/// (`hf-cache-history.toml`'s `locations`, S-2.17): at most [`EARLIER`],
/// absolute paths only; none when it may not be read.
pub(crate) fn earlier(history: &Path, judge: &Judge<'_>) -> Vec<PathBuf> {
    if !judge.may_touch(history) {
        return Vec::new();
    }
    let Some(text) =
        read_judged(history, 64 * 1024).and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return Vec::new();
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    table
        .get("locations")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .take(EARLIER)
        .collect()
}

/// The places of `rows` that the checks compare with (S-19.35).
pub(crate) fn guard(env: &Env<'_>, rows: &[Row], judge: &Judge<'_>) -> Guard {
    let named = |places: Vec<PathBuf>| -> Vec<Named> {
        places
            .into_iter()
            .map(|place| Named::new(place, judge))
            .collect()
    };
    let held = rows
        .iter()
        .filter(|row| row.opt_in || row.patterns)
        .flat_map(|row| {
            row.folders
                .iter()
                .map(|folder| (row.key, Named::new(folder.clone(), judge), row.patterns))
        })
        .collect();
    Guard {
        protected: named(env.protected()),
        protected_for_own: named(env.protected_for_own()),
        program: named(env.own.all()),
        held,
    }
}

/// `row` with its folders judged; for the Hugging Face rows, the same
/// folder in every known home too, none inside another (the outer kept).
pub(crate) fn planned(row: Row, guard: &Guard, judge: &Judge<'_>) -> Planned {
    let own = row.owner.is_own();
    let mut paths: Vec<PathBuf> = Vec::new();
    // Where each shown folder really leads, so each is shown once.
    let mut shown_leads: Vec<PathBuf> = Vec::new();
    let mut found: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut blocked = None;
    let mut show = |folder: &Path, leads: PathBuf, paths: &mut Vec<PathBuf>| {
        if !shown_leads.iter().any(|known| rows::same(known, &leads)) {
            shown_leads.push(leads);
            paths.push(folder.to_path_buf());
        }
    };
    for folder in &row.folders {
        match measure::judged(folder, row.key, own, guard, judge) {
            Root::Away => {}
            Root::Blocked(shown, reason) => {
                if shown {
                    // Shown only once judged: `judged` looked at it.
                    let leads = fs::canonicalize(folder)
                        .ok()
                        .and_then(|real| crate::library::disk::plain(&real))
                        .unwrap_or_else(|| folder.clone());
                    show(folder, leads, &mut paths);
                }
                blocked.get_or_insert(reason);
            }
            Root::Folder(real) => {
                show(folder, real.clone(), &mut paths);
                if !found.iter().any(|(_, known)| rows::same(known, &real)) {
                    found.push((folder.clone(), real));
                }
            }
        }
    }
    if row.owner == Owner::HuggingFace {
        for folder in &row.also {
            if let Root::Folder(real) = measure::judged(folder, row.key, own, guard, judge)
                && !found.iter().any(|(_, known)| rows::same(known, &real))
            {
                found.push((folder.clone(), real));
            }
        }
        let all = found.clone();
        found.retain(|(_, real)| {
            !all.iter().any(|(_, other)| {
                !rows::same(other, real) && crate::settings::protected::is_at_or_inside(real, other)
            })
        });
    }
    let measured_paths = if row.owner == Owner::HuggingFace {
        found.iter().map(|(shown, _)| shown.clone()).collect()
    } else {
        paths.clone()
    };
    Planned {
        roots: found.into_iter().map(|(_, real)| real).collect(),
        row,
        paths,
        measured_paths,
        blocked,
    }
}

#[cfg(test)]
#[path = "caches-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "caches-ask-tests.rs"]
mod ask_tests;

#[cfg(test)]
#[path = "caches-clear-tests.rs"]
pub(super) mod clear_tests;

#[cfg(test)]
#[path = "caches-clear-clear-safety-tests.rs"]
mod safety_tests;

#[cfg(test)]
#[path = "caches-clear-clear-spelling-tests.rs"]
mod spelling_tests;
