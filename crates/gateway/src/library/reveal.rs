//! A model's place on the computer (S-19.29), `GET /admin/model-path`
//! (S-19.30), and "Show in Explorer", `POST /admin/reveal` (S-19.31),
//! which opens the file manager there (`opener`, S-19.32). Its routes
//! are in `routes`.
//!
//! Every path is judged from its text before any file call: a path naming
//! another computer or a device (S-2.18) is refused, so the computer it
//! names is never contacted, and so is one in another app's private folder
//! (S-2.19). Links on the way are judged by their targets' text before
//! they are followed ([`followable`]), and where a place really leads is
//! checked again for a private folder. Nothing is written or deleted;
//! only the file manager is started.

use crate::library::Known;
use crate::library::Library;
use crate::library::disk::followable;
use crate::library::disk::hf_cache::newest_snapshot;
use crate::library::disk::hf_cache::versions;
use crate::library::disk::plain;
use crate::library::found::version;
use gateway_platform::PathPolicy;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
/// A repo's or version's place (S-19.29).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The place, as found.
    pub(crate) path: PathBuf,
    /// Whether it is a folder.
    pub(crate) folder: bool,
}

/// Why no place is given or opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Blocked {
    /// `path` blank, or no form given (S-19.31's 400).
    NoPathOrModel,
    /// Not a valid repo: the repo as given.
    BadRepo(String),
    /// Not a valid version: the version as given.
    BadVersion(String),
    /// Neither the repo's folder nor its cache folder exists.
    NoRepo,
    /// The version has no file on the computer: its repo and label.
    NoVersion(String, String),
    /// Another computer or a device (S-2.18).
    Network,
    /// Another app's private folder (S-2.19): the path.
    Private(PathBuf),
    /// Several listed models share the file.
    Several,
    /// No listed model has the file, or it is gone.
    NotFound,
    /// The file manager could not be started: why.
    CannotOpen(String),
    /// The disk work failed: why.
    Task(String),
}

/// `<org>/<repo>` and the label of `model` (`<org>/<repo>[:<label>]`),
/// each checked as S-19.28 checks it.
pub(crate) fn parsed(model: &str) -> Result<(String, Option<String>), Blocked> {
    let (repo, label) = match model.split_once(':') {
        Some((repo, label)) => (repo, Some(label)),
        None => (model, None),
    };
    if !crate::library::routes::valid_repo(repo) {
        return Err(Blocked::BadRepo(repo.to_owned()));
    }
    match label {
        Some(label) if !crate::library::routes::valid_version(label) => {
            Err(Blocked::BadVersion(label.to_owned()))
        }
        _ => Ok((repo.to_owned(), label.map(str::to_owned))),
    }
}

/// Whether `path` exists, reached only through links that may be followed.
fn exists(path: &Path) -> bool {
    followable(path) && path.exists()
}

/// Whether `path` is a folder, reached as [`exists`].
fn is_folder(path: &Path) -> bool {
    followable(path) && path.is_dir()
}

/// The place of `repo` (`org/repo` or `name`), or one `label` of it
/// (S-19.29), in `models_dir` and the Hugging Face cache `cache`.
pub(crate) fn place_of(
    models_dir: &Path,
    cache: Option<&Path>,
    repo: &str,
    label: Option<&str>,
) -> Result<Place, Blocked> {
    let parts: Vec<&str> = repo.split('/').collect();
    let repo_dir = parts
        .iter()
        .fold(models_dir.to_path_buf(), |dir, part| dir.join(part));
    let cache_dir = cache.map(|cache| cache.join(format!("models--{}", parts.join("--"))));
    if !exists(&repo_dir) && !cache_dir.as_deref().is_some_and(exists) {
        return Err(Blocked::NoRepo);
    }
    let place = match label {
        Some(label) => {
            let missing = || Blocked::NoVersion(repo.to_owned(), label.to_owned());
            let first = match repo.split_once('/') {
                Some((org, name)) => version(models_dir, cache, org, name, label)
                    .and_then(|found| found.files.into_iter().next())
                    .or_else(|| in_cache(cache, repo, label)),
                None => None,
            };
            Place {
                path: first.ok_or_else(missing)?,
                folder: false,
            }
        }
        None if is_folder(&repo_dir) => Place {
            path: repo_dir,
            folder: true,
        },
        None => {
            let cache_dir = cache_dir.ok_or(Blocked::NoRepo)?;
            Place {
                path: newest_snapshot(&cache_dir).unwrap_or(cache_dir),
                folder: true,
            }
        }
    };
    judged(&place.path)?;
    Ok(place)
}

/// The first file of the version `label` of `repo` in the cache, letter
/// case ignored.
fn in_cache(cache: Option<&Path>, repo: &str, label: &str) -> Option<PathBuf> {
    versions(cache?)
        .into_iter()
        .find(|found| {
            format!("{}/{}", found.org, found.repo).eq_ignore_ascii_case(repo)
                && found.label.eq_ignore_ascii_case(label)
        })
        .and_then(|found| found.files.into_iter().next())
}

/// An error unless `path` is on this computer and neither is, nor really
/// leads into, another app's private folder (S-2.18, S-2.19).
fn judged(path: &Path) -> Result<(), Blocked> {
    if PathPolicy::is_network_path(&path.to_string_lossy()) {
        return Err(Blocked::Network);
    }
    let private = || Blocked::Private(path.to_path_buf());
    if PathPolicy::is_private(path) || !followable(path) {
        return Err(private());
    }
    match std::fs::canonicalize(path) {
        Ok(real) if plain(&real).is_none_or(|real| PathPolicy::is_private(&real)) => Err(private()),
        _ => Ok(()),
    }
}

/// `path` written for comparing: where it really leads when it exists and
/// may be followed, else made absolute; letter case ignored on Windows.
fn compared(path: &Path) -> String {
    let real = followable(path)
        .then(|| std::fs::canonicalize(path).ok())
        .flatten()
        .and_then(|real| plain(&real))
        .or_else(|| std::path::absolute(path).ok())
        .unwrap_or_else(|| path.to_path_buf());
    let text = real.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// The file `path` names among the listed models `known` (not those found
/// in the Hugging Face cache), named `model` when given (S-19.31's checks,
/// in order): the file to open.
pub(crate) fn by_file(
    known: &[Known],
    path: &str,
    model: Option<&str>,
) -> Result<PathBuf, Blocked> {
    if path.trim().is_empty() {
        return Err(Blocked::NoPathOrModel);
    }
    if PathPolicy::is_network_path(path) {
        return Err(Blocked::Network);
    }
    let given = Path::new(path);
    if PathPolicy::is_private(given) {
        return Err(Blocked::Private(given.to_path_buf()));
    }
    let wanted = compared(given);
    let mut matching = known.iter().filter_map(|listed| {
        let file = listed.files.as_ref()?.first()?;
        let named = model.is_none_or(|model| model == listed.name);
        (listed.added_by != "hf_cache" && named && compared(file) == wanted).then_some(file)
    });
    let file = matching.next().ok_or(Blocked::NotFound)?.clone();
    if matching.next().is_some() {
        return Err(Blocked::Several);
    }
    judged(&file)?;
    if !exists(&file) {
        return Err(Blocked::NotFound);
    }
    Ok(file)
}

/// What `POST /admin/reveal` was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asked {
    /// By repo: `<org>/<repo>[:<label>]`.
    Repo(String),
    /// By file: the path, and the model's name when sent.
    File(String, Option<String>),
}

impl Library {
    /// The same library, opening the file manager with `opener` (test
    /// builds: a record, or one that fails).
    #[cfg(debug_assertions)]
    pub(crate) fn with_opener(mut self, opener: self::Opener) -> Self {
        self.opener = opener;
        self
    }

    /// The place of `model` (S-19.29), read from the disk by the library's
    /// wait.
    pub(crate) async fn model_path(self: Arc<Self>, model: String) -> Result<Place, Blocked> {
        let (repo, label) = parsed(&model)?;
        let deadline = Instant::now() + self.wait;
        let library = Arc::clone(&self);
        let work = tokio::task::spawn_blocking(move || {
            place_of(
                &library.models_dir,
                library.sources.cache.as_deref(),
                &repo,
                label.as_deref(),
            )
        });
        finished(work, deadline).await
    }

    /// Opens the file manager at what `asked` names (S-19.31): the place
    /// opened.
    pub(crate) async fn reveal(self: Arc<Self>, asked: Asked) -> Result<PathBuf, Blocked> {
        let deadline = Instant::now() + self.wait;
        let listed = match &asked {
            Asked::Repo(model) => {
                parsed(model)?;
                Vec::new()
            }
            Asked::File(path, _) => {
                // The text checks come before the disk is read.
                if path.trim().is_empty() {
                    return Err(Blocked::NoPathOrModel);
                }
                if PathPolicy::is_network_path(path) {
                    return Err(Blocked::Network);
                }
                if PathPolicy::is_private(Path::new(path)) {
                    return Err(Blocked::Private(PathBuf::from(path)));
                }
                self.current(deadline).await.map_err(Blocked::Task)?
            }
        };
        let library = Arc::clone(&self);
        let work = tokio::task::spawn_blocking(move || {
            let place = match &asked {
                Asked::Repo(model) => {
                    let (repo, label) = parsed(model)?;
                    place_of(
                        &library.models_dir,
                        library.sources.cache.as_deref(),
                        &repo,
                        label.as_deref(),
                    )?
                }
                Asked::File(path, model) => Place {
                    path: by_file(&listed, path, model.as_deref())?,
                    folder: false,
                },
            };
            // An answer already given up on opens nothing late.
            if Instant::now() >= deadline {
                return Err(Blocked::Task("the disk did not answer in time".to_owned()));
            }
            library
                .opener
                .open(&place.path, place.folder)
                .map_err(Blocked::CannotOpen)?;
            Ok(place.path)
        });
        finished(work, deadline).await
    }
}

/// `work`'s result, unless it stops or the disk does not answer by
/// `deadline`.
async fn finished<T>(
    work: tokio::task::JoinHandle<Result<T, Blocked>>,
    deadline: Instant,
) -> Result<T, Blocked> {
    match tokio::time::timeout(crate::library::left(deadline), work).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) => Err(Blocked::Task(format!("the disk work stopped: {error}"))),
        Err(_) => Err(Blocked::Task("the disk did not answer in time".to_owned())),
    }
}

use std::ffi::OsString;
/// The system a command is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    /// Windows: Explorer.
    Windows,
    /// macOS: `open`.
    MacOs,
    /// Elsewhere: `xdg-open`.
    Other,
}

impl System {
    /// The system the Gateway runs on.
    pub(crate) const fn this() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// One part of a command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    /// An argument, quoted by the system as needed.
    Plain(OsString),
    /// An argument written on Windows' command line exactly as it is.
    Raw(String),
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Command {
    /// The program.
    pub(crate) program: PathBuf,
    /// Its arguments.
    pub(crate) parts: Vec<Part>,
}

impl Command {
    /// The command line, its parts separated by tabs (as the test record
    /// keeps it).
    #[cfg(debug_assertions)]
    pub(crate) fn line(&self) -> String {
        std::iter::once(self.program.to_string_lossy().into_owned())
            .chain(self.parts.iter().map(|part| match part {
                Part::Plain(text) => text.to_string_lossy().into_owned(),
                Part::Raw(text) => text.clone(),
            }))
            .collect::<Vec<_>>()
            .join("\t")
    }
}

/// The folder above `place`, or `place` when it has none.
fn above(place: &Path) -> PathBuf {
    place
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(place)
        .to_path_buf()
}

/// The command that opens the file manager on `system` at `place`, a
/// folder when `folder` is true, else a file shown selected (S-19.32); or
/// why Explorer cannot be found.
pub(crate) fn command(system: System, place: &Path, folder: bool) -> Result<Command, String> {
    let plain = |path: &Path| Part::Plain(path.as_os_str().to_owned());
    let quoted = |path: &Path| Part::Raw(format!("\"{}\"", path.to_string_lossy()));
    Ok(match (system, folder) {
        (System::Windows, true) => Command {
            program: explorer()?,
            parts: vec![quoted(place)],
        },
        (System::Windows, false) => {
            let text = place.to_string_lossy();
            let parts = if text.contains('"') {
                vec![quoted(&above(place))]
            } else {
                vec![Part::Raw(format!("/select,\"{text}\""))]
            };
            Command {
                program: explorer()?,
                parts,
            }
        }
        (System::MacOs, true) => Command {
            program: "open".into(),
            parts: vec![plain(place)],
        },
        (System::MacOs, false) => Command {
            program: "open".into(),
            parts: vec![Part::Plain("-R".into()), plain(place)],
        },
        (System::Other, true) => Command {
            program: "xdg-open".into(),
            parts: vec![plain(place)],
        },
        (System::Other, false) => Command {
            program: "xdg-open".into(),
            parts: vec![plain(&above(place))],
        },
    })
}

/// `explorer.exe` in the Windows folder, as Windows itself names it, not
/// as an environment variable says; when Windows cannot say, nothing is
/// started.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the Windows folder is read only through the Windows API (windows-sys)"
)]
fn explorer() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt as _;
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut buffer = vec![0_u16; 260];
    // A second try is for a folder longer than the first buffer.
    for _ in 0..2 {
        let size = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer holds `size` UTF-16 units, all the call may
        // write.
        let written = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), size) };
        let written = usize::try_from(written).unwrap_or(0);
        if written == 0 {
            return Err(format!(
                "cannot find the Windows folder: {}",
                std::io::Error::last_os_error()
            ));
        }
        if written < buffer.len() {
            // It fitted: `written` units, without the ending null.
            buffer.truncate(written);
            return Ok(PathBuf::from(OsString::from_wide(&buffer)).join("explorer.exe"));
        }
        // Too small: `written` is the size needed, the ending null included.
        buffer.resize(written, 0);
    }
    Err("cannot find the Windows folder: its name keeps growing".to_owned())
}

/// Explorer exists only on Windows.
#[cfg(not(windows))]
fn explorer() -> Result<PathBuf, String> {
    Err("Explorer is only on Windows".to_owned())
}

/// What opens the file manager.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Opener {
    /// Starts the file manager (release builds).
    #[cfg(not(debug_assertions))]
    #[default]
    System,
    /// Test builds: adds the command line to the record at this path.
    #[cfg(debug_assertions)]
    Record(PathBuf),
    /// Test builds, until a record is set: cannot start it.
    #[cfg_attr(debug_assertions, default)]
    #[cfg(debug_assertions)]
    Fails,
}

impl Opener {
    /// Opens the file manager at `place` (a folder when `folder`), not
    /// waiting for it; or why it cannot be started.
    pub(crate) fn open(&self, place: &Path, folder: bool) -> Result<(), String> {
        let command = command(System::this(), place, folder)?;
        match self {
            #[cfg(not(debug_assertions))]
            Self::System => start(&command),
            #[cfg(debug_assertions)]
            Self::Record(path) => record(path, &command.line()),
            #[cfg(debug_assertions)]
            Self::Fails => Err(format!("{} was not started", command.program.display())),
        }
    }
}

/// Test builds: adds `line` to the record at `path`.
#[cfg(debug_assertions)]
fn record(path: &Path, line: &str) -> Result<(), String> {
    use std::io::Write as _;
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            file.write_all(format!("{line}\n").as_bytes())
        });
    written.map_err(|error| format!("cannot record it in {}: {error}", path.display()))
}

/// Starts `command` detached from the Gateway and outside its job, and
/// does not wait for it.
#[cfg(not(debug_assertions))]
fn start(command: &Command) -> Result<(), String> {
    let mut plain = Vec::new();
    let mut raw = None;
    for part in &command.parts {
        match part {
            Part::Plain(text) => plain.push(text.as_os_str()),
            Part::Raw(text) => raw = Some(text.as_str()),
        }
    }
    gateway_platform::start_detached_with(&command.program, &plain, raw)
        .map_err(|error| format!("cannot start {}: {error}", command.program.display()))
}

#[cfg(test)]
#[path = "reveal-tests.rs"]
mod tests;
