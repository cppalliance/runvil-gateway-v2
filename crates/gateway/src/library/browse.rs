//! The folder browser, `GET /admin/folders?path=&show_hidden=` (S-19.21 to
//! S-19.23): a folder's subfolders, inside allowed places only
//! (`allowed`), so the owner can pick a scan folder by browsing. Its
//! entries are in `entries`, its routes (with the suggestions of
//! S-19.20, `super::suggested`) in `routes`.
//!
//! The path is worked out from its text (empty or `~` is the home folder,
//! `~/...` inside it, a relative path from the working folder, `.` and `..`
//! from the text) and checked in S-19.22's order. Steps 1 and 2 read text
//! only, so another computer or a device is never contacted (S-2.18) and
//! another app's private folder never touched (S-2.19). Before any file
//! call the path's drive must be one of this computer's own, judged from
//! Windows' table of drives without touching any (`drives`): a mapped
//! network drive is refused as step 1 refuses another computer (before
//! step 2), and a drive letter not in use is treated as not existing. A
//! path on a removable or CD drive outside the allowed places is refused
//! with step 5's words before it is looked at. Links on the way are judged
//! by their stored targets' text, drives included, before they are
//! followed: one to another computer's drive gets step 1's refusal, one
//! that may not be followed otherwise is refused as a private folder (as
//! `POST /admin/reveal` does); another app's link folder and the Gateway's
//! own Ollama link folder are refused like a private folder (R-56).
//! Nothing is written: folders are only listed.
//!
//! The disk work runs on its own thread and is waited for at most the
//! library's wait; past it, 500 `blocking_task_failed`.

use crate::library::Library;
use crate::library::disk::followable_where;
use crate::library::disk::others::OtherApps;
use crate::library::disk::plain;
use crate::settings::is_network_path;
use crate::settings::protected::credential_folder;
use crate::settings::protected::folded;
use crate::settings::protected::is_private;
use crate::settings::protected::never_walked;
use crate::settings::protected::system_folder;
use schemars::JsonSchema;
use serde::Serialize;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

/// What the folder browser and the suggestions look at besides the
/// library's places.
#[derive(Debug, Clone)]
pub(crate) struct Folders {
    /// The home folder.
    pub(crate) home: PathBuf,
    /// Windows' table of drive letters.
    pub(crate) drives: Arc<dyn Table>,
    /// Whether drive roots are allowed places and suggestions (not in test
    /// builds, PLAN-22.md question 2).
    pub(crate) list_drives: bool,
}

impl Default for Folders {
    fn default() -> Self {
        Self {
            home: PathBuf::new(),
            drives: Arc::new(self::System),
            list_drives: false,
        }
    }
}

/// Everything one look needs.
#[derive(Debug, Clone)]
pub(crate) struct Setup {
    /// The home folder and the drives.
    pub(crate) folders: Folders,
    /// The Hugging Face cache in use.
    pub(crate) cache: Option<PathBuf>,
    /// The scan folders.
    pub(crate) scan: Vec<PathBuf>,
    /// Other apps' folders, and the Gateway's own Ollama link folder.
    pub(crate) apps: OtherApps,
}

impl Setup {
    /// Whether the full path `path` is on one of this computer's own
    /// drives, judged without touching any.
    pub(crate) fn local(&self, path: &Path) -> bool {
        place_of(self.folders.drives.as_ref(), path) == Place::Local
    }
}

/// `GET /admin/folders`'s answer (S-19.23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
// Written in place, not as a named shape, so the page's generated types
// (`web/src/types/api.ts`) stay under 500 lines.
#[schemars(inline)]
pub(crate) struct Listing {
    /// The folder, as the disk names it.
    pub(crate) current: String,
    /// The folder above, when it is inside an allowed place; else null
    /// (also at a drive's top).
    pub(crate) parent: Option<String>,
    /// Its subfolders: with models first, then plain, then hidden.
    pub(crate) entries: Vec<Entry>,
    /// Folders to start from: the home folder, the drive roots,
    /// `~/.cache/huggingface/hub`, the scan folders and other apps' folders.
    pub(crate) suggestions: Vec<String>,
    /// Whether it holds more than the 2,000 entries looked at.
    pub(crate) truncated: bool,
    /// The `.gguf` and `.safetensors` files among its first 200 entries,
    /// by name.
    pub(crate) model_files_here: Vec<String>,
}

/// Why a folder is not listed (S-19.22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Another computer or a device (step 1).
    Network,
    /// Another app's private folder (steps 2 and 4): the path.
    Private(String),
    /// It does not exist, inside an allowed place (step 3): the path.
    Missing(String),
    /// Not inside an allowed place (steps 3 and 5).
    NotAllowed,
    /// A credential or configuration folder (step 6).
    Credential,
    /// A system folder (step 7).
    System,
    /// Not a folder (step 8): the path.
    NotFolder(String),
    /// Listing it was refused (step 9): the path.
    Denied(String),
    /// It could not be listed (step 9): the path.
    Unreadable(String),
    /// The disk work failed or ran out of time: why.
    Task(String),
}

/// `path` as text.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The folder `asked` names, from its text: empty or `~` the home folder
/// `home`, `~/...` inside it, a relative path from the working folder,
/// `.` and `..` worked out.
fn worked_out(asked: &str, home: &Path) -> PathBuf {
    let asked = asked.trim();
    let path = if asked.is_empty() || asked == "~" {
        home.to_path_buf()
    } else if let Some(rest) = asked
        .strip_prefix("~/")
        .or_else(|| asked.strip_prefix("~\\"))
    {
        home.join(rest)
    } else {
        PathBuf::from(asked)
    };
    let absolute = std::path::absolute(&path).unwrap_or(path);
    folded(&absolute)
}

/// The folder `asked` names, checked in S-19.22's order and listed
/// (S-19.23), hidden entries only with `show_hidden`; the system's
/// variables read through `var`.
pub(crate) fn browse(
    setup: &Setup,
    asked: &str,
    show_hidden: bool,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Listing, Refusal> {
    // 1. Another computer or a device, as given, then worked out.
    if is_network_path(asked) {
        return Err(Refusal::Network);
    }
    let path = worked_out(asked, &setup.folders.home);
    if is_network_path(&text(&path)) || plain(&path).is_none() {
        return Err(Refusal::Network);
    }
    // A drive not this computer's is never touched (still step 1).
    let drives = setup.folders.drives.as_ref();
    let place = place_of(drives, &path);
    if place == Place::Remote {
        return Err(Refusal::Network);
    }
    // 2. Another app's private folder or link folder, from the text.
    let links = &setup.apps.links;
    let private = || Refusal::Private(text(&path));
    if is_private(&path) || never_walked(&path, links) {
        return Err(private());
    }
    let places = self::places(setup, var);
    // A removable or CD drive is looked at only inside an allowed place
    // (decision 298): outside, step 5's refusal comes without looking.
    let removable =
        drive_letter(&path).map(|letter| classify(drives, letter)) == Some(Kind::OtherLocal);
    if removable && !self::inside(&path, &places.allowed) {
        return Err(Refusal::NotAllowed);
    }
    if place == Place::Local {
        // Links on the way: one into a private folder (or not followable),
        // or to another computer's drive.
        if !followable_where(&path, &|_| true) {
            return Err(private());
        }
        if !followable_where(&path, &|place| setup.local(place)) {
            return Err(Refusal::Network);
        }
    }
    let local = |place: &Path| setup.local(place);
    // 3. It does not exist.
    if place == Place::Absent || !path.exists() {
        let named = if place == Place::Local {
            self::as_disk_names(&path, &local)
        } else {
            path.clone()
        };
        return Err(if self::inside(&named, &places.allowed) {
            Refusal::Missing(text(&path))
        } else {
            Refusal::NotAllowed
        });
    }
    // 4. Where it really leads.
    let real = match std::fs::canonicalize(&path) {
        Ok(real) => plain(&real).ok_or(Refusal::Network)?,
        Err(error) => return Err(unreadable(&error, &path)),
    };
    if !local(&real) {
        return Err(Refusal::Network);
    }
    if is_private(&real) || never_walked(&real, links) {
        return Err(private());
    }
    // 5. Inside an allowed place.
    if !self::inside(&real, &places.allowed) {
        return Err(Refusal::NotAllowed);
    }
    // 6, 7. Credential, configuration and system folders.
    if credential_folder(&path) || credential_folder(&real) {
        return Err(Refusal::Credential);
    }
    if system_folder(&path, var).is_some() || system_folder(&real, var).is_some() {
        return Err(Refusal::System);
    }
    // 8. A folder.
    if !real.is_dir() {
        return Err(Refusal::NotFolder(text(&path)));
    }
    // 9. Listed.
    let opened = std::fs::read_dir(&real).map_err(|error| unreadable(&error, &path))?;
    let rules = self::Rules {
        local: &local,
        links,
        var,
    };
    let listed = self::listed(&real, opened, show_hidden, &rules);
    let parent = real
        .parent()
        .filter(|parent| self::inside(parent, &places.allowed))
        .map(text);
    Ok(Listing {
        current: text(&real),
        parent,
        entries: listed.entries,
        suggestions: places.suggestions.iter().map(|place| text(place)).collect(),
        truncated: listed.truncated,
        model_files_here: listed.model_files_here,
    })
}

/// Step 9's refusal of `path` for `error`.
fn unreadable(error: &std::io::Error, path: &Path) -> Refusal {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        Refusal::Denied(text(path))
    } else {
        Refusal::Unreadable(text(path))
    }
}

/// `work`'s result, unless it stops or does not end by `deadline`: then
/// why.
pub(crate) async fn finished<T>(
    work: tokio::task::JoinHandle<T>,
    deadline: Instant,
) -> Result<T, String> {
    match tokio::time::timeout(crate::library::left(deadline), work).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(error)) => Err(format!("the disk work stopped: {error}")),
        Err(_) => Err("the disk did not answer in time".to_owned()),
    }
}

impl Library {
    /// The same library, browsing from the home folder and drives of
    /// `folders`.
    #[must_use]
    pub(crate) fn with_folders(mut self, folders: Folders) -> Self {
        self.folders = folders;
        self
    }

    /// What one look needs, from the library's places.
    pub(crate) fn browse_setup(&self) -> Setup {
        Setup {
            folders: self.folders.clone(),
            cache: self.sources.cache.clone(),
            scan: self
                .scan_dirs()
                .iter()
                .map(|dir| dir.path.clone())
                .collect(),
            apps: self.sources.apps.clone(),
        }
    }

    /// The folder `asked` names, listed (S-19.21 to S-19.23), read from
    /// the disk by the library's wait.
    pub(crate) async fn browse(
        self: Arc<Self>,
        asked: String,
        show_hidden: bool,
    ) -> Result<Listing, Refusal> {
        let deadline = Instant::now() + self.wait;
        let setup = self.browse_setup();
        let work = tokio::task::spawn_blocking(move || {
            browse(&setup, &asked, show_hidden, &|name| std::env::var_os(name))
        });
        finished(work, deadline)
            .await
            .unwrap_or_else(|reason| Err(Refusal::Task(reason)))
    }
}

use std::collections::BTreeSet;

use std::path::Component;

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::time::Duration;

use crate::library::disk::others::downloads_folder;

use crate::settings::protected::is_at_or_inside;

/// How long a drive root has to answer.
pub(crate) const PROBE: Duration = Duration::from_secs(2);

/// The drive roots being probed now, by any request.
static PROBING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// [`PROBING`], also after a panic elsewhere.
fn probing() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    PROBING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The allowed places and the suggestions, as the disk names them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Places {
    /// Every allowed place.
    pub(crate) allowed: Vec<PathBuf>,
    /// The suggestions, in S-19.23's order.
    pub(crate) suggestions: Vec<PathBuf>,
}

/// The roots of the fixed drives in `table` that can be listed within
/// [`PROBE`], all probed at once, in letter order. A drive that is not
/// fixed is never probed; a network drive's type is not even asked
/// ([`classify`]). A root whose earlier probe has not ended is left out
/// and not probed again, so a hung drive holds one thread, not one per
/// request.
pub(crate) fn drive_roots(table: &Arc<dyn Table>) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = table
        .letters()
        .into_iter()
        .filter(|letter| classify(table.as_ref(), *letter) == Kind::Fixed)
        .map(|letter| table.root(letter))
        .collect();
    let (send, receive) = mpsc::channel();
    for (at, root) in roots.iter().enumerate() {
        // A root whose earlier probe still runs is not probed again: it is
        // left out until that probe ends.
        if !probing().insert(root.clone()) {
            continue;
        }
        let (table, owned, send) = (Arc::clone(table), root.clone(), send.clone());
        let started = std::thread::Builder::new()
            .name("drive-probe".to_owned())
            .spawn(move || {
                let answers = table.answers(&owned);
                probing().remove(&owned);
                // The answer may come after it is no longer waited for.
                let _ = send.send((at, answers));
            });
        if let Err(error) = started {
            probing().remove(root);
            tracing::warn!("a drive root could not be probed: {error}");
        }
    }
    drop(send);
    let deadline = Instant::now() + PROBE;
    let mut answered = vec![false; roots.len()];
    while let Ok((at, answers)) =
        receive.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        if let Some(slot) = answered.get_mut(at) {
            *slot = answers;
        }
    }
    roots
        .into_iter()
        .zip(answered)
        .filter_map(|(root, answers)| answers.then_some(root))
        .collect()
}

/// Where the folder `path` really leads, as the disk names it, when it may
/// be looked at (see the module's notes) and is a folder.
pub(crate) fn real_folder(setup: &Setup, path: &Path) -> Option<PathBuf> {
    let links = &setup.apps.links;
    let refused = |path: &Path| {
        is_network_path(&path.to_string_lossy()) || is_private(path) || never_walked(path, links)
    };
    if path.as_os_str().is_empty() || refused(path) {
        return None;
    }
    if !followable_where(path, &|place| setup.local(place)) {
        return None;
    }
    let real = plain(&std::fs::canonicalize(path).ok()?)?;
    (!refused(&real) && setup.local(&real) && real.is_dir()).then_some(real)
}

/// Whether `a` and `b` are the same place (letter case ignored on Windows).
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    is_at_or_inside(a, b) && is_at_or_inside(b, a)
}

/// Whether `place` is a bare `/`.
fn bare_root(place: &Path) -> bool {
    let mut parts = place.components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::RootDir), None)
    )
}

/// Whether `path` is an allowed place of `allowed` or inside one; a bare
/// `/` allows only itself.
pub(crate) fn inside(path: &Path, allowed: &[PathBuf]) -> bool {
    allowed.iter().any(|place| {
        if bare_root(place) {
            same(path, place)
        } else {
            is_at_or_inside(path, place)
        }
    })
}

/// `path`, which does not exist, as the disk would name it: its nearest
/// folder above that exists and may be looked at, as the disk names it,
/// with the rest added; else `path` as it is.
pub(crate) fn as_disk_names(path: &Path, local: &dyn Fn(&Path) -> bool) -> PathBuf {
    for above in path.ancestors().skip(1) {
        if !followable_where(above, local) || !above.exists() {
            continue;
        }
        let real = std::fs::canonicalize(above)
            .ok()
            .and_then(|real| plain(&real));
        if let (Some(real), Ok(rest)) = (real, path.strip_prefix(above)) {
            return real.join(rest);
        }
        break;
    }
    path.to_path_buf()
}

/// LM Studio's, Ollama's and Hermes' folders, `~/.cache/huggingface/hub`,
/// `~/models` and `~/Models` (S-19.21's well-known folders).
fn well_known(setup: &Setup) -> Vec<PathBuf> {
    let apps = &setup.apps;
    let home = &setup.folders.home;
    let mut folders: Vec<PathBuf> = apps
        .lm_studio_settings
        .iter()
        .filter_map(|settings| downloads_folder(settings))
        .collect();
    folders.extend(apps.lm_studio.iter().cloned());
    folders.extend(apps.ollama.iter().cloned());
    folders.extend(apps.hermes.iter().cloned());
    folders.push(home.join(".cache").join("huggingface").join("hub"));
    folders.push(home.join("models"));
    folders.push(home.join("Models"));
    folders
}

/// The allowed places and suggestions of `setup`, the system's variables
/// read through `var`.
pub(crate) fn places(setup: &Setup, var: &dyn Fn(&str) -> Option<OsString>) -> Places {
    let home = &setup.folders.home;
    let mut places = Places::default();
    let mut add = |real: PathBuf, suggested: bool| {
        if suggested
            && system_folder(&real, var).is_none()
            && !places.suggestions.iter().any(|known| same(known, &real))
        {
            places.suggestions.push(real.clone());
        }
        if !places.allowed.iter().any(|known| same(known, &real)) {
            places.allowed.push(real);
        }
    };
    if let Some(real) = real_folder(setup, home) {
        add(real, true);
    }
    if setup.folders.list_drives {
        for root in drive_roots(&setup.folders.drives) {
            add(root, true);
        }
    }
    let hub = home.join(".cache").join("huggingface").join("hub");
    let listed = std::iter::once(hub)
        .chain(setup.scan.iter().cloned())
        .chain(well_known(setup));
    for path in listed {
        if let Some(real) = real_folder(setup, &path) {
            add(real, true);
        }
    }
    if let Some(real) = setup
        .cache
        .as_deref()
        .and_then(|cache| real_folder(setup, cache))
    {
        add(real, false);
    }
    places
}

use std::fmt;

use std::path::Prefix;
/// `GetDriveTypeW`: no drive at that letter.
pub(crate) const NO_ROOT_DIR: u32 = 1;
/// `GetDriveTypeW`: a removable drive.
pub(crate) const REMOVABLE: u32 = 2;
/// `GetDriveTypeW`: a fixed drive.
pub(crate) const FIXED: u32 = 3;
/// `GetDriveTypeW`: another computer's drive (like any other type not
/// named here, it counts as another computer's).
#[cfg(test)]
pub(crate) const REMOTE: u32 = 4;
/// `GetDriveTypeW`: a CD or DVD drive.
pub(crate) const CDROM: u32 = 5;
/// `GetDriveTypeW`: a RAM disk.
pub(crate) const RAMDISK: u32 = 6;

/// What Windows says about the drive letters, from its own tables.
pub(crate) trait Table: fmt::Debug + Send + Sync {
    /// The letters in use, `A` to `Z`.
    fn letters(&self) -> Vec<char>;
    /// The device `<letter>:` names; `None` when there is none.
    fn target(&self, letter: char) -> Option<String>;
    /// The drive type number of `<letter>:\`.
    fn kind(&self, letter: char) -> u32;
    /// The root folder of `letter`.
    fn root(&self, letter: char) -> PathBuf {
        PathBuf::from(format!("{letter}:\\"))
    }
    /// Whether the folder `root` can be listed (a fixed drive only).
    fn answers(&self, root: &Path) -> bool {
        std::fs::read_dir(root).is_ok()
    }
    /// Whether this table puts `path` on another computer's drive whatever
    /// its letter: only a unit test's stand-in does (Windows makes no link
    /// to a drive that is not there); Windows' own table never.
    fn marked_remote(&self, _path: &Path) -> bool {
        false
    }
}

/// What a drive letter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A fixed drive of this computer.
    Fixed,
    /// A removable, CD or RAM drive of this computer.
    OtherLocal,
    /// Another computer's, or not known: never touched.
    Remote,
    /// No drive at that letter.
    Absent,
}

/// Whether the device text `target` is one of this computer's own: a disk
/// volume, CD or floppy device (`\Device\HarddiskVolume<n>`,
/// `\Device\CdRom<n>`, `\Device\Floppy<n>`, letter case ignored). Anything
/// else (network redirectors, `\Device\Mup`, WebDAV, devices not known)
/// counts as another computer's.
pub(crate) fn local_device(target: &str) -> bool {
    let lower = target.to_lowercase();
    [
        r"\device\harddiskvolume",
        r"\device\cdrom",
        r"\device\floppy",
    ]
    .iter()
    .filter_map(|start| lower.strip_prefix(start))
    .any(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Whether the path `path` is on another computer's drive by `table`: its
/// drive letter's device is not known local, or its type is remote or not
/// known. A path without a drive letter is judged by its text elsewhere.
pub(crate) fn names_another_computer(table: &dyn Table, path: &Path) -> bool {
    table.marked_remote(path)
        || drive_letter(path).is_some_and(|letter| classify(table, letter) == Kind::Remote)
}

/// The stand-in table unit tests put in place, for the whole test process
/// (each test runs in its own).
#[cfg(test)]
static STAND_IN: std::sync::Mutex<Option<std::sync::Arc<dyn Table>>> = std::sync::Mutex::new(None);

/// [`names_another_computer`] by Windows' own table; in unit tests by the
/// stand-in put in place (`StandIn`), else no drive is another
/// computer's, so no real drive is ever asked about.
pub(crate) fn on_another_computer(path: &Path) -> bool {
    #[cfg(test)]
    {
        let stand_in = STAND_IN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        stand_in.is_some_and(|table| names_another_computer(table.as_ref(), path))
    }
    #[cfg(not(test))]
    {
        names_another_computer(&System, path)
    }
}

/// Whether `path`'s drive letter has no device in `table` now. A
/// remembered network drive that is not connected can be such a letter, and
/// touching it would make Windows reconnect it (and sign in), so such a path
/// is answered from its text only, never touched.
pub(crate) fn has_no_device(table: &dyn Table, path: &Path) -> bool {
    drive_letter(path).is_some_and(|letter| table.target(letter).is_none())
}

/// [`has_no_device`] by Windows' own table; in unit tests by the stand-in
/// put in place, else never.
pub(crate) fn without_device(path: &Path) -> bool {
    #[cfg(test)]
    {
        let stand_in = STAND_IN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        stand_in.is_some_and(|table| has_no_device(table.as_ref(), path))
    }
    #[cfg(not(test))]
    {
        cfg!(windows) && has_no_device(&System, path)
    }
}

/// A stand-in table put in place for the rest of a unit test, until
/// dropped.
#[cfg(test)]
pub(crate) struct StandIn;

#[cfg(test)]
impl StandIn {
    /// Puts `table` in place.
    pub(crate) fn put(table: std::sync::Arc<dyn Table>) -> Self {
        *STAND_IN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(table);
        Self
    }
}

#[cfg(test)]
impl Drop for StandIn {
    fn drop(&mut self) {
        *STAND_IN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// The drive letter `path` starts with, in capitals.
pub(crate) fn drive_letter(path: &Path) -> Option<char> {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(char::from(letter.to_ascii_uppercase()))
            }
            _ => None,
        },
        _ => None,
    }
}

/// What `letter` is, its type asked only once its device is known local.
pub(crate) fn classify(table: &dyn Table, letter: char) -> Kind {
    classify_at(table, letter, 0)
}

/// [`classify`], `depth` letters put on folders deep.
fn classify_at(table: &dyn Table, letter: char, depth: usize) -> Kind {
    let Some(target) = table.target(letter) else {
        return Kind::Absent;
    };
    if let Some(folder) = target.strip_prefix(r"\??\") {
        // A letter put on a folder (`subst`): that folder's drive decides,
        // by the same table.
        return match drive_letter(Path::new(folder)) {
            Some(other) if other != letter && depth < 4 => classify_at(table, other, depth + 1),
            _ => Kind::Remote,
        };
    }
    if !local_device(&target) {
        return Kind::Remote;
    }
    match table.kind(letter) {
        FIXED => Kind::Fixed,
        REMOVABLE | CDROM | RAMDISK => Kind::OtherLocal,
        NO_ROOT_DIR => Kind::Absent,
        _ => Kind::Remote,
    }
}

/// Where a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// On one of this computer's drives: it may be looked at.
    Local,
    /// On another computer, or not known: never touched.
    Remote,
    /// On a drive letter not in use: nothing is there.
    Absent,
}

/// Where the full path `path` is. On Windows a path without a drive letter
/// counts as another computer's; elsewhere every path is local.
pub(crate) fn place_of(table: &dyn Table, path: &Path) -> Place {
    if table.marked_remote(path) {
        return Place::Remote;
    }
    if !cfg!(windows) {
        return Place::Local;
    }
    match drive_letter(path).map(|letter| classify(table, letter)) {
        Some(Kind::Fixed | Kind::OtherLocal) => Place::Local,
        Some(Kind::Absent) => Place::Absent,
        Some(Kind::Remote) | None => Place::Remote,
    }
}

/// This computer's own table.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct System;

#[cfg(windows)]
impl Table for System {
    fn letters(&self) -> Vec<char> {
        #[expect(
            unsafe_code,
            reason = "GetLogicalDrives only returns a bit mask of the drive letters in use"
        )]
        // SAFETY: no arguments, no pointers; it returns the letters as bits.
        let used = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        (b'A'..=b'Z')
            .filter(|letter| used & (1u32 << (letter - b'A')) != 0)
            .map(char::from)
            .collect()
    }

    fn target(&self, letter: char) -> Option<String> {
        use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
        let name: Vec<u16> = format!("{letter}:").encode_utf16().chain([0]).collect();
        let mut buffer = vec![0u16; 4096];
        let size = u32::try_from(buffer.len()).ok()?;
        #[expect(
            unsafe_code,
            reason = "QueryDosDeviceW reads Windows' table of device names into a buffer"
        )]
        // SAFETY: `name` ends with a nul; `buffer` holds `size` u16s.
        let written = unsafe { QueryDosDeviceW(name.as_ptr(), buffer.as_mut_ptr(), size) };
        if written == 0 {
            return None;
        }
        let first: Vec<u16> = buffer
            .iter()
            .take_while(|unit| **unit != 0)
            .copied()
            .collect();
        Some(String::from_utf16_lossy(&first))
    }

    fn kind(&self, letter: char) -> u32 {
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
        #[expect(
            unsafe_code,
            reason = "GetDriveTypeW reads a drive's type from Windows' table of drives"
        )]
        // SAFETY: `root` ends with a nul.
        unsafe {
            GetDriveTypeW(root.as_ptr())
        }
    }
}

#[cfg(not(windows))]
impl Table for System {
    fn letters(&self) -> Vec<char> {
        Vec::new()
    }

    fn target(&self, _: char) -> Option<String> {
        None
    }

    fn kind(&self, _: char) -> u32 {
        0
    }
}

/// A made-up table for unit tests: no real drive is ever asked about.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct Fake {
    /// Each letter in use: its device text, its type and its root.
    pub(crate) drives: Vec<(char, Option<String>, u32, PathBuf)>,
    /// The letters whose type was asked.
    pub(crate) asked: std::sync::Mutex<Vec<char>>,
    /// The roots probed.
    pub(crate) probed: std::sync::Mutex<Vec<PathBuf>>,
    /// Roots that take 3 seconds to answer.
    pub(crate) slow: Vec<PathBuf>,
    /// Real local folders this table puts on another computer's drive
    /// (Windows makes no link to a drive that is not there).
    pub(crate) remote_folders: Vec<PathBuf>,
}

#[cfg(test)]
impl Fake {
    /// Only the temporary folder's drive, fixed and local.
    pub(crate) fn here() -> Self {
        let temp = std::env::temp_dir();
        let letter = drive_letter(&temp).unwrap_or('C');
        Self {
            drives: vec![(
                letter,
                Some(r"\Device\HarddiskVolume3".to_owned()),
                FIXED,
                PathBuf::from(format!("{letter}:\\")),
            )],
            ..Self::default()
        }
    }

    /// A drive letter this table has no device for.
    pub(crate) fn no_device_letter(&self) -> char {
        ['Q', 'R', 'P']
            .into_iter()
            .find(|letter| self.find(*letter).is_none())
            .unwrap_or('O')
    }

    fn find(&self, letter: char) -> Option<&(char, Option<String>, u32, PathBuf)> {
        self.drives.iter().find(|drive| drive.0 == letter)
    }
}

#[cfg(test)]
impl Table for Fake {
    fn letters(&self) -> Vec<char> {
        self.drives.iter().map(|drive| drive.0).collect()
    }

    fn target(&self, letter: char) -> Option<String> {
        self.find(letter).and_then(|drive| drive.1.clone())
    }

    fn kind(&self, letter: char) -> u32 {
        self.asked.lock().unwrap().push(letter);
        self.find(letter).map_or(NO_ROOT_DIR, |drive| drive.2)
    }

    fn root(&self, letter: char) -> PathBuf {
        self.find(letter).map_or_else(
            || PathBuf::from(format!("{letter}:\\")),
            |drive| drive.3.clone(),
        )
    }

    fn answers(&self, root: &Path) -> bool {
        self.probed.lock().unwrap().push(root.to_path_buf());
        if self.slow.iter().any(|slow| slow == root) {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        std::fs::read_dir(root).is_ok()
    }

    fn marked_remote(&self, path: &Path) -> bool {
        self.remote_folders
            .iter()
            .any(|folder| path.starts_with(folder))
    }
}

use std::fs;

use crate::library::disk::target_allowed;

/// The most entries of a folder looked at.
const LOOKED: usize = 2_000;
/// The entries `model_files_here` comes from.
const FILES_LOOKED: usize = 200;
/// The entries of a folder `has_models` looks at.
const PEEK: usize = 64;

/// One subfolder (S-19.23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct Entry {
    /// Its name.
    pub(crate) name: String,
    /// Whether it seems to hold models.
    pub(crate) has_models: bool,
    /// Whether its name starts with `.`.
    pub(crate) hidden: bool,
}

/// What decides the entries.
pub(crate) struct Rules<'a> {
    /// Whether a path is on one of this computer's own drives.
    pub(crate) local: &'a dyn Fn(&Path) -> bool,
    /// The Gateway's own folder of links to Ollama's files.
    pub(crate) links: &'a Path,
    /// The system's variables.
    pub(crate) var: &'a dyn Fn(&str) -> Option<OsString>,
}

/// A folder's listing.
#[derive(Debug, Clone, Default)]
pub(crate) struct Listed {
    /// Its subfolders, sorted.
    pub(crate) entries: Vec<Entry>,
    /// Whether more entries were there than were looked at.
    pub(crate) truncated: bool,
    /// The model files among its first 200 entries, by name.
    pub(crate) model_files_here: Vec<String>,
}

/// Whether `name` is a macOS metadata file's (S-19.45).
pub(crate) fn is_metadata(name: &str) -> bool {
    name.starts_with("._")
}

/// Whether `name` ends with `.<extension>`, letter case ignored.
pub(crate) fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Whether `name` is a `.gguf` or `.safetensors` file's.
fn is_model_file(name: &str) -> bool {
    has_extension(name, "gguf") || has_extension(name, "safetensors")
}

/// Whether `name` is a model's or adapter's settings file's.
fn is_config(name: &str) -> bool {
    name.eq_ignore_ascii_case("config.json") || name.eq_ignore_ascii_case("adapter_config.json")
}

/// The folder `folder`, read as `read`, listed.
pub(crate) fn listed(
    folder: &Path,
    read: fs::ReadDir,
    show_hidden: bool,
    rules: &Rules<'_>,
) -> Listed {
    let mut listed = Listed::default();
    for (at, entry) in read.enumerate() {
        if at >= LOOKED {
            listed.truncated = true;
            break;
        }
        let Some((name, kind)) = entry.ok().and_then(|entry| {
            Some((
                entry.file_name().into_string().ok()?,
                entry.file_type().ok()?,
            ))
        }) else {
            continue;
        };
        let hidden = name.starts_with('.');
        if is_metadata(&name) || (hidden && !show_hidden) {
            continue;
        }
        if at < FILES_LOOKED && !kind.is_dir() && is_model_file(&name) {
            listed.model_files_here.push(name.clone());
        }
        if let Some(entry) = folder_entry(folder, name, kind, rules) {
            listed.entries.push(entry);
        }
    }
    listed.entries.sort_by_cached_key(|entry| {
        let group = match (entry.has_models, entry.hidden) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        };
        (group, entry.name.to_lowercase(), entry.name.clone())
    });
    listed
        .model_files_here
        .sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    listed
}

/// Where the link at `link`, whose stored target is `stored`, leads, when
/// it may be followed: no other computer or device, no other app's private
/// folder (from the text, `\??\` and `\\?\` local forms read as local
/// paths), and on a drive `local` accepts.
pub(crate) fn judged_link(
    link: &Path,
    stored: &Path,
    local: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    target_allowed(link, stored).filter(|leads| local(leads))
}

/// The entry `name` of `folder`, of kind `kind` (not followed), when it is
/// a folder the browser lists.
fn folder_entry(
    folder: &Path,
    name: String,
    kind: fs::FileType,
    rules: &Rules<'_>,
) -> Option<Entry> {
    let place = folder.join(&name);
    if credential_folder(Path::new(&name)) || never_walked(&place, rules.links) {
        return None;
    }
    let real = if kind.is_symlink() {
        let stored = fs::read_link(&place).ok()?;
        judged_link(&place, &stored, rules.local)?;
        // Only now is it asked whether it is a folder.
        if !followable_where(&place, rules.local) || !fs::metadata(&place).ok()?.is_dir() {
            return None;
        }
        let real = plain(&fs::canonicalize(&place).ok()?)?;
        if is_private(&real) || never_walked(&real, rules.links) || !(rules.local)(&real) {
            return None;
        }
        real
    } else if kind.is_dir() {
        place.clone()
    } else {
        return None;
    };
    if system_folder(&real, rules.var).is_some() {
        return None;
    }
    let has_models = name.starts_with("models--") || holds_models(&place, rules, true);
    Some(Entry {
        hidden: name.starts_with('.'),
        name,
        has_models,
    })
}

/// Whether a model file, a settings file or a `models--...` folder is among
/// the first 64 entries of `folder`, or, when `deeper`, of a folder among
/// them (itself, not a link).
fn holds_models(folder: &Path, rules: &Rules<'_>, deeper: bool) -> bool {
    let Ok(read) = fs::read_dir(folder) else {
        return false;
    };
    let mut below = Vec::new();
    for entry in read.take(PEEK).flatten() {
        let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else {
            continue;
        };
        if is_metadata(&name) {
            continue;
        }
        if kind.is_dir() {
            if name.starts_with("models--") {
                return true;
            }
            let place = folder.join(&name);
            if deeper && !credential_folder(Path::new(&name)) && !never_walked(&place, rules.links)
            {
                below.push(place);
            }
        } else if is_model_file(&name) || is_config(&name) {
            return true;
        }
    }
    below
        .iter()
        .any(|folder| holds_models(folder, rules, false))
}

#[cfg(test)]
#[path = "browse-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "browse-allowed-tests.rs"]
mod allowed_tests;

#[cfg(test)]
#[path = "browse-drives-tests.rs"]
mod drives_tests;

#[cfg(test)]
#[path = "browse-entries-tests.rs"]
mod entries_tests;
