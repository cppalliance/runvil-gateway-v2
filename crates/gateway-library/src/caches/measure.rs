//! Measuring a cache folder, read only: its checks in the spec's
//! order, then a walk that never follows a link or junction and never
//! enters another app's private folder or link folder, nor the Gateway's
//! own folder of links to Ollama's files.
//!
//! Before any file call a folder is judged as 22h judges every place: from
//! its text (another computer or a device, a drive letter Windows' table
//! calls another computer's or gives no device, another app's private
//! folder), then by the drive table (`local`), then each link on the way by
//! its stored target. A folder failing that is never touched and counts as
//! not there. Nothing is created, written or deleted.

use crate::disk::followable_where;
use crate::disk::plain;
use gateway_platform::PathPolicy;
#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::collections::HashSet;
use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::time::Instant;
/// The deepest a walk goes below a folder.
pub(crate) const DEPTH: usize = 64;

/// What judges a place before it is touched.
pub(crate) struct Judge<'a> {
    /// Whether a full path is on one of this computer's own drives, judged
    /// without touching it.
    pub(crate) local: &'a dyn Fn(&Path) -> bool,
    /// The Gateway's own folder of links to Ollama's files.
    pub(crate) links: &'a Path,
}

impl Judge<'_> {
    /// Whether `path` may be looked at: absolute, not in a folder walks
    /// never enter, on this computer's own drives, every link on the way
    /// judged by its stored target first.
    pub(crate) fn may_touch(&self, path: &Path) -> bool {
        path.is_absolute()
            && !PathPolicy::never_walked(path, self.links)
            && (self.local)(path)
            && followable_where(path, self.local)
    }

    /// Whether `path` is a folder now, looked at only when it may be.
    pub(crate) fn is_folder(&self, path: &Path) -> bool {
        self.may_touch(path) && path.is_dir()
    }
}

/// A place as written, with the forms it is compared in: as written and,
/// when it is there, as the disk names it.
#[derive(Debug, Clone)]
pub(crate) struct Named {
    /// As written, for messages.
    pub(crate) shown: PathBuf,
    /// Its forms.
    forms: Vec<PathBuf>,
}

impl Named {
    /// `shown`, also as the disk names it when it may be looked at.
    pub(crate) fn new(shown: PathBuf, judge: &Judge<'_>) -> Self {
        let mut forms = vec![shown.clone()];
        if judge.may_touch(&shown)
            && let Some(real) = fs::canonicalize(&shown).ok().and_then(|real| plain(&real))
        {
            forms.push(real);
        }
        Self { shown, forms }
    }

    /// Whether `path` is this place.
    fn is(&self, path: &Path) -> bool {
        self.forms.iter().any(|form| {
            PathPolicy::is_at_or_inside(path, form) && PathPolicy::is_at_or_inside(form, path)
        })
    }

    /// Whether `path` is inside this place, not the place itself.
    fn holds(&self, path: &Path) -> bool {
        !self.is(path)
            && self
                .forms
                .iter()
                .any(|form| PathPolicy::is_at_or_inside(path, form))
    }

    /// Whether this place is `folder` or inside it.
    fn within(&self, folder: &Path) -> bool {
        self.forms
            .iter()
            .any(|form| PathPolicy::is_at_or_inside(form, folder))
    }
}

/// What a folder is compared with.
#[derive(Debug, Clone, Default)]
pub(crate) struct Guard {
    /// The protected places, for other programs' and Hugging Face rows.
    pub(crate) protected: Vec<Named>,
    /// The home folder and the known Hugging Face homes, for the program's
    /// own rows.
    pub(crate) protected_for_own: Vec<Named>,
    /// The program's folders.
    pub(crate) program: Vec<Named>,
    /// The folders of the opt-in and pattern-limited rows: the row's key,
    /// the folder, and whether it is matplotlib's.
    pub(crate) held: Vec<(&'static str, Named, bool)>,
}

/// A folder judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Root {
    /// Never looked at, or not there: left out.
    Away,
    /// Refused by a check: whether it is a folder now (shown in `paths`),
    /// and the check's message.
    Blocked(bool, String),
    /// It passed every check: where it really leads.
    Folder(PathBuf),
}

/// Whether the resolved `path` is less than two folders deep.
fn too_close(path: &Path) -> bool {
    path.components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .count()
        < 2
}

/// `folder`, a folder of the row `key`, judged in S-19.35's order; `own`
/// for the program's own rows, checked only against the home folder and
/// the known Hugging Face homes.
pub(crate) fn judged(
    folder: &Path,
    key: &str,
    own: bool,
    guard: &Guard,
    judge: &Judge<'_>,
) -> Root {
    let p = folder.display();
    // Another app's private folder or link folder, from the text: left out.
    if PathPolicy::is_private(folder) || PathPolicy::never_walked(folder, judge.links) {
        return Root::Away;
    }
    if !folder.is_absolute() {
        return Root::Blocked(false, format!("Cache root is not an absolute path: {p}"));
    }
    // Another computer, a device, a drive with no device, a link on the
    // way that may not be followed: never touched.
    if !judge.may_touch(folder) {
        return Root::Away;
    }
    let meta = match fs::symlink_metadata(folder) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Root::Away,
        Err(_) => {
            return Root::Blocked(false, format!("Cache root cannot be resolved: {p}"));
        }
    };
    if meta.file_type().is_symlink() {
        // A folder now only when, its target judged above, it leads to one.
        return Root::Blocked(folder.is_dir(), format!("Cache root is a symlink: {p}"));
    }
    let shown = meta.is_dir();
    let Some(real) = fs::canonicalize(folder).ok().and_then(|real| plain(&real)) else {
        return Root::Blocked(shown, format!("Cache root cannot be resolved: {p}"));
    };
    if PathPolicy::is_private(&real)
        || PathPolicy::never_walked(&real, judge.links)
        || !(judge.local)(&real)
    {
        return Root::Away;
    }
    if too_close(&real) {
        return Root::Blocked(
            shown,
            format!("Cache root is too close to the filesystem root: {p}"),
        );
    }
    if !shown {
        return Root::Blocked(false, format!("Cache root is not a directory: {p}"));
    }
    match compared(folder, &real, key, own, guard) {
        Some(reason) => Root::Blocked(true, reason),
        None => Root::Folder(real),
    }
}

/// The last checks of S-19.35 for the folder `folder` of the row `key`,
/// leading to `real`: the message of the first that fails, if any. A
/// protected place; one inside it; for other programs' and Hugging Face
/// rows, inside one of the program's folders, or holding another opt-in or
/// pattern-limited row's folder.
fn compared(folder: &Path, real: &Path, key: &str, own: bool, guard: &Guard) -> Option<String> {
    let p = folder.display();
    let both = [folder, real];
    let protected = if own {
        &guard.protected_for_own
    } else {
        &guard.protected
    };
    if protected
        .iter()
        .any(|place| both.iter().any(|path| place.is(path)))
    {
        return Some(format!("Refusing to delete a protected location: {p}"));
    }
    if let Some(place) = protected
        .iter()
        .find(|place| both.iter().any(|path| place.within(path)))
    {
        return Some(format!(
            "Refusing to empty {p}: it contains the protected location {}",
            place.shown.display()
        ));
    }
    if own {
        return None;
    }
    if let Some(place) = guard
        .program
        .iter()
        .find(|place| both.iter().any(|path| place.holds(path)))
    {
        return Some(format!(
            "Refusing to empty {p}: it sits inside the protected folder {}",
            place.shown.display()
        ));
    }
    let held = guard
        .held
        .iter()
        .filter(|(other, ..)| *other != key)
        .find(|(_, place, _)| both.iter().any(|path| place.within(path)))?;
    Some(match held {
        (_, place, true) => format!(
            "Refusing to empty {p}: it holds the matplotlib cache {}",
            place.shown.display()
        ),
        (_, place, false) => format!(
            "Refusing to empty {p}: it holds the opt-in cache {}, which is only ever cleared when it is asked for by name",
            place.shown.display()
        ),
    })
}

/// What a walk counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Walked {
    /// The bytes of every file below.
    pub(crate) size: u64,
    /// The entries directly in the folder (that match the row's patterns).
    pub(crate) entries: u64,
    /// Whether it ended before its deadline.
    pub(crate) whole: bool,
}

/// Whether an entry named `name`, directly in matplotlib's folder, is
/// matplotlib's cache: `fontlist-*.json`, `tex.cache`, `ttfcache`.
pub(crate) fn matplotlib_entry(name: &str) -> bool {
    name == "tex.cache"
        || name == "ttfcache"
        || (name.starts_with("fontlist-")
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "json"))
}

/// Hard-link bookkeeping shared across all folders of one measuring
/// (S-19.35, S-19.37). On Windows every file counts, so nothing is kept.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// Non-Hugging Face rows: `(device, inode) -> (nlink, seen)`.
    #[cfg(unix)]
    names: HashMap<(u64, u64), (u64, u64)>,
    /// Hugging Face rows and breakdowns: hard-linked files already counted.
    #[cfg(unix)]
    counted: HashSet<(u64, u64)>,
    /// Whether a hard-linked file counts on first sight (Hugging Face rows
    /// and breakdowns) rather than once all its names were seen.
    #[cfg(unix)]
    first: bool,
}

impl Seen {
    /// For a non-Hugging Face row: a hard-linked file counts once all its
    /// names were seen, so a link outside the walked folders counts 0.
    #[must_use]
    pub(crate) fn all_names() -> Self {
        Self::default()
    }

    /// For a Hugging Face row or a breakdown: each file counts once, on its
    /// first sighting.
    #[must_use]
    pub(crate) fn once() -> Self {
        #[cfg(unix)]
        {
            Self {
                first: true,
                ..Self::default()
            }
        }
        #[cfg(not(unix))]
        {
            Self::default()
        }
    }

    /// The bytes `meta` contributes on this sighting.
    fn count(&mut self, meta: &fs::Metadata) -> u64 {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let names = meta.nlink();
            if names <= 1 {
                return meta.len();
            }
            let id = (meta.dev(), meta.ino());
            if self.first {
                return if self.counted.insert(id) {
                    meta.len()
                } else {
                    0
                };
            }
            let entry = self.names.entry(id).or_insert((names, 0));
            entry.1 = entry.1.saturating_add(1);
            if entry.1 == entry.0 { meta.len() } else { 0 }
        }
        #[cfg(not(unix))]
        {
            let _ = self;
            meta.len()
        }
    }
}

/// Walks the folder `root` by `deadline`: with `patterns`, only matplotlib's
/// entries directly in it count. Links and junctions are counted as
/// entries but never followed; folders walks never enter (`links` is the
/// Gateway's own link folder) are left out; at most [`DEPTH`] folders down.
pub(crate) fn walk(
    root: &Path,
    patterns: bool,
    links: &Path,
    deadline: Instant,
    seen: &mut Seen,
) -> Walked {
    let mut walked = Walked {
        whole: true,
        ..Walked::default()
    };
    let mut pending: Vec<(PathBuf, usize)> = Vec::new();
    let Ok(top) = fs::read_dir(root) else {
        return walked;
    };
    // The time limit is looked at before every entry, not only between
    // folders: one folder can hold very many.
    for entry in top.flatten() {
        if Instant::now() >= deadline {
            walked.whole = false;
            return walked;
        }
        if patterns && !matplotlib_entry(&entry.file_name().to_string_lossy()) {
            continue;
        }
        if let Some(size) = counted(&entry, links, &mut pending, 1, seen) {
            walked.entries += 1;
            walked.size = walked.size.saturating_add(size);
        }
    }
    while let Some((folder, depth)) = pending.pop() {
        let Ok(read) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in read.flatten() {
            if Instant::now() >= deadline {
                walked.whole = false;
                return walked;
            }
            if let Some(size) = counted(&entry, links, &mut pending, depth + 1, seen) {
                walked.size = walked.size.saturating_add(size);
            }
        }
    }
    walked
}

/// The entry `entry`'s own size, `depth` folders below the walk's folder:
/// a file's length; 0 for a link or junction (never followed) and for a
/// folder, which is put in `pending` to be walked when not deeper than
/// [`DEPTH`]; `None` for a folder walks never enter.
fn counted(
    entry: &fs::DirEntry,
    links: &Path,
    pending: &mut Vec<(PathBuf, usize)>,
    depth: usize,
    seen: &mut Seen,
) -> Option<u64> {
    let Ok(kind) = entry.file_type() else {
        return Some(0);
    };
    let path = entry.path();
    if kind.is_symlink() {
        Some(0)
    } else if kind.is_dir() {
        if PathPolicy::never_walked(&path, links) {
            return None;
        }
        if depth <= DEPTH {
            pending.push((path, depth));
        }
        Some(0)
    } else {
        Some(entry.metadata().map_or(0, |meta| seen.count(&meta)))
    }
}

/// Every entry directly in the folder `root` but links, junctions and
/// folders walks never enter: its name, path and size (a folder's being
/// its walk), by `deadline`. Entries are measured in name order so which
/// sibling a hard-linked file counts under is deterministic.
pub(crate) fn entries(root: &Path, links: &Path, deadline: Instant, seen: &mut Seen) -> Listed {
    let Ok(read) = fs::read_dir(root) else {
        return (Vec::new(), true);
    };
    let mut entries: Vec<fs::DirEntry> = read.flatten().collect();
    entries.sort_by_cached_key(fs::DirEntry::file_name);
    let mut found = Vec::new();
    for entry in entries {
        if Instant::now() >= deadline {
            return (found, false);
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_symlink() || (kind.is_dir() && PathPolicy::never_walked(&path, links)) {
            continue;
        }
        let size = if kind.is_dir() {
            let walked = walk(&path, false, links, deadline, seen);
            if !walked.whole {
                found.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    path,
                    walked.size,
                ));
                return (found, false);
            }
            walked.size
        } else {
            entry.metadata().map_or(0, |meta| seen.count(&meta))
        };
        found.push((entry.file_name().to_string_lossy().into_owned(), path, size));
    }
    (found, true)
}

/// The entries directly in a folder (name, path, size), and whether they
/// were all measured before the deadline.
pub(crate) type Listed = (Vec<(String, PathBuf, u64)>, bool);

use std::ffi::OsString;

use crate::caches::Asked;

/// Environment variable names controlling cache locations.
pub const VARIABLES: &[&str] = &[
    "UV_CACHE_DIR",
    "PIP_CACHE_DIR",
    "npm_config_cache",
    "NPM_CONFIG_CACHE",
    "BUN_INSTALL_CACHE_DIR",
    "TORCHINDUCTOR_CACHE_DIR",
    "TORCH_EXTENSIONS_DIR",
    "TRITON_CACHE_DIR",
    "CUDA_CACHE_PATH",
    "NUMBA_CACHE_DIR",
    "MPLCONFIGDIR",
    "VLLM_CACHE_ROOT",
    "HF_XET_CACHE",
    "HF_ASSETS_CACHE",
    "HF_DATASETS_CACHE",
    "HF_HOME",
    "LOCALAPPDATA",
    "APPDATA",
    "XDG_CACHE_HOME",
];

/// The Hugging Face rows, the only ones with a breakdown.
pub(crate) const HF_KEYS: [&str; 4] = ["hf_xet", "hf_assets", "hf_datasets", "hf_hub"];

/// Ordered cache row keys accepted by `POST /admin/caches/clear`.
pub const KEYS: [&str; 19] = [
    "uv",
    "pip",
    "npm",
    "bun",
    "torch_inductor",
    "torch_extensions",
    "triton",
    "cuda",
    "numba",
    "matplotlib",
    "vllm",
    "hf_xet",
    "hf_assets",
    "hf_datasets",
    "hf_hub",
    "gateway_models",
    "gateway_runtime",
    "gateway_llama_cpp",
    "gateway_logs",
];

/// Host operating system layout used for standard developer cache directories.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Windows.
    Windows,
    /// macOS.
    Mac,
    /// Linux and other Unix-like platforms.
    Other,
}

impl Os {
    /// Host operating system of this build.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Other
        }
    }
}

/// Whose a row is, which decides `clearable` and `blocked_reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// Another program's cache.
    Other,
    /// A Hugging Face row.
    HuggingFace,
    /// One of the program's own caches (`gateway_runtime`, `gateway_models`).
    OwnCache,
    /// One of the program's own folders that is never cleared, with why.
    OwnKept(&'static str),
}

impl Owner {
    /// Whether the row is one of the program's own.
    pub(crate) const fn is_own(self) -> bool {
        matches!(self, Self::OwnCache | Self::OwnKept(_))
    }
}

/// One row, before it is measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// Its `key`.
    pub(crate) key: &'static str,
    /// Its `group`.
    pub(crate) group: &'static str,
    /// Whether it is only cleared when named.
    pub(crate) opt_in: bool,
    /// Its own folders, in order.
    pub(crate) folders: Vec<PathBuf>,
    /// For the Hugging Face rows, the same folder in every known Hugging
    /// Face home; empty for the others.
    pub(crate) also: Vec<PathBuf>,
    /// Whose it is.
    pub(crate) owner: Owner,
    /// Whether only matplotlib's own entries count (its folder also holds
    /// settings).
    pub(crate) patterns: bool,
}

/// Gateway's own folders protected or managed by cache sizing/clearing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Own {
    /// `<home>/.runvil`.
    pub state: PathBuf,
    /// `<home>/.runvil/runtime`.
    pub runtime: PathBuf,
    /// Models folder.
    pub models: PathBuf,
    /// `<cache_dir>/llama.cpp`.
    pub llama: PathBuf,
    /// `<home>/.runvil/logs`.
    pub logs: PathBuf,
    /// `gateway.toml` path (and companions beside it).
    pub settings: PathBuf,
}

impl Own {
    /// Every folder of S-2.16's table: the state folder, `run`, `logs`,
    /// `runtime`, the models folder, and `llama.cpp`, `whisper.cpp` and
    /// `engines` in the cache folder.
    pub(crate) fn all(&self) -> Vec<PathBuf> {
        let cache_dir = self.llama.parent().unwrap_or(Path::new(""));
        vec![
            self.state.clone(),
            self.state.join("run"),
            self.logs.clone(),
            self.runtime.clone(),
            self.models.clone(),
            self.llama.clone(),
            cache_dir.join("whisper.cpp"),
            cache_dir.join("engines"),
        ]
    }
}

/// What the rows are worked out from.
pub(crate) struct Env<'a> {
    /// The environment's variables.
    pub(crate) var: &'a dyn Fn(&str) -> Option<OsString>,
    /// The home folder.
    pub(crate) home: &'a Path,
    /// The computer's temporary folder.
    pub(crate) temp: &'a Path,
    /// The system.
    pub(crate) os: Os,
    /// The Hugging Face cache in use.
    pub(crate) hf_cache: &'a Path,
    /// Whether `[hf] cache_dir` places it.
    pub(crate) hf_setting: bool,
    /// The cache's earlier locations (S-2.17's `hf-cache-history.toml`).
    pub(crate) earlier: &'a [PathBuf],
    /// The program's own folders.
    pub(crate) own: &'a Own,
    /// What pip and npm answered.
    pub(crate) asked: &'a Asked,
    /// Whether a folder is there, judged before it is touched.
    pub(crate) is_folder: &'a dyn Fn(&Path) -> bool,
}

/// `a` and `b` are the same place, from their text (letter case ignored on
/// Windows).
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    PathPolicy::is_at_or_inside(a, b) && PathPolicy::is_at_or_inside(b, a)
}

/// `folders` each once, in order.
pub(super) fn once(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut kept: Vec<PathBuf> = Vec::new();
    for folder in folders {
        if !kept.iter().any(|known| same(known, &folder)) {
            kept.push(folder);
        }
    }
    kept
}

impl Env<'_> {
    /// The variable `name`, when set and not blank.
    pub(crate) fn set(&self, name: &str) -> Option<PathBuf> {
        (self.var)(name)
            .filter(|value| !value.to_string_lossy().trim().is_empty())
            .map(PathBuf::from)
    }

    /// `%LOCALAPPDATA%`, else `<home>\AppData\Local`.
    fn local_app_data(&self) -> PathBuf {
        self.set("LOCALAPPDATA")
            .unwrap_or_else(|| self.home.join("AppData").join("Local"))
    }

    /// `$XDG_CACHE_HOME`, else `<home>/.cache`.
    fn xdg_cache(&self) -> PathBuf {
        self.set("XDG_CACHE_HOME")
            .unwrap_or_else(|| self.home.join(".cache"))
    }

    /// "The usual cache folder for `name`".
    fn usual(&self, name: &str) -> PathBuf {
        match self.os {
            Os::Windows => self.local_app_data().join(name).join("Cache"),
            Os::Mac => self.home.join("Library").join("Caches").join(name),
            Os::Other => self.xdg_cache().join(name),
        }
    }

    /// The variable `name`, else `usual`.
    pub(super) fn or(&self, name: &str, usual: impl FnOnce() -> PathBuf) -> PathBuf {
        self.set(name).unwrap_or_else(usual)
    }

    /// `HF_HOME`, else `<XDG cache>/huggingface`.
    pub(super) fn hf_base(&self) -> PathBuf {
        self.set("HF_HOME")
            .unwrap_or_else(|| self.xdg_cache().join("huggingface"))
    }

    /// The user's name for `torchinductor_<user>`: `USERNAME`, else `USER`,
    /// else `unknown_user`; `\ /: * ? " < > |` made `_`.
    fn user(&self) -> String {
        let name = self
            .set("USERNAME")
            .or_else(|| self.set("USER"))
            .map_or_else(
                || "unknown_user".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        name.chars()
            .map(|c| {
                if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    '_'
                } else {
                    c
                }
            })
            .collect()
    }
}

/// Every row, in S-19.33's order.
pub(crate) fn rows(env: &Env<'_>) -> Vec<Row> {
    let home = env.home;
    let windows = env.os == Os::Windows;
    let other = |key, group, folder: PathBuf| Row {
        key,
        group,
        opt_in: false,
        folders: vec![folder],
        also: Vec::new(),
        owner: Owner::Other,
        patterns: false,
    };
    let npm_base = env.asked.npm.clone().unwrap_or_else(|| {
        env.set("npm_config_cache")
            .or_else(|| env.set("NPM_CONFIG_CACHE"))
            .unwrap_or_else(|| {
                if windows {
                    env.local_app_data().join("npm-cache")
                } else {
                    home.join(".npm")
                }
            })
    });
    let mut npm = other("npm", "packages", npm_base.join("_cacache"));
    npm.folders.push(npm_base.join("_npx"));
    let mut matplotlib = other("matplotlib", "compile", matplotlib_folder(env));
    matplotlib.patterns = env.set("MPLCONFIGDIR").is_some() || env.os != Os::Other;
    let mut rows = vec![
        other("uv", "packages", env.or("UV_CACHE_DIR", || env.usual("uv"))),
        other(
            "pip",
            "packages",
            env.asked
                .pip
                .clone()
                .unwrap_or_else(|| env.or("PIP_CACHE_DIR", || env.usual("pip"))),
        ),
        npm,
        other(
            "bun",
            "packages",
            env.or("BUN_INSTALL_CACHE_DIR", || {
                home.join(".bun").join("install").join("cache")
            }),
        ),
        other(
            "torch_inductor",
            "compile",
            env.or("TORCHINDUCTOR_CACHE_DIR", || {
                env.temp.join(format!("torchinductor_{}", env.user()))
            }),
        ),
        other(
            "torch_extensions",
            "compile",
            env.or("TORCH_EXTENSIONS_DIR", || {
                if windows {
                    env.local_app_data()
                        .join("torch_extensions")
                        .join("torch_extensions")
                        .join("Cache")
                } else {
                    env.usual("torch_extensions")
                }
            }),
        ),
        other(
            "triton",
            "compile",
            env.or("TRITON_CACHE_DIR", || home.join(".triton").join("cache")),
        ),
        other("cuda", "compile", env.or("CUDA_CACHE_PATH", || cuda(env))),
        other(
            "numba",
            "compile",
            env.or("NUMBA_CACHE_DIR", || env.usual("numba")),
        ),
        matplotlib,
        other(
            "vllm",
            "compile",
            env.or("VLLM_CACHE_ROOT", || env.xdg_cache().join("vllm")),
        ),
    ];
    rows.extend(hf_rows(env));
    rows.extend(own_rows(env.own));
    rows
}

/// matplotlib's folder: `MPLCONFIGDIR`; on Windows
/// `<home>\.matplotlib` when it is there, else `<LOCALAPPDATA>\matplotlib`
/// when that variable is set, else `<home>\.matplotlib`; on macOS
/// `<home>/.matplotlib`; elsewhere `<XDG cache>/matplotlib`.
fn matplotlib_folder(env: &Env<'_>) -> PathBuf {
    let dot = env.home.join(".matplotlib");
    env.set("MPLCONFIGDIR").unwrap_or_else(|| match env.os {
        Os::Windows if (env.is_folder)(&dot) => dot,
        Os::Windows => env
            .set("LOCALAPPDATA")
            .map_or(dot, |local| local.join("matplotlib")),
        Os::Mac => dot,
        Os::Other => env.xdg_cache().join("matplotlib"),
    })
}

/// CUDA's usual folder.
fn cuda(env: &Env<'_>) -> PathBuf {
    let home = env.home;
    match env.os {
        Os::Windows => env
            .set("APPDATA")
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
            .join("NVIDIA")
            .join("ComputeCache"),
        Os::Mac => home
            .join("Library")
            .join("Application Support")
            .join("NVIDIA")
            .join("ComputeCache"),
        Os::Other => home.join(".nv").join("ComputeCache"),
    }
}

/// The program's own four rows.
fn own_rows(own: &Own) -> Vec<Row> {
    let row = |key, opt_in, folder: &PathBuf, owner| Row {
        key,
        group: "gateway",
        opt_in,
        folders: vec![folder.clone()],
        also: Vec::new(),
        owner,
        patterns: false,
    };
    vec![
        row("gateway_models", true, &own.models, Owner::OwnCache),
        row("gateway_runtime", false, &own.runtime, Owner::OwnCache),
        row(
            "gateway_llama_cpp",
            true,
            &own.llama,
            Owner::OwnKept("The Gateway never clears its llama.cpp install."),
        ),
        row(
            "gateway_logs",
            true,
            &own.logs,
            Owner::OwnKept("The Gateway never clears its logs."),
        ),
    ]
}

/// The Hugging Face cache's home: the folder above it when its own folder
/// is named `hub` (any letter case), else the cache itself.
fn home_of(cache: &Path) -> PathBuf {
    let hub = cache
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("hub"));
    match cache.parent() {
        Some(parent) if hub => parent.to_path_buf(),
        _ => cache.to_path_buf(),
    }
}

/// The Hugging Face places of S-2.17 and S-19.35.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hf {
    /// The Xet folder (`xet_dir`).
    pub(crate) xet: PathBuf,
    /// The known Hugging Face homes, each once: the cache's home, each
    /// earlier location's home, `<home>/.cache/huggingface`.
    pub(crate) known: Vec<PathBuf>,
}

impl Env<'_> {
    /// The Hugging Face places.
    pub(crate) fn hf(&self) -> Hf {
        let by_hub = !self.hf_setting && self.set("HF_HUB_CACHE").is_some();
        let hf_home = self.set("HF_HOME");
        let by_home = !self.hf_setting && !by_hub && hf_home.is_some();
        let home_dir = match &hf_home {
            Some(hf_home) if by_home => hf_home.clone(),
            _ => home_of(self.hf_cache),
        };
        let xet = self.set("HF_XET_CACHE").unwrap_or_else(|| {
            if by_hub {
                hf_home
                    .clone()
                    .unwrap_or_else(|| self.home.join(".cache").join("huggingface"))
                    .join("xet")
            } else {
                home_dir.join("xet")
            }
        });
        let mut known = vec![home_dir];
        known.extend(self.earlier.iter().map(|earlier| home_of(earlier)));
        known.push(self.home.join(".cache").join("huggingface"));
        Hf {
            xet,
            known: once(known),
        }
    }

    /// The protected places of S-19.35: the home folder, `<home>/.runvil`,
    /// the program's folders, every known Hugging Face home and its
    /// `token`, `HF_HOME` and its `token`, and `HF_TOKEN_PATH`.
    pub(crate) fn protected(&self) -> Vec<PathBuf> {
        let mut places = vec![self.home.to_path_buf(), self.home.join(".runvil")];
        places.extend(self.own.all());
        for home in self.hf().known {
            let token = home.join("token");
            places.push(home);
            places.push(token);
        }
        if let Some(hf_home) = self.set("HF_HOME") {
            places.push(hf_home.join("token"));
            places.insert(2, hf_home);
        }
        places.extend(self.set("HF_TOKEN_PATH"));
        once(places)
    }

    /// The places the program's own rows are checked against: the home
    /// folder and the known Hugging Face homes.
    pub(crate) fn protected_for_own(&self) -> Vec<PathBuf> {
        let mut places = vec![self.home.to_path_buf()];
        places.extend(self.hf().known);
        once(places)
    }
}

/// The four Hugging Face rows, each with the same folder in every known
/// home.
pub(super) fn hf_rows(env: &Env<'_>) -> Vec<Row> {
    let hf = env.hf();
    let row = |key, opt_in, folder: PathBuf, name: &str, extra: Vec<PathBuf>| {
        let mut also = extra;
        also.extend(hf.known.iter().map(|home| home.join(name)));
        Row {
            key,
            group: "models",
            opt_in,
            folders: vec![folder],
            also,
            owner: Owner::HuggingFace,
            patterns: false,
        }
    };
    let base = env.hf_base();
    vec![
        row("hf_xet", false, hf.xet.clone(), "xet", Vec::new()),
        row(
            "hf_assets",
            false,
            env.or("HF_ASSETS_CACHE", || base.join("assets")),
            "assets",
            Vec::new(),
        ),
        row(
            "hf_datasets",
            true,
            env.or("HF_DATASETS_CACHE", || base.join("datasets")),
            "datasets",
            Vec::new(),
        ),
        row(
            "hf_hub",
            true,
            env.hf_cache.to_path_buf(),
            "hub",
            env.earlier.to_vec(),
        ),
    ]
}

#[cfg(test)]
#[path = "measure-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "measure-rows-tests.rs"]
mod rows_tests;
