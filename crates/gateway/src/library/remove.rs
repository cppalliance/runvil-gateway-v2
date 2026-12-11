//! Remove from disk (S-19.24 to S-19.26), `POST /admin/library/remove`,
//! and what it would free (S-19.28), `POST /admin/library/remove-preview`.
//! Its routes are in `routes`; the deleting itself in `erase`.
//!
//! A version the Gateway downloaded into its models folder, and a GGUF file
//! put into it by hand with its projector (S-19.43), are removable
//! (`removable` in the library, S-19.14): their files and download record
//! are the targets. Every other kind is refused with its own words
//! (S-19.24): a file a `[[local_model]]` entry names by its path (also
//! reached another way), the Hugging Face cache, another app's folders, a
//! scan folder; so is a target sitting in one of those places inside the
//! models folder (`kept`, S-19.26). A model is named by its exact name or
//! its location code (S-3.11), never by a public name. Before anything is
//! unloaded or deleted, every target that exists must sit (its folders
//! resolved, a link at its end taken as the link) in the resolved models
//! folder; then each is deleted through `erase`, which checks again on
//! the very file it deletes and never follows a link at the end (S-19.26).
//! A target another listed model also uses, compared where each really
//! leads, is kept and not counted (S-19.25); a link, or a file another
//! name keeps, frees nothing. Empty folders are left.

use crate::download::fetch::part_path;
use crate::download::pick::parse_source;
use crate::library as known;
use crate::library::Known;
use crate::library::Library;
use crate::library::disk::Sources;
use crate::library::found::record_file;
use crate::library::hide::is_location;
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
/// Why a model is not removed, nothing deleted (S-19.24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No model has that name.
    NotFound,
    /// The model has no files on disk.
    NotOnDisk(String),
    /// A file a `[[local_model]]` entry names by its path (S-19.26).
    SetByPath(String),
    /// Another app's: LM Studio's, Ollama's or Hermes' (S-19.26).
    OtherApp(String, &'static str),
    /// In a folder the owner chose (a scan folder), never deleted from
    /// (S-19.26).
    ChosenFolder(String),
    /// In the Hugging Face cache, which is never written (S-19.24).
    InHfCache(String),
    /// A kind of model Remove from disk does not know: never deleted.
    NotRemovable(String),
    /// The models folder does not exist.
    NoModelsFolder,
    /// A target leads outside the models folder: where.
    Outside(PathBuf),
}

/// What became of a removal that went ahead.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Refused after all (the disk changed meanwhile).
    Refused(Refusal),
    /// A deletion failed: the file and why (S-19.24's 500).
    Delete(PathBuf, io::Error),
    /// The disk work itself failed.
    Task(String),
}

/// A model Remove from disk may go ahead with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Its name.
    pub(crate) name: String,
    /// Its repo, `org/repo`.
    pub(crate) repo: Option<String>,
}

/// `known`'s targets: its files, then its download record when it has one.
fn targets(models_dir: &Path, known: &Known) -> Vec<PathBuf> {
    let mut targets = known.files.clone().unwrap_or_default();
    let record = known
        .repo
        .as_deref()
        .and_then(|repo| parse_source(repo).ok())
        .and_then(|source| record_file(models_dir, &source.org, &source.repo, &source.quant));
    targets.extend(record);
    targets
}

/// Where the model files of the `[[local_model]]` entries of `known` that
/// name a file by its path really lead (S-19.26).
fn set_by_path(known: &[Known]) -> HashSet<String> {
    known
        .iter()
        .filter(|model| model.added_by == "config" && model.repo.is_none())
        .flat_map(model_files)
        .filter_map(|file| resolved(file).ok())
        .map(|real| compared(&real))
        .collect()
}

/// `known`'s model files: its files without its projector.
fn model_files(known: &Known) -> &[PathBuf] {
    let all = known.files.as_deref().unwrap_or_default();
    let models = if known.vision {
        all.len().saturating_sub(1)
    } else {
        all.len()
    };
    all.get(..models).unwrap_or_default()
}

/// Whether `known`, whose targets are `targets`, may be removed at all
/// (S-19.24, S-19.26, S-19.43), with the places `kept` keeps and the files
/// `entries` the `[[local_model]]` entries name by their path.
fn removable(
    known: &Known,
    targets: &[PathBuf],
    kept: &Kept,
    entries: &HashSet<String>,
) -> Result<(), Refusal> {
    let name = || known.name.clone();
    if known.files.is_none() {
        return Err(Refusal::NotOnDisk(name()));
    }
    match (known.added_by, known.location) {
        // A cache version, or a download (an entry's included) with a file
        // in the cache: S-19.24's cache text comes first.
        ("hf_cache", _) | (_, Some("hf_cache")) => return Err(Refusal::InHfCache(name())),
        // An entry is removable only as a download it names (S-19.24).
        ("config", _) if known.repo.is_none() => return Err(Refusal::SetByPath(name())),
        ("lmstudio", _) => return Err(Refusal::OtherApp(name(), "LM Studio")),
        ("ollama", _) => return Err(Refusal::OtherApp(name(), "Ollama")),
        ("hermes", _) => return Err(Refusal::OtherApp(name(), "Hermes")),
        ("scan_folder", _) => return Err(Refusal::ChosenFolder(name())),
        // The kinds Remove from disk deletes, checked below.
        ("config" | "download" | "models_folder", _) => {}
        // Any other kind (a later one) is never deleted here.
        _ => return Err(Refusal::NotRemovable(name())),
    }
    // Its model file is one an entry names by its path, reached another way.
    if model_files(known)
        .iter()
        .filter_map(|file| resolved(file).ok())
        .any(|real| entries.contains(&compared(&real)))
    {
        return Err(Refusal::SetByPath(name()));
    }
    if let Some(owner) = targets.iter().find_map(|target| kept.holding(target)) {
        return Err(owner.refusal(name()));
    }
    if known.removable {
        Ok(())
    } else {
        Err(Refusal::NotRemovable(name()))
    }
}

/// The resolved models folder, when every target of `targets` that exists
/// sits inside it (S-19.24's check, made before anything is deleted; a link
/// is checked where it sits, as only the link is deleted, S-19.26).
fn checked(models_dir: &Path, targets: &[PathBuf]) -> Result<PathBuf, Refusal> {
    let folder = resolved(models_dir).map_err(|_| Refusal::NoModelsFolder)?;
    if !folder.is_dir() {
        return Err(Refusal::NoModelsFolder);
    }
    for target in targets {
        match located(target) {
            Ok(real) if is_inside(&folder, &real) => {}
            Ok(real) => return Err(Refusal::Outside(real)),
            // Gone, or unreadable: deleting it will tell.
            Err(_) => {}
        }
    }
    Ok(folder)
}

/// Where the files of every listed model in `known` for which `skip` is
/// false really lead (S-19.25).
fn used_by_others(known: &[Known], skip: impl Fn(&Known) -> bool) -> HashSet<String> {
    known
        .iter()
        .filter(|model| !skip(model))
        .flat_map(|model| model.files.iter().flatten())
        .filter_map(|file| resolved(file).ok())
        .map(|real| compared(&real))
        .collect()
}

/// The model named exactly `name` in `known`, checked for removal with the
/// places `kept` keeps: its targets and the resolved models folder.
fn plan_of(
    models_dir: &Path,
    kept: &Kept,
    known: &[Known],
    name: &str,
) -> Result<(Vec<PathBuf>, PathBuf), Refusal> {
    let model = known
        .iter()
        .find(|model| model.name == name)
        .ok_or_else(|| Refusal::NotOnDisk(name.to_owned()))?;
    let targets = targets(models_dir, model);
    removable(model, &targets, kept, &set_by_path(known))?;
    let folder = checked(models_dir, &targets)?;
    Ok((targets, folder))
}

/// The check made again on each file where it is opened for deleting
/// (S-19.26): whether its resolved path sits in a place `kept` keeps, or is
/// a file a `[[local_model]]` entry names by its path (`entries`).
fn keeper<'a>(kept: &'a Kept, entries: &'a HashSet<String>) -> impl Fn(&Path) -> bool + 'a {
    move |real: &Path| kept.holds(real).is_some() || entries.contains(&compared(real))
}

/// Removes the model named exactly `name` from `models_dir` (S-19.24),
/// reading the disk afresh (the other `sources` too, only read, for what
/// other models use): the bytes freed.
pub(crate) fn remove_now(
    models_dir: &Path,
    sources: &Sources,
    local_models: &[crate::settings::LocalModel],
    name: &str,
) -> Result<u64, Failure> {
    let known = known::scan(models_dir, sources, local_models);
    let kept = Kept::new(models_dir, sources);
    let (targets, folder) = plan_of(models_dir, &kept, &known, name).map_err(Failure::Refused)?;
    let shared = used_by_others(&known, |model| model.name == name);
    let entries = set_by_path(&known);
    let keep = keeper(&kept, &entries);
    let mut freed = 0u64;
    for target in &targets {
        if let Ok(real) = resolved(target)
            && shared.contains(&compared(&real))
        {
            tracing::info!("kept {}: another model uses it", target.display());
            continue;
        }
        match delete_inside(&folder, &keep, target) {
            Ok(size) => freed = freed.saturating_add(size.unwrap_or(0)),
            Err(Refused::Outside(real)) => return Err(Failure::Refused(Refusal::Outside(real))),
            // The disk changed since the check: a kept place, else a file an
            // entry names.
            Err(Refused::Kept(real)) => {
                let refusal = match kept.holds(&real) {
                    Some(owner) => owner.refusal(name.to_owned()),
                    None => Refusal::SetByPath(name.to_owned()),
                };
                return Err(Failure::Refused(refusal));
            }
            Err(Refused::Failed(path, error)) => return Err(Failure::Delete(path, error)),
        }
        // Its unfinished copy too; errors on that are ignored (S-19.24).
        if let Err(refused) = delete_inside(&folder, &keep, &part_path(target)) {
            tracing::warn!("an unfinished file was left: {refused:?}");
        }
    }
    tracing::info!("removed {name} from disk: {freed} bytes freed");
    Ok(freed)
}

/// What removing the models of `known` whose repo is `repo` (and, with
/// `version`, whose quant is it), letter case ignored, would free in
/// `models_dir` (S-19.28): each removable one's targets, each once, where
/// they really lead, and only when no model outside them uses them.
pub(crate) fn would_free(
    models_dir: &Path,
    sources: &Sources,
    known: &[Known],
    repo: &str,
    version: Option<&str>,
) -> u64 {
    let kept = Kept::new(models_dir, sources);
    let entries = set_by_path(known);
    let keep = keeper(&kept, &entries);
    let matches = |model: &Known| {
        let source = model
            .repo
            .as_deref()
            .and_then(|repo| parse_source(repo).ok());
        source.is_some_and(|source| {
            source.repo_name().eq_ignore_ascii_case(repo)
                && version.is_none_or(|version| source.quant.eq_ignore_ascii_case(version))
        })
    };
    let shared = used_by_others(known, matches);
    let mut counted = HashSet::new();
    let mut total = 0u64;
    for model in known.iter().filter(|model| matches(model)) {
        let Ok((targets, folder)) = plan_of(models_dir, &kept, known, &model.name) else {
            continue;
        };
        for target in targets {
            // Kept when another model uses what it leads to (S-19.25).
            if resolved(&target).is_ok_and(|real| shared.contains(&compared(&real))) {
                continue;
            }
            // Each name counted once, as removing deletes it (and frees
            // nothing for a link or a file another name keeps).
            let Ok(place) = located(&target) else {
                continue;
            };
            if counted.insert(compared(&place))
                && let Ok(Some(size)) = measure_inside(&folder, &keep, &target)
            {
                total = total.saturating_add(size);
            }
        }
    }
    total
}

impl Library {
    /// The model `given` names (its exact name, or the location code of a
    /// model named by its location, S-3.11, S-19.43; never a public name),
    /// checked for Remove from disk before anything is unloaded (S-19.24);
    /// or why the disk could not be read.
    pub(crate) async fn removal(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Result<Plan, Refusal>, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
        let by_code = |model: &&Known| {
            is_location(&model.name) && self.codes.code(&model.name).as_deref() == Some(given)
        };
        let found = known
            .iter()
            .find(|model| model.name == given)
            .or_else(|| known.iter().find(by_code))
            .cloned();
        let Some(model) = found else {
            return Ok(Err(Refusal::NotFound));
        };
        let library = Arc::clone(&self);
        let name = model.name.clone();
        let checked = tokio::task::spawn_blocking(move || {
            let kept = Kept::new(&library.models_dir, &library.sources());
            plan_of(&library.models_dir, &kept, &known, &name).map(|_| ())
        })
        .await
        .map_err(|error| format!("the disk work stopped: {error}"))?;
        Ok(checked.map(|()| Plan {
            repo: model
                .repo
                .as_deref()
                .and_then(|repo| parse_source(repo).ok())
                .map(|source| source.repo_name()),
            name: model.name,
        }))
    }

    /// Removes the model named exactly `name` from disk (S-19.24), on a
    /// thread of its own holding `holds` (loads and downloads held back)
    /// until it ends, also when the request goes away: the bytes freed. Not
    /// limited in time: an answer before the deleting ends would not be
    /// true.
    pub(crate) async fn remove<H: Send + 'static>(
        self: Arc<Self>,
        name: String,
        holds: H,
    ) -> Result<u64, Failure> {
        self.remove_held(name, holds, || ()).await
    }

    /// [`Self::remove`], the disk work first waiting for `gate`.
    #[cfg(test)]
    pub(crate) async fn remove_paused<H: Send + 'static>(
        self: Arc<Self>,
        name: String,
        holds: H,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Result<u64, Failure> {
        self.remove_held(name, holds, move || {
            let _ = gate.recv();
        })
        .await
    }

    /// [`Self::remove`], `before` run first on the disk work's thread.
    async fn remove_held<H: Send + 'static>(
        self: Arc<Self>,
        name: String,
        holds: H,
        before: impl FnOnce() + Send + 'static,
    ) -> Result<u64, Failure> {
        let library = Arc::clone(&self);
        tokio::task::spawn_blocking(move || {
            // Held until the disk work ends, whatever became of the request.
            let _holds = holds;
            before();
            remove_now(
                &library.models_dir,
                &library.sources(),
                &library.local_models(),
                &name,
            )
        })
        .await
        .map_err(|error| Failure::Task(format!("the disk work stopped: {error}")))?
    }

    /// What Remove from disk would free for `repo`, or one `version` of it
    /// (S-19.28); or why the disk could not be read in time.
    pub(crate) async fn preview(
        self: Arc<Self>,
        repo: String,
        version: Option<String>,
    ) -> Result<u64, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
        let library = Arc::clone(&self);
        let work = tokio::task::spawn_blocking(move || {
            would_free(
                &library.models_dir,
                &library.sources(),
                &known,
                &repo,
                version.as_deref(),
            )
        });
        match tokio::time::timeout(crate::library::left(deadline), work).await {
            Ok(Ok(freed)) => Ok(freed),
            Ok(Err(error)) => Err(format!("the disk work stopped: {error}")),
            Err(_) => Err("the models folder did not answer in time".to_owned()),
        }
    }
}

use crate::library::disk::followable;
/// Why a file was not deleted.
#[derive(Debug)]
pub(crate) enum Refused {
    /// It sits outside the models folder: where.
    Outside(PathBuf),
    /// It sits, as opened, where Remove from disk never deletes (S-19.26):
    /// where.
    Kept(PathBuf),
    /// Deleting it failed: its path and why.
    Failed(PathBuf, io::Error),
}

/// `path` written for comparing: in lower case on Windows, where letter
/// case does not tell files apart.
pub(crate) fn compared(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// Whether the resolved path `path` is strictly inside the resolved folder
/// `folder`.
pub(crate) fn is_inside(folder: &Path, path: &Path) -> bool {
    let folder = compared(folder);
    let path = compared(path);
    let separator = std::path::MAIN_SEPARATOR;
    let start = if folder.ends_with(separator) {
        folder
    } else {
        format!("{folder}{separator}")
    };
    path.len() > start.len() && path.starts_with(&start)
}

/// `path` as people write it: a resolved Windows path without its `\\?\`
/// prefix (`\\?\UNC\` back to `\\`), so it reads, and is hidden, like any
/// other path (S-3.10).
pub(crate) fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text.into_owned()
    }
}

/// Where `path` really leads, when it exists.
pub(crate) fn resolved(path: &Path) -> io::Result<PathBuf> {
    judged(path)?;
    std::fs::canonicalize(path)
}

/// An error unless every link on the way to `path` may be followed
/// (S-2.18, S-2.19), judged from its target's text before any is.
fn judged(path: &Path) -> io::Result<()> {
    if followable(path) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "a link on the way to {} leads to another computer, a device or another app's private folder",
            path.display()
        )))
    }
}

/// Where the file `path` names sits: its folder resolved, its own name as
/// it is (a link there is not followed).
pub(crate) fn located(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("the path names no file"))?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    judged(parent)?;
    Ok(long_name(&std::fs::canonicalize(parent)?.join(name)))
}

/// `path` with its last part's 8.3 short name, if it has one, written as
/// its long name (asked of the folder, not followed when it is a link), so
/// it reads as a walk finds it; `path` as it is when it cannot be asked.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "a file's long name is read only through the Windows API (windows-sys)"
)]
fn long_name(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut buffer = vec![0u16; 1024];
    for _ in 0..2 {
        let Ok(capacity) = u32::try_from(buffer.len()) else {
            break;
        };
        // SAFETY: `wide` is NUL-terminated and `buffer` holds `capacity`
        // characters; both live through the call.
        let written = unsafe { GetLongPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), capacity) };
        let Ok(written) = usize::try_from(written) else {
            break;
        };
        if written == 0 || written > 32_768 {
            break;
        }
        if written < buffer.len() {
            buffer.truncate(written);
            return PathBuf::from(std::ffi::OsString::from_wide(&buffer));
        }
        buffer = vec![0u16; written + 1];
    }
    path.to_path_buf()
}

/// `path` as it is: other systems have no 8.3 short names.
#[cfg(not(windows))]
fn long_name(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// The space deleting a file frees: none for a link, or for a file whose
/// bytes another name (a hard link) keeps; else its size.
fn freed(link: bool, names: u64, size: u64) -> u64 {
    if link || names > 1 { 0 } else { size }
}

/// What deleting one entry frees, and, for a file other names keep, what
/// Clear needs to count its bytes once all its names are gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gone {
    /// The bytes deleting this name alone frees.
    pub(crate) frees: u64,
    /// For a file with several names (hard links): its identity (volume or
    /// device, and number), its number of names and its size.
    pub(crate) shared: Option<((u64, u64), u64, u64)>,
}

impl Gone {
    /// A folder, or a link to one: nothing freed.
    fn nothing() -> Self {
        Self {
            frees: 0,
            shared: None,
        }
    }

    /// A file entry: a link (`link`), or a file of `names` names and `size`
    /// bytes with the identity `id`.
    fn of(link: bool, names: u64, size: u64, id: (u64, u64)) -> Self {
        Self {
            frees: freed(link, names, size),
            shared: (!link && names > 1).then_some((id, names, size)),
        }
    }
}

/// Says whether a file, at the resolved path it was opened at, must be kept
/// (S-19.26: a kept place, a file a `[[local_model]]` entry names).
pub(crate) type Keep<'a> = &'a dyn Fn(&Path) -> bool;

/// What deleting the file `path` names would free, when it sits inside
/// `folder` (the models folder, resolved) and `keep` lets it go; `None`
/// when there is no such file. Nothing is changed.
pub(crate) fn measure_inside(
    folder: &Path,
    keep: Keep<'_>,
    path: &Path,
) -> Result<Option<u64>, Refused> {
    imp::inside(folder, keep, path, false, false).map(|gone| gone.map(|gone| gone.frees))
}

/// Deletes the file `path` names when it sits inside `folder` (the models
/// folder, resolved) and `keep`, asked where it was opened, lets it go:
/// the space freed, or `None` when there is no such file. Nothing is
/// deleted outside `folder`, nor what `keep` keeps, nor a folder, nor what
/// a link leads to.
pub(crate) fn delete_inside(
    folder: &Path,
    keep: Keep<'_>,
    path: &Path,
) -> Result<Option<u64>, Refused> {
    imp::inside(folder, keep, path, true, false).map(|gone| gone.map(|gone| gone.frees))
}

/// [`measure_inside`] for any entry Clear meets (S-19.38): a link or
/// junction to a folder counts as a link (nothing freed), a folder as
/// nothing.
pub(crate) fn measure_entry_inside(
    folder: &Path,
    keep: Keep<'_>,
    path: &Path,
) -> Result<Option<Gone>, Refused> {
    imp::inside(folder, keep, path, false, true)
}

/// [`delete_inside`] for any entry Clear meets (S-19.38): a link or
/// junction to a folder is deleted as the link, never followed; a folder
/// only when empty (else `Failed` with `DirectoryNotEmpty`), through its
/// own handle as a file is.
pub(crate) fn delete_entry_inside(
    folder: &Path,
    keep: Keep<'_>,
    path: &Path,
) -> Result<Option<Gone>, Refused> {
    imp::inside(folder, keep, path, true, true)
}

#[cfg(windows)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FileDispositionInfo, GetFileInformationByHandle,
        GetFinalPathNameByHandleW, SYNCHRONIZE, SetFileInformationByHandle,
    };

    use super::{Gone, Keep, Refused, is_inside};

    /// The final path of the open `file`, its folders resolved.
    #[expect(
        unsafe_code,
        reason = "an open file's own path is read only through the Windows API (windows-sys)"
    )]
    fn final_path(file: &File) -> io::Result<PathBuf> {
        let mut buffer = vec![0u16; 512];
        loop {
            let capacity = u32::try_from(buffer.len()).map_err(io::Error::other)?;
            // SAFETY: the handle is open for the call; `buffer` holds
            // `capacity` characters and lives through it.
            let written = unsafe {
                GetFinalPathNameByHandleW(
                    file.as_raw_handle(),
                    buffer.as_mut_ptr(),
                    capacity,
                    FILE_NAME_NORMALIZED,
                )
            };
            let written = usize::try_from(written).map_err(io::Error::other)?;
            if written == 0 {
                return Err(io::Error::last_os_error());
            }
            if written < buffer.len() {
                buffer.truncate(written);
                return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer)));
            }
            // Too small: `written` is the size needed, its NUL included.
            if written > 32_768 {
                return Err(io::Error::other("the file's path is too long"));
            }
            buffer = vec![0u16; written + 1];
        }
    }

    /// The open `file`'s attributes, size and number of names.
    #[expect(
        unsafe_code,
        reason = "a file's number of names is read only through the Windows API (windows-sys)"
    )]
    fn facts(file: &File) -> io::Result<(u32, u64, u64, (u64, u64))> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the call; `info` is a valid
        // BY_HANDLE_FILE_INFORMATION that lives through it.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        let id = (u64::from(info.dwVolumeSerialNumber), index);
        Ok((
            info.dwFileAttributes,
            size,
            u64::from(info.nNumberOfLinks),
            id,
        ))
    }

    /// Asks Windows to delete the open `file` when it is closed.
    #[expect(
        unsafe_code,
        reason = "a file is deleted through its own handle only through the Windows API (windows-sys)"
    )]
    fn mark_deleted(file: &File) -> io::Result<()> {
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO>()).map_err(io::Error::other)?;
        // SAFETY: the handle is open with DELETE access; `info` is a valid
        // FILE_DISPOSITION_INFO of `size` bytes that lives through the call.
        let done = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const info).cast(),
                size,
            )
        };
        if done == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub(crate) fn inside(
        folder: &Path,
        keep: Keep<'_>,
        path: &Path,
        delete: bool,
        entries: bool,
    ) -> Result<Option<Gone>, Refused> {
        let failed = |error: io::Error| Refused::Failed(path.to_path_buf(), error);
        let access = if delete {
            DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
        } else {
            FILE_READ_ATTRIBUTES | SYNCHRONIZE
        };
        // The file itself: a link at the end is opened as the link; for
        // Clear's entries a folder (a junction included) opens too.
        let flags = if entries {
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
        let opened = OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(flags)
            .open(path);
        let file = match opened {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        let real = final_path(&file).map_err(failed)?;
        if !is_inside(folder, &real) {
            return Err(Refused::Outside(real));
        }
        if keep(&real) {
            return Err(Refused::Kept(real));
        }
        let (attributes, size, names, id) = facts(&file).map_err(failed)?;
        let link = attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        // A folder is deleted only as Clear's entry: a link or junction as
        // the link itself, a folder only when Windows finds it empty.
        let gone = if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            if !entries {
                return Err(failed(io::Error::other("it is not a file")));
            }
            Gone::nothing()
        } else {
            Gone::of(link, names, size, id)
        };
        if delete {
            mark_deleted(&file).map_err(|error| Refused::Failed(real, error))?;
        }
        drop(file);
        Ok(Some(gone))
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use super::{Gone, Keep, Refused, is_inside, located};

    pub(crate) fn inside(
        folder: &Path,
        keep: Keep<'_>,
        path: &Path,
        delete: bool,
        entries: bool,
    ) -> Result<Option<Gone>, Refused> {
        let failed = |error: io::Error| Refused::Failed(path.to_path_buf(), error);
        let place = match located(path) {
            Ok(place) => place,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        if !is_inside(folder, &place) {
            return Err(Refused::Outside(place));
        }
        if keep(&place) {
            return Err(Refused::Kept(place));
        }
        let meta = match std::fs::symlink_metadata(&place) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed(error)),
        };
        if meta.is_dir() {
            // A real folder (a link to one is not `is_dir` here): only as
            // Clear's entry, and only when empty.
            if !entries {
                return Err(failed(io::Error::other("it is not a file")));
            }
            if delete {
                std::fs::remove_dir(&place).map_err(|error| Refused::Failed(place, error))?;
            }
            return Ok(Some(Gone::nothing()));
        }
        let gone = Gone::of(
            meta.file_type().is_symlink(),
            meta.nlink(),
            meta.len(),
            (meta.dev(), meta.ino()),
        );
        if delete {
            std::fs::remove_file(&place).map_err(|error| Refused::Failed(place, error))?;
        }
        Ok(Some(gone))
    }
}

use crate::library::disk::others::downloads_folder;
use crate::library::disk::others::existing;
/// Whose a kept place is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// A Hugging Face cache.
    HfCache,
    /// Another app: `LM Studio`, `Ollama` or `Hermes`.
    App(&'static str),
    /// A folder the owner chose (a scan folder).
    Chosen,
}

impl Owner {
    /// S-19.24's refusal for the model `name` in a place of this owner.
    pub(crate) fn refusal(self, name: String) -> Refusal {
        match self {
            Self::HfCache => Refusal::InHfCache(name),
            Self::App(app) => Refusal::OtherApp(name, app),
            Self::Chosen => Refusal::ChosenFolder(name),
        }
    }
}

/// The kept places `sources` names, as written, with their owners.
pub(crate) fn written(sources: &Sources) -> [(Vec<PathBuf>, Owner); 5] {
    let apps = &sources.apps;
    let mut lm_studio: Vec<PathBuf> = apps
        .lm_studio_settings
        .iter()
        .filter_map(|settings| downloads_folder(settings))
        .collect();
    lm_studio.extend(apps.lm_studio.iter().cloned());
    let caches: Vec<PathBuf> = sources
        .cache
        .iter()
        .chain(&sources.other_caches)
        .cloned()
        .collect();
    let scan: Vec<PathBuf> = sources.scan.iter().map(|dir| dir.path.clone()).collect();
    [
        (caches, Owner::HfCache),
        (lm_studio, Owner::App("LM Studio")),
        (apps.ollama.clone(), Owner::App("Ollama")),
        (apps.hermes.clone(), Owner::App("Hermes")),
        (scan, Owner::Chosen),
    ]
}

/// The kept places that do not hold the models folder, resolved.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    places: Vec<(PathBuf, Owner)>,
}

impl Kept {
    /// The places `sources` names, beside the models folder `models_dir`;
    /// none when the models folder does not exist (nothing is removed then).
    pub(crate) fn new(models_dir: &Path, sources: &Sources) -> Self {
        let Ok(models) = std::fs::canonicalize(models_dir) else {
            return Self::default();
        };
        let mut kept = Self::all(sources);
        kept.places
            .retain(|(real, _)| compared(real) != compared(&models) && !is_inside(real, &models));
        kept
    }

    /// Every place `sources` names, resolved, also one that is or holds a
    /// given folder: Clear refuses such a folder whole (S-19.38).
    pub(crate) fn all(sources: &Sources) -> Self {
        let apps = &sources.apps;
        let places = written(sources)
            .into_iter()
            .flat_map(|(folders, owner)| {
                existing(&folders, &apps.links)
                    .into_iter()
                    .filter_map(|folder| std::fs::canonicalize(folder).ok())
                    .map(move |real| (real, owner))
            })
            .collect();
        Self { places }
    }

    /// The owner of the kept place that is the resolved `real` or holds it.
    pub(crate) fn at_or_holding(&self, real: &Path) -> Option<Owner> {
        self.places
            .iter()
            .find(|(folder, _)| compared(folder) == compared(real) || is_inside(folder, real))
            .map(|(_, owner)| *owner)
    }

    /// Whether no place is kept.
    pub(crate) fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// The owner of the kept place the file `file` sits in, if any.
    pub(crate) fn holding(&self, file: &Path) -> Option<Owner> {
        if self.places.is_empty() {
            return None;
        }
        self.holds(&located(file).ok()?)
    }

    /// The owner of the kept place the resolved path `real` is inside, if
    /// any: asked again where a file is opened for deleting.
    pub(crate) fn holds(&self, real: &Path) -> Option<Owner> {
        self.places
            .iter()
            .find(|(folder, _)| is_inside(folder, real))
            .map(|(_, owner)| *owner)
    }
}

#[cfg(test)]
#[path = "remove-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "remove-erase-tests.rs"]
mod erase_tests;

#[cfg(test)]
#[path = "remove-kept-tests.rs"]
mod kept_tests;
