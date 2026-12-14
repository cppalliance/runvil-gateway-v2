//! The test safeguard (REQUIREMENTS R-41).
//!
//! It is compiled only into builds with debug assertions (see `main.rs`):
//! every build `cargo build`, `cargo test` and `cargo nextest run` make, and
//! never `cargo build --release`. Before the Gateway touches anything, every
//! folder and file it would use is checked at once (R-41.3): each must be
//! inside the computer's temporary folder. Otherwise the Gateway stops with a
//! message whose lines start `test safeguard`, naming each place, and saying
//! so when it is the user's real `~/.runvil` or real Hugging Face cache
//! (R-41.2). Places are judged as `judge` explains (R-41.4). A place whose
//! text is plainly outside the temporary folder is refused from the text
//! alone, so real folders are never looked at on disk.

use crate::startup::places::Place;
use std::fmt;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

/// The words every line of a refusal starts with (R-41.2).
pub(crate) const MESSAGE_START: &str = "test safeguard";

/// What the safeguard judges places against.
#[derive(Debug, Clone)]
pub(crate) struct System {
    /// The computer's temporary folder.
    pub(crate) temp_dir: PathBuf,
    /// The user's real profile folder as the operating system reports it,
    /// whatever `USERPROFILE` says; `None` when it cannot tell.
    pub(crate) real_home: Option<PathBuf>,
    /// The working folder, for relative paths.
    pub(crate) cwd: PathBuf,
}

impl System {
    /// The running program's temporary folder, real home and working folder.
    pub(crate) fn current() -> Result<Self, Refusal> {
        let cwd = std::env::current_dir()
            .map_err(|error| Refusal::one(format!("the working folder cannot be read: {error}")))?;
        Ok(Self {
            temp_dir: std::env::temp_dir(),
            real_home: dirs::home_dir(),
            cwd,
        })
    }
}

/// Why the safeguard refused: one line per place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    lines: Vec<String>,
}

impl Refusal {
    fn one(line: String) -> Self {
        Self { lines: vec![line] }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{MESSAGE_START}: {line}")?;
        }
        Ok(())
    }
}

/// Checks every place at once; `Err` lists each place that is not inside
/// the temporary folder.
pub(crate) fn check(places: &[Place], system: &System) -> Result<(), Refusal> {
    let (home, guards, labels) = guards(system)?;
    let temp_named = format!("the temporary folder {}", system.temp_dir.display());
    let temp = match judge(&system.temp_dir, &system.cwd, &guards) {
        Judged::At(temp) => temp,
        Judged::Guarded(index) => {
            let label = labels.get(index).map_or("a guarded place", String::as_str);
            return Err(Refusal::one(format!("{temp_named} is in {label}")));
        }
        Judged::Unclear(why) => {
            return Err(Refusal::one(format!(
                "{temp_named} cannot be judged: {why}"
            )));
        }
    };
    if home.is_at_or_inside(&temp) {
        return Err(Refusal::one(format!(
            "{temp_named} holds the real home folder {}",
            home.path.display()
        )));
    }
    let temp_as_written = lexical(&system.temp_dir, &system.cwd)
        .map_or_else(|_| temp.clone(), |path| Located::lexical(&path));
    let judging = Judging {
        cwd: &system.cwd,
        home,
        temp,
        temp_as_written,
        guards,
        labels,
    };
    let lines: Vec<String> = places
        .iter()
        .filter_map(|place| judging.refused(place))
        .collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(Refusal { lines })
    }
}

/// The index of the real `~/.runvil` and of the real Hugging Face cache in
/// the guards (where they really are; the forms as written follow).
const RUNVIL_GUARD: usize = 0;
const HUGGING_FACE_GUARD: usize = 1;

/// The real home folder, and the guarded places in it with their labels:
/// the real `~/.runvil` and the real Hugging Face cache, each where it really
/// is and as the home folder's path writes it. Only the home folder itself is
/// looked at on disk; the guarded places are joined to it as text. When the
/// real home folder cannot be worked out, the safeguard refuses: it could
/// not keep tests away from the real places.
fn guards(system: &System) -> Result<(Located, Vec<Located>, Vec<String>), Refusal> {
    let unknown = |why: &str| {
        Refusal::one(format!(
            "cannot work out the real home folder ({why}), so it cannot keep tests away from the real ~/.runvil"
        ))
    };
    let real_home = system
        .real_home
        .as_deref()
        .ok_or_else(|| unknown("the operating system does not report it"))?;
    let home = match judge(real_home, &system.cwd, &[]) {
        Judged::At(home) => home,
        Judged::Guarded(_) => return Err(unknown("it is guarded")),
        Judged::Unclear(why) => return Err(unknown(&why)),
    };
    let as_written = lexical(real_home, &system.cwd)
        .map_or_else(|_| home.clone(), |path| Located::lexical(&path));
    let mut guards = Vec::new();
    let mut labels = Vec::new();
    for base in [&home, &as_written] {
        let runvil = base.join(".runvil");
        let hugging_face = base.join(".cache").join("huggingface");
        labels.push(format!("the real ~/.runvil ({})", runvil.path.display()));
        labels.push(format!(
            "the real Hugging Face cache ({})",
            hugging_face.path.display()
        ));
        guards.extend([runvil, hugging_face]);
    }
    Ok((home, guards, labels))
}

/// Whether `place` may be looked at on disk: not another computer or a
/// device by its text or Windows' own table of drives (S-2.18), and not a
/// drive letter with no device now.
fn may_look(place: &Path) -> bool {
    !gateway_platform::PathPolicy::is_network_path(&place.to_string_lossy())
        && !gateway_platform::PathPolicy::without_device(place)
}

/// Whether a path part is named `name` (letter case ignored on Windows).
fn is_named(part: Component<'_>, name: &str) -> bool {
    let text = part.as_os_str();
    if cfg!(windows) {
        text.eq_ignore_ascii_case(name)
    } else {
        text == name
    }
}

/// What each place is judged against.
struct Judging<'a> {
    cwd: &'a Path,
    /// The real home folder, where it really is.
    home: Located,
    /// The temporary folder, where it really is.
    temp: Located,
    /// The temporary folder as its variable writes it (8.3 short names and
    /// all), for the text-only first look.
    temp_as_written: Located,
    guards: Vec<Located>,
    labels: Vec<String>,
}

impl Judging<'_> {
    fn label(&self, index: usize) -> &str {
        self.labels
            .get(index)
            .map_or("a guarded place", String::as_str)
    }

    /// Whether `written` is the real `~/.runvil` or Hugging Face cache with
    /// the home folder written another way (8.3 short names, a link). Only
    /// the folder holding `.runvil` or `.cache\huggingface` is looked at on
    /// disk, never anything inside them.
    fn guard_through_home(&self, written: &Located) -> Option<usize> {
        let parts: Vec<Component<'_>> = written.path.components().collect();
        let mut base = PathBuf::new();
        for (at, part) in parts.iter().enumerate() {
            base.push(part);
            let next = |ahead: usize, name: &str| {
                parts
                    .get(at + ahead)
                    .is_some_and(|part| is_named(*part, name))
            };
            let guard = if next(1, ".runvil") {
                RUNVIL_GUARD
            } else if next(1, ".cache") && next(2, "huggingface") {
                HUGGING_FACE_GUARD
            } else {
                continue;
            };
            // Never looked at on another computer's drive or a letter with
            // no device now (Windows would contact or reconnect it): such a
            // place is not the real home, and is refused from its text.
            if !may_look(&base) {
                return None;
            }
            if let Judged::At(located) = judge(&base, self.cwd, &[])
                && located.is_at_or_inside(&self.home)
                && self.home.is_at_or_inside(&located)
            {
                return Some(guard);
            }
        }
        None
    }

    /// The refusal line for one place, or `None` when it is inside the
    /// temporary folder. A place whose text is plainly elsewhere is refused
    /// from the text alone, so a real folder is never looked at on disk;
    /// only a place that reads as inside is walked, to see where its links
    /// lead.
    fn refused(&self, place: &Place) -> Option<String> {
        let named = format!("the {} {}", place.name, place.path.display());
        let temp = self.temp.path.display();
        let outside = || format!("{named} is not inside the temporary folder {temp}");
        let guarded = |index| {
            let label = self.label(index);
            format!("{named} is in {label}, not inside the temporary folder {temp}")
        };
        let written = match lexical(&place.path, self.cwd) {
            Ok(path) => Located::lexical(&path),
            Err(why) => return Some(format!("{named} cannot be judged: {why}")),
        };
        let text_guard = self
            .guards
            .iter()
            .position(|guard| written.is_at_or_inside(guard));
        if let Some(index) = text_guard.or_else(|| self.guard_through_home(&written)) {
            return Some(guarded(index));
        }
        if !written.is_inside(&self.temp) && !written.is_inside(&self.temp_as_written) {
            return Some(outside());
        }
        match judge(&place.path, self.cwd, &self.guards) {
            Judged::At(located) if located.is_inside(&self.temp) => None,
            Judged::At(_) => Some(outside()),
            Judged::Guarded(index) => Some(guarded(index)),
            Judged::Unclear(why) => Some(format!("{named} cannot be judged: {why}")),
        }
    }
}

use std::fs;
use std::io;

/// How many links one path may pass through before it counts as a loop.
const MAX_LINKS: usize = 40;

/// A path located on this computer, with the key it is compared by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Located {
    /// The path as located.
    pub(crate) path: PathBuf,
    /// Its parts, in lower case on Windows.
    key: Vec<String>,
}

impl Located {
    /// Locates an absolute path without looking at the disk.
    pub(crate) fn lexical(path: &Path) -> Self {
        let key = path
            .components()
            .map(|part| {
                let text = part.as_os_str().to_string_lossy();
                if cfg!(windows) {
                    text.to_lowercase()
                } else {
                    text.into_owned()
                }
            })
            .collect();
        Self {
            path: path.to_path_buf(),
            key,
        }
    }

    /// This place joined with one more part, without looking at the disk.
    pub(crate) fn join(&self, part: &str) -> Self {
        Self::lexical(&self.path.join(part))
    }

    /// Whether this place is `other` or inside it.
    pub(crate) fn is_at_or_inside(&self, other: &Self) -> bool {
        self.key.starts_with(&other.key)
    }

    /// Whether this place is strictly inside `other`.
    pub(crate) fn is_inside(&self, other: &Self) -> bool {
        self.key.len() > other.key.len() && self.is_at_or_inside(other)
    }
}

/// What judging a path found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Judged {
    /// Where the path really is.
    At(Located),
    /// The path is at or inside the guarded place with this index; the walk
    /// stopped there without looking at it.
    Guarded(usize),
    /// The path cannot be judged, and why.
    Unclear(String),
}

/// Removes Windows' long-path prefix: `\\?\C:\x` becomes `C:\x` and
/// `\\?\UNC\host\share` becomes `\\host\share`; `\??\` likewise.
fn without_long_prefix(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    for long in [r"\\?\", r"\??\"] {
        if let Some(rest) = text.strip_prefix(long) {
            if let Some(share) = rest.strip_prefix(r"UNC\") {
                return PathBuf::from(format!(r"\\{share}"));
            }
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                return PathBuf::from(rest);
            }
        }
    }
    path.to_path_buf()
}

/// Makes `path` absolute against `cwd` and works out `.` and `..`, without
/// looking at the disk.
pub(crate) fn lexical(path: &Path, cwd: &Path) -> Result<PathBuf, String> {
    let path = without_long_prefix(path);
    let absolute = if path.is_absolute() {
        path
    } else {
        without_long_prefix(cwd).join(path)
    };
    if !absolute.is_absolute() {
        return Err(format!("{} is not an absolute path", absolute.display()));
    }
    let mut folded = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                folded.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => folded.push(part),
        }
    }
    Ok(folded)
}

/// Judges where `path` really is, stopping as soon as it reaches one of
/// `guards` (at or inside it).
pub(crate) fn judge(path: &Path, cwd: &Path, guards: &[Located]) -> Judged {
    match walk(path, cwd, guards) {
        Ok(judged) => judged,
        Err(why) => Judged::Unclear(why),
    }
}

/// Splits an absolute path into its base (drive and root) and its parts,
/// last part first, ready to be popped in order.
fn split(path: &Path) -> (PathBuf, Vec<PathBuf>) {
    let mut base = PathBuf::new();
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => base.push(part),
            Component::CurDir | Component::ParentDir | Component::Normal(_) => {
                parts.push(PathBuf::from(part.as_os_str()));
            }
        }
    }
    parts.reverse();
    (base, parts)
}

fn walk(path: &Path, cwd: &Path, guards: &[Located]) -> Result<Judged, String> {
    let (mut here, mut pending) = split(&lexical(path, cwd)?);
    let mut links = 0;
    let mut on_disk = true;
    while let Some(part) = pending.pop() {
        if part.as_os_str() == ".." {
            here.pop();
            continue;
        }
        if part.as_os_str() == "." {
            continue;
        }
        here.push(&part);
        let located = Located::lexical(&here);
        if let Some(index) = guards
            .iter()
            .position(|guard| located.is_at_or_inside(guard))
        {
            return Ok(Judged::Guarded(index));
        }
        if !on_disk {
            continue;
        }
        let kind = match fs::symlink_metadata(&here) {
            Ok(meta) => meta.file_type(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                on_disk = false;
                continue;
            }
            Err(error) => return Err(format!("{} cannot be read: {error}", here.display())),
        };
        if kind.is_symlink() {
            links += 1;
            if links > MAX_LINKS {
                return Err(format!("more than {MAX_LINKS} links at {}", here.display()));
            }
            let target = fs::read_link(&here)
                .map_err(|error| format!("link {} cannot be read: {error}", here.display()))?;
            here.pop();
            // On Windows `..` is worked out from the text, before links are
            // followed, so the target is folded the same way.
            let (base, parts) = split(&lexical(&target, &here)?);
            here = base;
            pending.extend(parts);
        } else {
            let real = fs::canonicalize(&here)
                .map_err(|error| format!("{} cannot be resolved: {error}", here.display()))?;
            here = without_long_prefix(&real);
        }
    }
    Ok(Judged::At(Located::lexical(&here)))
}

#[cfg(test)]
#[path = "safeguard-tests.rs"]
mod tests;
