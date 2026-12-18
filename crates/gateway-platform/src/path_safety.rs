//! The places the Gateway keeps away from (S-2.18, S-2.19, S-19.16, S-19.21,
//! REQUIREMENTS R-55, R-56, R-68):
//!
//! - **Other apps' private folders** ([`PathPolicy::is_private`]): a path any
//!   of whose parts is named as one, letter case ignored, judged after `.` and
//!   `..` are worked out from the text. The same check judges where a path
//!   leads once the disk has resolved it (links followed): the caller gives
//!   the resolved path. On Windows a part is first cut at its first `:` (a
//!   stream name such as `::$INDEX_ALLOCATION`) and its trailing dots and
//!   spaces are left out, as Windows itself opens the folder so named. 8.3
//!   short names (`UNSLOT~1`) and links are judged only once resolved.
//! - **System folders** ([`PathPolicy::system_folder`]) and **credential and
//!   configuration folders** ([`PathPolicy::credential_folder`]), for the
//!   Hugging Face cache, scan folders and download folders.
//! - **Folders walks never enter** ([`PathPolicy::never_walked`]): the private
//!   folders, other apps' link folders and the Gateway's own folder of links
//!   to Ollama's files.
//! - **Windows logical drive classification** ([`Drives`]): classifies mapped
//!   drives via `QueryDosDeviceW` before `GetDriveTypeW` so remote/network or
//!   unattached drives are never touched.
//! - **Scan folder validation** ([`PathPolicy::check_scan_dir_text`],
//!   [`PathPolicy::check_scan_dir_on_disk`]): S-19.16's text and disk steps.

use crate::error::PlatformError;
use std::collections::{BTreeSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io::{self, Error, ErrorKind, Read as _};
use std::path::{Component, Path, PathBuf, Prefix};
#[cfg(any(test, feature = "test-support"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// Other apps' private folders.
const PRIVATE_FOLDERS: &[&str] = &[".unsloth"];

/// Other apps' folders of model links.
const LINK_FOLDERS: &[&str] = &[".studio_links"];

/// Credential and configuration folders.
const CREDENTIAL_FOLDERS: &[&str] = &[
    // Cloud and developer tools.
    ".aws",
    ".azure",
    ".config",
    ".docker",
    ".gcloud",
    ".huggingface",
    ".kaggle",
    ".kube",
    ".local",
    ".modelscope",
    ".ngc",
    // Keys.
    ".gnupg",
    ".pki",
    ".ssh",
    "keychains",
    "keyrings",
    // Password managers.
    ".1password",
    "1password",
    ".bitwarden",
    "bitwarden",
    ".password-store",
    // Mail and browser profiles.
    ".mozilla",
    "mozilla",
    ".thunderbird",
    "thunderbird",
];

/// Standard read cap (1 MiB) for configuration and `.env` files.
pub(crate) const READ_CAP: usize = 1 << 20;

/// How long a drive root has to answer.
const PROBE: Duration = Duration::from_secs(2);

/// S-2.19's refusal for being inside another app's private folder, after
/// the `<setting> (<path>) ` it starts with ([`private_problem`]).
pub(crate) const PRIVATE_REASON: &str =
    "is inside another app's private folder, which the Gateway never reads or writes.";

/// S-19.16 step 2's refusal for a network or device scan folder.
const SCAN_NETWORK_REFUSAL: &str = "A network or device path can't be a scan folder: only folders on this computer's drives may be named (Windows would contact the computer it names).";

pub(crate) const NO_ROOT_DIR: u32 = 1;
pub(crate) const REMOVABLE: u32 = 2;
pub(crate) const FIXED: u32 = 3;
#[cfg(any(test, feature = "test-support"))]
pub(crate) const REMOTE: u32 = 4;
pub(crate) const CDROM: u32 = 5;
pub(crate) const RAMDISK: u32 = 6;

const HOPS: usize = 32;

/// The drive roots being probed now, by any request.
static PROBING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// [`PROBING`], also after a panic elsewhere.
fn probing() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    PROBING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shared path-safety and scan-folder validation operations.
#[derive(Debug, Clone, Copy)]
pub struct PathPolicy;

impl PathPolicy {
    /// Standard read cap (1 MiB) for configuration and `.env` files.
    pub const READ_CAP: usize = READ_CAP;

    /// S-2.19's refusal suffix for another app's private folder.
    pub const PRIVATE_REASON: &'static str = PRIVATE_REASON;

    /// S-19.16 step 2's refusal for a network or device scan folder.
    pub const SCAN_NETWORK_REFUSAL: &'static str = SCAN_NETWORK_REFUSAL;

    /// `path` with `.` parts left out and each `..` taking away the part before
    /// it, from the text alone (a `..` with no part before it is kept).
    #[must_use]
    pub fn folded(path: &Path) -> PathBuf {
        folded(path)
    }

    /// Trims `text` and expands a leading `~`, `~/`, or `~\` against `home`.
    #[must_use]
    pub fn expand_tilde(text: &str, home: &Path) -> PathBuf {
        expand_tilde(text, home)
    }

    /// Strips a `\\?\` or `\??\` prefix when followed by an ASCII drive letter;
    /// returns `None` for non-drive verbatim/NT paths (UNC, volume GUIDs, devices).
    #[must_use]
    pub fn plain(target: &Path) -> Option<PathBuf> {
        plain(target)
    }

    /// Whether `path` is `folder` or inside it, both judged lexically, letter
    /// case ignored on Windows.
    #[must_use]
    pub fn is_at_or_inside(path: &Path, folder: &Path) -> bool {
        is_at_or_inside(path, folder)
    }

    /// Whether `path` is, or is inside, another app's private folder (S-2.19,
    /// R-55): from its text, or from where it leads when given resolved.
    #[must_use]
    pub fn is_private(path: &Path) -> bool {
        is_private(path)
    }

    /// S-2.19's refusal of `path`, named by `setting`, for being inside another
    /// app's private folder.
    #[must_use]
    pub fn private_problem(setting: &str, path: &str) -> String {
        private_problem(setting, path)
    }

    /// Whether `text` names another computer or device without contacting any
    /// remote computer: on Windows a UNC/device path or mapped network drive,
    /// and on Linux a path on a remote filesystem from `/proc/self/mountinfo`.
    #[must_use]
    pub fn is_network_path(text: &str) -> bool {
        is_network_path(text)
    }

    /// Refusal message when `setting` names network or device `path`.
    #[must_use]
    pub fn network_path_problem(setting: &str, path: &Path) -> String {
        network_path_problem(setting, path)
    }

    /// Whether `path`'s drive letter has no device right now.
    #[must_use]
    pub fn without_device(path: &Path) -> bool {
        without_device(path)
    }

    /// Whether `path` is a network/device path or lies on a drive letter with
    /// no device attached.
    #[must_use]
    pub fn untouchable(path: &Path) -> bool {
        untouchable(path)
    }

    /// Whether a part of `path` is named as a credential or configuration
    /// folder.
    #[must_use]
    pub fn credential_folder(path: &Path) -> bool {
        credential_folder(path)
    }

    /// The system folders of S-2.19 on this system, reading Windows overrides
    /// through `var`.
    pub fn system_folders(var: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
        system_folders(var)
    }

    /// The system folder that `path` is, or is inside, if any, with
    /// the system's variables read through `var`.
    pub fn system_folder(path: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        system_folder(path, var)
    }

    /// Whether `path` is, or is inside, another app's private folder or link
    /// folder, from its text: never entered, never deleted.
    #[must_use]
    pub fn other_apps_folder(path: &Path) -> bool {
        other_apps_folder(path)
    }

    /// Whether a walk through folders must not enter `path` (S-2.19, R-56,
    /// S-19.17): another app's private folder or link folder, or `ollama_links`.
    #[must_use]
    pub fn never_walked(path: &Path, ollama_links: &Path) -> bool {
        never_walked(path, ollama_links)
    }

    /// Resolves symlink `target` relative to `link`'s parent and verifies both
    /// raw and resolved forms pass path-safety checks without touching disk.
    #[must_use]
    pub fn target_allowed(link: &Path, target: &Path) -> Option<PathBuf> {
        target_allowed(link, target)
    }

    /// Whether every symlink component along `path` points to a safe local,
    /// non-private target (capped at 32 hops).
    #[must_use]
    pub fn followable(path: &Path) -> bool {
        followable(path)
    }

    /// Like [`PathPolicy::followable`], additionally requiring `allowed` to
    /// accept `path` and every intermediate symlink target before touching it.
    pub fn followable_where(path: &Path, allowed: &dyn Fn(&Path) -> bool) -> bool {
        followable_where(path, allowed)
    }

    /// Why links on the way to `path` may not be followed (S-2.18, S-19.22):
    /// [`LinkRefusal::Network`] when `path` or a stored target names another
    /// computer or device or lies outside places `local` accepts, else
    /// [`LinkRefusal::Refused`].
    #[must_use]
    pub fn links_refused(path: &Path, local: &dyn Fn(&Path) -> bool) -> Option<LinkRefusal> {
        links_refused(path, local)
    }

    /// Whether `path` is a folder itself, not a link (or junction) to one.
    #[must_use]
    pub fn is_real_folder(path: &Path) -> bool {
        is_real_folder(path)
    }

    /// Whether the file at `path` (a path with `/`) below the folder `base` is
    /// reached without following anything unjudged.
    #[must_use]
    pub fn plain_below(base: &Path, path: &str) -> bool {
        plain_below(base, path)
    }

    /// Reads UTF-8 text from `path` up to [`PathPolicy::READ_CAP`] bytes after
    /// verifying `!untouchable(path)`.
    ///
    /// # Errors
    /// Returns [`PlatformError::Io`] (`PermissionDenied` if untouchable,
    /// `InvalidData` if over 1 MiB or invalid UTF-8, or any file I/O error).
    pub fn read_capped(path: &Path) -> Result<String, PlatformError> {
        read_capped(path).map_err(PlatformError::from)
    }

    /// The bytes of the small file at `path`, at most `most` of them, once
    /// every link on the way is judged ([`PathPolicy::followable`]).
    #[must_use]
    pub fn read_judged(path: &Path, most: u64) -> Option<Vec<u8>> {
        read_judged(path, most)
    }

    /// S-19.16's steps 1 to 3 on trimmed `text`; when `setting` is `Some(name)`
    /// (such as `"--scan-dir"`), step 3 includes the `<name> (<text>)` prefix,
    /// otherwise it returns bare [`PathPolicy::PRIVATE_REASON`] for
    /// `local.scan_dirs`.
    ///
    /// # Errors
    /// Returns `ScanDirEmpty`, `ScanDirNetwork`, or `ScanDirPrivate`.
    pub fn check_scan_dir_early(text: &str, setting: Option<&str>) -> Result<(), PlatformError> {
        check_scan_dir_early(text, setting)
    }

    /// S-19.16's steps 7 and 8 on trimmed `text` (filesystem root and
    /// credential/configuration directories).
    ///
    /// # Errors
    /// Returns `ScanDirRoot` or `ScanDirCredential`.
    pub fn check_scan_dir_late(text: &str) -> Result<(), PlatformError> {
        check_scan_dir_late(text)
    }

    /// S-19.16's pure text steps (1-3 and 7-8) for a `local.scan_dirs` entry
    /// `text` (already trimmed).
    ///
    /// # Errors
    /// Returns a `ScanDir*` [`PlatformError`] variant when refused.
    pub fn check_scan_dir_text(text: &str) -> Result<(), PlatformError> {
        check_scan_dir_early(text, None)?;
        check_scan_dir_late(text)
    }

    /// All of S-19.16's steps in order for a scan folder written `text` and
    /// placed at `placed`, against protected OS folders `systems`. Pass
    /// `Some("--scan-dir")` for CLI arguments or `None` for `[local] scan_dirs`.
    ///
    /// # Errors
    /// Returns a `ScanDir*` [`PlatformError`] variant when refused.
    pub fn check_scan_dir_on_disk(
        text: &str,
        placed: &Path,
        setting: Option<&str>,
        systems: &[PathBuf],
    ) -> Result<PathBuf, PlatformError> {
        let text = text.trim();
        check_scan_dir_early(text, setting)?;
        // A drive letter with no device now (a network drive not connected) is
        // answered from the table, never touched.
        if without_device(placed) {
            return Err(PlatformError::ScanDirMissing);
        }
        if !followable(placed) {
            return Err(PlatformError::ScanDirNetwork);
        }
        let resolved = match fs::canonicalize(placed) {
            Ok(resolved) => resolved,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(PlatformError::ScanDirMissing);
            }
            Err(_) => return Err(PlatformError::ScanDirUnreadable),
        };
        let Some(resolved) = plain(&resolved) else {
            return Err(PlatformError::ScanDirNetwork);
        };
        if is_private(&resolved) {
            return Err(PlatformError::ScanDirPrivate {
                setting_and_path: setting.map(|name| (name.to_owned(), text.to_owned())),
            });
        }
        if !resolved.is_dir() {
            return Err(PlatformError::ScanDirNotDirectory);
        }
        check_scan_dir_late(text)?;
        if let Some(system) = systems
            .iter()
            .find(|system| is_at_or_inside(&resolved, system))
        {
            return Err(PlatformError::ScanDirSystem {
                system: system.clone(),
            });
        }
        if fs::read_dir(&resolved).is_err() {
            return Err(PlatformError::ScanDirUnreadable);
        }
        Ok(resolved)
    }
}

fn check_scan_dir_early(text: &str, setting: Option<&str>) -> Result<(), PlatformError> {
    if text.is_empty() {
        Err(PlatformError::ScanDirEmpty)
    } else if is_network_path(text) {
        Err(PlatformError::ScanDirNetwork)
    } else if is_private(Path::new(text)) {
        Err(PlatformError::ScanDirPrivate {
            setting_and_path: setting.map(|name| (name.to_owned(), text.to_owned())),
        })
    } else {
        Ok(())
    }
}

fn check_scan_dir_late(text: &str) -> Result<(), PlatformError> {
    if is_root(text) {
        Err(PlatformError::ScanDirRoot)
    } else if credential_folder(Path::new(text)) {
        Err(PlatformError::ScanDirCredential)
    } else {
        Ok(())
    }
}

/// Whether `text` names a bare drive or `/`: once `.` and `..` are worked out,
/// a drive or root and no folder. A leading `~` is the home folder, never a
/// root.
fn is_root(text: &str) -> bool {
    if text.starts_with('~') {
        return false;
    }
    let path = folded(Path::new(text));
    let mut parts = path.components().peekable();
    parts.peek().is_some()
        && parts.all(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
}

/// `path` with `.` parts left out and each `..` taking away the part before
/// it, from the text alone (a `..` with no part before it is kept).
pub(crate) fn folded(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir) => {}
                _ => parts.push(part),
            },
            _ => parts.push(part),
        }
    }
    parts.iter().collect()
}

/// Trims `text` and expands a leading `~`, `~/`, or `~\` against `home`.
pub(crate) fn expand_tilde(text: &str, home: &Path) -> PathBuf {
    let text = text.trim();
    match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(text),
    }
}

/// `path` without Windows' long-path prefix `\\?\` before a drive, then
/// [`folded`].
fn judged(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let plain = text
        .strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'));
    folded(plain.map_or(path, Path::new))
}

/// A folder or file name (a normal part of a path) as compared: in lower
/// case, and on Windows cut at its first `:` (what follows names a stream
/// of the same file or folder) and without its trailing dots and spaces,
/// which Windows leaves out when it opens it.
fn compared(name: &OsStr) -> String {
    let text = name.to_string_lossy().to_lowercase();
    if cfg!(windows) {
        let before_stream = text.split(':').next().unwrap_or_default();
        before_stream.trim_end_matches(['.', ' ']).to_owned()
    } else {
        text
    }
}

/// Whether any part of `path`, once [`judged`], is named as one of `names`.
fn has_part_named(path: &Path, names: &[&str]) -> bool {
    judged(path).components().any(|part| match part {
        Component::Normal(name) => names.contains(&compared(name).as_str()),
        _ => false,
    })
}

/// Whether `path` is, or is inside, another app's private folder (S-2.19,
/// R-55): from its text, or from where it leads when given resolved.
pub(crate) fn is_private(path: &Path) -> bool {
    has_part_named(path, PRIVATE_FOLDERS)
}

/// S-2.19's refusal of `path`, named by `setting`, for being inside another
/// app's private folder.
pub(crate) fn private_problem(setting: &str, path: &str) -> String {
    format!("{setting} ({path}) {PRIVATE_REASON}")
}

/// Whether a part of `path` is named as a credential or configuration
/// folder.
pub(crate) fn credential_folder(path: &Path) -> bool {
    has_part_named(path, CREDENTIAL_FOLDERS)
}

/// The system folders of S-2.19 on this system: on Windows `%SystemRoot%`
/// (else `C:\Windows`), `%ProgramFiles%` (else `C:\Program Files`) and
/// `%ProgramFiles(x86)%` (else `C:\Program Files (x86)`), read through
/// `var`.
pub(crate) fn system_folders(var: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    if cfg!(windows) {
        [
            ("SystemRoot", r"C:\Windows"),
            ("ProgramFiles", r"C:\Program Files"),
            ("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        ]
        .into_iter()
        .map(|(name, usual)| {
            var(name)
                .filter(|value| !value.is_empty())
                .map_or_else(|| PathBuf::from(usual), PathBuf::from)
        })
        .collect()
    } else {
        // Written as one text, so the list is not taken for route paths.
        let folders = if cfg!(target_os = "macos") {
            "/System /Library /dev /etc /private/etc /tmp /private/tmp /var /private/var"
        } else {
            "/proc /sys /dev /etc /boot /run"
        };
        folders.split(' ').map(PathBuf::from).collect()
    }
}

/// The parts of `path`, [`judged`], each as [`compared`] on Windows (where
/// letter case is ignored) and as written elsewhere.
fn parts(path: &Path) -> Vec<String> {
    judged(path)
        .components()
        .map(|part| match part {
            Component::Normal(name) if cfg!(windows) => compared(name),
            other if cfg!(windows) => other.as_os_str().to_string_lossy().to_lowercase(),
            other => other.as_os_str().to_string_lossy().into_owned(),
        })
        .collect()
}

/// Whether `path` is `folder` or inside it, both [`judged`], letter case
/// ignored on Windows.
pub(crate) fn is_at_or_inside(path: &Path, folder: &Path) -> bool {
    parts(path).starts_with(&parts(folder))
}

/// The system folder that `path` is, or is inside, if any, with the
/// system's variables read through `var`.
pub(crate) fn system_folder(
    path: &Path,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    system_folders(var)
        .into_iter()
        .find(|folder| is_at_or_inside(path, folder))
}

/// Whether a walk through folders must not enter `path` (S-2.19, R-56,
/// S-19.17): another app's private folder or link folder, or the Gateway's
/// own folder of links to Ollama's files, `ollama_links`, or a folder in it.
pub(crate) fn never_walked(path: &Path, ollama_links: &Path) -> bool {
    other_apps_folder(path) || is_at_or_inside(path, ollama_links)
}

/// Whether `path` is, or is inside, another app's private folder or link
/// folder, from its text: never entered, never deleted.
pub(crate) fn other_apps_folder(path: &Path) -> bool {
    is_private(path) || has_part_named(path, LINK_FOLDERS)
}

/// Crate-private abstraction over Windows logical drive-letter tables and
/// Linux mount tables.
pub(crate) trait Table: fmt::Debug + Send + Sync {
    fn letters(&self) -> Vec<char>;
    fn target(&self, letter: char) -> Option<String>;
    fn kind(&self, letter: char) -> u32;
    fn root(&self, letter: char) -> PathBuf {
        PathBuf::from(format!("{letter}:\\"))
    }
    fn answers(&self, root: &Path) -> bool {
        fs::read_dir(root).is_ok()
    }
    fn marked_remote(&self, _path: &Path) -> bool {
        false
    }
    /// The roots that may appear as allowed places and are probed by
    /// [`drive_roots`]: the fixed drive letters by default.
    fn candidate_roots(&self) -> Vec<PathBuf> {
        self.letters()
            .into_iter()
            .filter(|letter| classify(self, *letter) == DriveKind::Fixed)
            .map(|letter| self.root(letter))
            .collect()
    }
}

/// Why links on the way to a path may not be followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefusal {
    /// A link's stored target names another computer or device (S-2.18).
    Network,
    /// A link's target is refused otherwise: another app's private folder,
    /// a device without a drive, too many hops, or unreadable.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DriveKind {
    Fixed,
    OtherLocal,
    Remote,
    Absent,
}

/// Where a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrivePlace {
    /// On one of this computer's drives: it may be looked at.
    Local,
    /// On another computer, or not known: never touched.
    Remote,
    /// On a drive letter not in use: nothing is there.
    Absent,
}

/// Opaque logical drive-letter classifier and bounded root prober; all fields
/// are private.
#[derive(Debug, Clone)]
pub struct Drives(Arc<dyn Table>);

impl Default for Drives {
    fn default() -> Self {
        Self::system()
    }
}

impl Drives {
    /// Handle backed by the operating system's logical drive table.
    #[must_use]
    pub fn system() -> Self {
        Self(Arc::new(SystemDriveTable))
    }

    /// Enables querying the operating system's drive table for the running
    /// process when compiled with `test-support` (leaving unit tests isolated
    /// unless a `StandIn` is installed). No-op in production builds, which
    /// always query the OS drive table directly.
    pub fn enable_process_drives() {
        #[cfg(any(test, feature = "test-support"))]
        USE_SYSTEM_DRIVES.store(true, Ordering::Relaxed);
    }

    /// Extracts the uppercase ASCII drive letter prefix of `path`, if present.
    #[must_use]
    pub fn drive_letter(path: &Path) -> Option<char> {
        drive_letter(path)
    }

    /// Determines the [`DrivePlace`] of `path` without touching remote drives.
    #[must_use]
    pub fn place_of(&self, path: &Path) -> DrivePlace {
        place_of(self.0.as_ref(), path)
    }

    /// Whether `path` lies on one of this computer's own drives.
    #[must_use]
    pub fn is_local(&self, path: &Path) -> bool {
        self.place_of(path) == DrivePlace::Local
    }

    /// Whether `path` begins with a removable, optical, or RAM local drive
    /// letter.
    #[must_use]
    pub fn is_removable(&self, path: &Path) -> bool {
        drive_letter(path).map(|letter| classify(self.0.as_ref(), letter))
            == Some(DriveKind::OtherLocal)
    }

    /// Roots of the fixed drives in this table that respond within 2 seconds,
    /// all probed concurrently in letter order. A hung root holds at most one
    /// background probe thread across requests.
    #[must_use]
    pub fn fixed_roots(&self) -> Vec<PathBuf> {
        drive_roots(&self.0)
    }
}

/// Whether `target` names a local disk, optical, or floppy volume
/// (`\Device\HarddiskVolume<n>`, `\Device\CdRom<n>`, `\Device\Floppy<n>`,
/// letter case ignored). Anything else (network redirectors, `\Device\Mup`,
/// WebDAV, devices not known) counts as another computer's.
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

/// Whether `path` is on another computer's drive by `table`: its drive
/// letter's device is not known local, or its type is remote or not known.
pub(crate) fn names_another_computer(table: &dyn Table, path: &Path) -> bool {
    table.marked_remote(path)
        || drive_letter(path).is_some_and(|letter| classify(table, letter) == DriveKind::Remote)
}

#[cfg(any(test, feature = "test-support"))]
static STAND_IN: Mutex<Option<Arc<dyn Table>>> = Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
static USE_SYSTEM_DRIVES: AtomicBool = AtomicBool::new(false);

/// [`names_another_computer`] by Windows' own table; in unit tests by the
/// stand-in put in place (`StandIn`), else no drive is another computer's so
/// no real drive is ever asked about.
pub(crate) fn on_another_computer(path: &Path) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    {
        let stand_in = STAND_IN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(table) = stand_in {
            return names_another_computer(table.as_ref(), path);
        }
        if !USE_SYSTEM_DRIVES.load(Ordering::Relaxed) {
            return false;
        }
    }
    names_another_computer(&SystemDriveTable, path)
}

/// Whether `path`'s drive letter has no device in `table` now. A remembered
/// network drive that is not connected can be such a letter, and touching it
/// would make Windows reconnect it (and sign in), so such a path is answered
/// from its text only, never touched.
pub(crate) fn has_no_device(table: &dyn Table, path: &Path) -> bool {
    drive_letter(path).is_some_and(|letter| table.target(letter).is_none())
}

/// [`has_no_device`] by Windows' own table; in unit tests by the stand-in put
/// in place, else never.
pub(crate) fn without_device(path: &Path) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    {
        let stand_in = STAND_IN
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(table) = stand_in {
            return has_no_device(table.as_ref(), path);
        }
        if !USE_SYSTEM_DRIVES.load(Ordering::Relaxed) {
            return false;
        }
    }
    cfg!(windows) && has_no_device(&SystemDriveTable, path)
}

/// A stand-in table put in place for the rest of a unit test, until dropped.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug)]
pub struct StandIn;

#[cfg(any(test, feature = "test-support"))]
impl StandIn {
    pub(crate) fn put(table: Arc<dyn Table>) -> Self {
        *STAND_IN.lock().unwrap_or_else(PoisonError::into_inner) = Some(table);
        Self
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for StandIn {
    fn drop(&mut self) {
        *STAND_IN.lock().unwrap_or_else(PoisonError::into_inner) = None;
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
pub(crate) fn classify<T: Table + ?Sized>(table: &T, letter: char) -> DriveKind {
    classify_at(table, letter, 0)
}

/// [`classify`], `depth` letters put on folders deep.
fn classify_at<T: Table + ?Sized>(table: &T, letter: char, depth: usize) -> DriveKind {
    let Some(target) = table.target(letter) else {
        return DriveKind::Absent;
    };
    if let Some(folder) = target.strip_prefix(r"\??\") {
        // A letter put on a folder (`subst`): that folder's drive decides,
        // by the same table.
        return match drive_letter(Path::new(folder)) {
            Some(other) if other != letter && depth < 4 => classify_at(table, other, depth + 1),
            _ => DriveKind::Remote,
        };
    }
    if !local_device(&target) {
        return DriveKind::Remote;
    }
    match table.kind(letter) {
        FIXED => DriveKind::Fixed,
        REMOVABLE | CDROM | RAMDISK => DriveKind::OtherLocal,
        NO_ROOT_DIR => DriveKind::Absent,
        _ => DriveKind::Remote,
    }
}

/// Where the full path `path` is. On Windows a path without a drive letter
/// counts as another computer's; elsewhere every path is local.
pub(crate) fn place_of(table: &dyn Table, path: &Path) -> DrivePlace {
    if table.marked_remote(path) {
        return DrivePlace::Remote;
    }
    if !cfg!(windows) {
        return DrivePlace::Local;
    }
    match drive_letter(path).map(|letter| classify(table, letter)) {
        Some(DriveKind::Fixed | DriveKind::OtherLocal) => DrivePlace::Local,
        Some(DriveKind::Absent) => DrivePlace::Absent,
        Some(DriveKind::Remote) | None => DrivePlace::Remote,
    }
}

/// This computer's own table.
#[derive(Debug, Clone, Copy, Default)]
struct SystemDriveTable;

#[cfg(windows)]
impl Table for SystemDriveTable {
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
impl Table for SystemDriveTable {
    fn letters(&self) -> Vec<char> {
        Vec::new()
    }

    fn target(&self, _: char) -> Option<String> {
        None
    }

    fn kind(&self, _: char) -> u32 {
        0
    }

    /// Reads `/proc/self/mountinfo` on Linux only; the path is never statted
    /// or resolved on disk (S-2.18).
    fn marked_remote(&self, path: &Path) -> bool {
        crate::system::is_remote_mount(path)
    }

    /// Active local external-drive mount points under `/media` or `/mnt`
    /// (S-19.45), excluding private, credential and system folders.
    fn candidate_roots(&self) -> Vec<PathBuf> {
        crate::system::external_mount_roots()
            .into_iter()
            .filter(|root| {
                !is_private(root)
                    && !credential_folder(root)
                    && system_folder(root, &|_| None).is_none()
            })
            .collect()
    }
}

/// The candidate roots in `table` that can be listed within [`PROBE`], all
/// probed at once, in order. A root whose earlier probe has not ended is left
/// out and not probed again, so a hung drive holds one thread, not one per
/// request.
pub(crate) fn drive_roots(table: &Arc<dyn Table>) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = table.candidate_roots();
    let (send, receive) = mpsc::channel();
    for (at, root) in roots.iter().enumerate() {
        if !probing().insert(root.clone()) {
            continue;
        }
        let (table, owned, send) = (Arc::clone(table), root.clone(), send.clone());
        let started = std::thread::Builder::new()
            .name("drive-probe".to_owned())
            .spawn(move || {
                let answers = table.answers(&owned);
                probing().remove(&owned);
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

/// Whether `text` names another computer or device without contacting any
/// remote computer: on Windows a UNC/device path or a mapped network drive;
/// on every platform a path on a filesystem the drive table marks remote.
pub(crate) fn is_network_path(text: &str) -> bool {
    let text = text.trim();
    let windows_form = cfg!(windows)
        && (text.starts_with(r"\??\")
            || text
                .get(..2)
                .is_some_and(|start| start.chars().all(|c| c == '\\' || c == '/')));
    windows_form || on_another_computer(&judged(Path::new(text)))
}

/// S-2.18's refusal message when `setting` names network or device `path`.
pub(crate) fn network_path_problem(setting: &str, path: &Path) -> String {
    format!(
        "{setting} ({}) is a network or device path; only files and folders on this computer's drives may be named (Windows would contact the computer it names)",
        path.display()
    )
}

/// Whether `path` is a network/device path or lies on a drive letter with no
/// device attached right now.
pub(crate) fn untouchable(path: &Path) -> bool {
    is_network_path(&path.to_string_lossy()) || without_device(path)
}

/// Reads UTF-8 text from `path` up to [`READ_CAP`] bytes after verifying
/// `!untouchable(path)`.
pub(crate) fn read_capped(path: &Path) -> io::Result<String> {
    if untouchable(path) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "a network or device path, or a drive with no device now, is never read",
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(u64::try_from(READ_CAP).unwrap_or(u64::MAX) + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > READ_CAP {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "the file is larger than 1 MiB",
        ));
    }
    String::from_utf8(bytes).map_err(|_| Error::new(ErrorKind::InvalidData, "not UTF-8 text"))
}

/// `target` without a `\\?\` or `\??\` prefix before a drive letter; `None`
/// for non-drive verbatim/NT paths (UNC, volume GUIDs, devices).
pub(crate) fn plain(target: &Path) -> Option<PathBuf> {
    let text = target.to_string_lossy();
    let Some(rest) = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\??\"))
    else {
        return Some(target.to_path_buf());
    };
    let bytes = rest.as_bytes();
    let drive = bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
        && bytes.get(2).is_none_or(|byte| matches!(byte, b'\\' | b'/'));
    drive.then(|| PathBuf::from(rest))
}

fn allowed_text(path: &Path) -> bool {
    !is_network_path(&path.to_string_lossy()) && !is_private(path) && !without_device(path)
}

/// Where symlink `target` at `link` leads when both raw and resolved forms
/// pass path-safety checks from their text alone.
pub(crate) fn target_allowed(link: &Path, target: &Path) -> Option<PathBuf> {
    let target = plain(target)?;
    if !allowed_text(&target) {
        return None;
    }
    let folder = link.parent().unwrap_or(Path::new(""));
    let leads = folded(&folder.join(&target));
    allowed_text(&leads).then_some(leads)
}

/// Whether every symlink component along `path` points to a safe local,
/// non-private target (capped at [`HOPS`]).
pub(crate) fn followable(path: &Path) -> bool {
    followable_where(path, &|_| true)
}

/// Like [`followable`], additionally requiring `allowed` to accept `path` and
/// every intermediate symlink target before touching it.
pub(crate) fn followable_where(path: &Path, allowed: &dyn Fn(&Path) -> bool) -> bool {
    let Some(path) = plain(path) else {
        return false;
    };
    if !allowed_text(&path) || !allowed(&path) {
        return false;
    }
    let mut pending: VecDeque<OsString> = path
        .components()
        .map(|part| part.as_os_str().to_owned())
        .collect();
    let mut current = PathBuf::new();
    let mut hops = 0;
    while let Some(part) = pending.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::CurDir) | None => continue,
            Some(Component::ParentDir) => {
                current.pop();
                continue;
            }
            Some(Component::Prefix(_) | Component::RootDir) => {
                current.push(&part);
                continue;
            }
            Some(Component::Normal(_)) => current.push(&part),
        }
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            // Nothing there: nothing further can be followed.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
            // Any other answer: nothing is guessed.
            Err(_) => return false,
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        hops += 1;
        let Ok(stored) = fs::read_link(&current) else {
            return false;
        };
        if hops > HOPS {
            return false;
        }
        let Some(leads) = target_allowed(&current, &stored).filter(|leads| allowed(leads)) else {
            return false;
        };
        let rest: Vec<OsString> = pending.drain(..).collect();
        pending.extend(leads.components().map(|part| part.as_os_str().to_owned()));
        pending.extend(rest);
        current = PathBuf::new();
    }
    true
}

/// Why links on the way to `path` may not be followed: another computer or
/// device ([`LinkRefusal::Network`]) or a refused target
/// ([`LinkRefusal::Refused`]); `None` when every link may be followed.
fn links_refused(path: &Path, local: &dyn Fn(&Path) -> bool) -> Option<LinkRefusal> {
    let Some(path) = plain(path) else {
        return Some(LinkRefusal::Network);
    };
    if is_network_path(&path.to_string_lossy()) || !local(&path) {
        return Some(LinkRefusal::Network);
    }
    if is_private(&path) || without_device(&path) {
        return Some(LinkRefusal::Refused);
    }
    let mut pending: VecDeque<OsString> = path
        .components()
        .map(|part| part.as_os_str().to_owned())
        .collect();
    let mut current = PathBuf::new();
    let mut hops = 0usize;
    while let Some(part) = pending.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::CurDir) | None => continue,
            Some(Component::ParentDir) => {
                current.pop();
                continue;
            }
            Some(Component::Prefix(_) | Component::RootDir) => {
                current.push(&part);
                continue;
            }
            Some(Component::Normal(_)) => current.push(&part),
        }
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(_) => return Some(LinkRefusal::Refused),
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        hops += 1;
        let Ok(stored) = fs::read_link(&current) else {
            return Some(LinkRefusal::Refused);
        };
        if hops > HOPS {
            return Some(LinkRefusal::Refused);
        }
        let leads = match judged_target(&current, &stored, local) {
            Ok(leads) => leads,
            Err(refusal) => return Some(refusal),
        };
        let rest: Vec<OsString> = pending.drain(..).collect();
        pending.extend(leads.components().map(|part| part.as_os_str().to_owned()));
        pending.extend(rest);
        current = PathBuf::new();
    }
    None
}

/// Stored target of the symlink at `link`, folded from the link's folder, or
/// why it may not be followed.
fn judged_target(
    link: &Path,
    stored: &Path,
    local: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, LinkRefusal> {
    let target = plain(stored).ok_or(LinkRefusal::Network)?;
    if is_network_path(&target.to_string_lossy()) {
        return Err(LinkRefusal::Network);
    }
    if is_private(&target) || without_device(&target) {
        return Err(LinkRefusal::Refused);
    }
    let folder = link.parent().unwrap_or(Path::new(""));
    let leads = folded(&folder.join(&target));
    if is_network_path(&leads.to_string_lossy()) || !local(&leads) {
        return Err(LinkRefusal::Network);
    }
    if is_private(&leads) || without_device(&leads) {
        return Err(LinkRefusal::Refused);
    }
    Ok(leads)
}

/// Whether `path` is a folder itself, not a link (or junction) to one.
pub(crate) fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
}

/// Whether the file at `path` (a path with `/`) below the folder `base` is
/// reached without following anything unjudged: every folder on the way is
/// a folder itself, never a link or junction (such a folder is never
/// entered), and the file, when it is a link, may be followed
/// ([`followable`]).
pub(crate) fn plain_below(base: &Path, path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let Some((last, folders)) = parts.split_last() else {
        return false;
    };
    let mut place = base.to_path_buf();
    for folder in folders {
        place.push(folder);
        if !is_real_folder(&place) {
            return false;
        }
    }
    place.push(last);
    match fs::symlink_metadata(&place) {
        Ok(meta) if meta.file_type().is_symlink() => followable(&place),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The bytes of the small file at `path`, at most `most` of them, once
/// every link on the way is judged ([`followable`]); `None` when it may not
/// be followed, cannot be read or is longer than `most` bytes. It is opened
/// for reading only.
pub(crate) fn read_judged(path: &Path, most: u64) -> Option<Vec<u8>> {
    if !followable(path) {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (u64::try_from(bytes.len()).ok()? <= most).then_some(bytes)
}

/// Whether `name` is a filesystem path location (`/` or `\` prefix, or drive
/// prefix `C:\` / `C:/`, `S-9.8`).
#[must_use]
pub fn is_location_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with(['/', '\\'])
        || (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && matches!(bytes.get(2), Some(b'\\' | b'/')))
}

/// Derives the public model name for `name`: non-location names pass
/// through unchanged, Hugging Face cache snapshot paths become `owner/repo`,
/// and local `.gguf` paths become the file stem.
#[must_use]
pub fn public_model_name(name: &str) -> String {
    if !is_location_name(name) {
        return name.to_owned();
    }
    let slashed = name.replace('\\', "/");
    let parts: Vec<&str> = slashed.split('/').collect();
    for pair in parts.windows(2) {
        if let [first, "snapshots"] = pair
            && let Some(rest) = first.strip_prefix("models--")
        {
            return rest.replace("--", "/");
        }
    }
    let last = slashed
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let stem = match last.len().checked_sub(5) {
        Some(at)
            if last
                .get(at..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".gguf")) =>
        {
            last.get(..at).unwrap_or_default()
        }
        _ => last,
    };
    if stem.is_empty() {
        name.to_owned()
    } else {
        stem.to_owned()
    }
}

/// Unique `(device_or_volume, file_index_or_inode)` identity of `path` without
/// locking the file.
#[must_use]
pub fn file_identity(path: &Path) -> Option<(u64, u64)> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, GetFileInformationByHandle,
        };
        let file = fs::OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)
            .ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        #[expect(
            unsafe_code,
            reason = "a file's identity is read only through the Windows API (windows-sys)"
        )]
        // SAFETY: `file` is open for the call and `info` lives through it.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
        (read != 0).then(|| {
            let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
            (u64::from(info.dwVolumeSerialNumber), index)
        })
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        None
    }
}

/// Expands Windows 8.3 short path components via `GetLongPathNameW` (no-op on
/// non-Windows platforms or when expansion fails).
#[must_use]
pub fn long_path_name(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
        use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut buffer = vec![0u16; 1024];
        for _ in 0..2 {
            let Ok(capacity) = u32::try_from(buffer.len()) else {
                break;
            };
            #[expect(
                unsafe_code,
                reason = "a file's long name is read only through the Windows API (windows-sys)"
            )]
            // SAFETY: `wide` is NUL-terminated and `buffer` holds `capacity` UTF-16 units.
            let written = unsafe { GetLongPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), capacity) };
            let Ok(written) = usize::try_from(written) else {
                break;
            };
            if written == 0 || written > 32_768 {
                break;
            }
            if written < buffer.len() {
                buffer.truncate(written);
                return PathBuf::from(OsString::from_wide(&buffer));
            }
            buffer = vec![0u16; written + 1];
        }
        path.to_path_buf()
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// Attributes, size, link count, and `(volume, index)` read directly from an
/// open Windows file handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandleFileFacts {
    /// Raw `dwFileAttributes` on Windows (`0` elsewhere).
    pub attributes: u32,
    /// Whether the handle refers to a reparse point (symlink or junction).
    pub is_reparse_point: bool,
    /// Whether the handle refers to a directory.
    pub is_directory: bool,
    /// File size in bytes.
    pub size: u64,
    /// Number of hard-link names (`nNumberOfLinks` on Windows, `nlink` on Unix).
    pub link_count: u64,
    /// `(volume_or_dev, file_index_or_inode)`.
    pub identity: (u64, u64),
}

/// Opens `path` on Windows without following a final reparse point
/// (`FILE_FLAG_OPEN_REPARSE_POINT`, plus `FILE_FLAG_BACKUP_SEMANTICS` when
/// `allow_directory` and `DELETE` access when `delete`).
///
/// # Errors
/// Returns an [`io::Error`] if opening fails or on non-Windows platforms.
pub fn open_reparse_entry(
    path: &Path,
    delete: bool,
    allow_directory: bool,
) -> io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
        };
        let access = if delete {
            DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
        } else {
            FILE_READ_ATTRIBUTES | SYNCHRONIZE
        };
        let flags = if allow_directory {
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
        fs::OpenOptions::new()
            .access_mode(access)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(flags)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, delete, allow_directory);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "open_reparse_entry is only supported on Windows",
        ))
    }
}

/// Resolves the normalized final path of an open `File` handle on Windows via
/// `GetFinalPathNameByHandleW`.
///
/// # Errors
/// Returns an [`io::Error`] if the handle cannot be queried or on non-Windows.
pub fn final_handle_path(file: &fs::File) -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW,
        };
        let mut buffer = vec![0u16; 512];
        loop {
            let capacity = u32::try_from(buffer.len()).map_err(io::Error::other)?;
            #[expect(
                unsafe_code,
                reason = "an open file's own path is read only through the Windows API (windows-sys)"
            )]
            // SAFETY: `file` is open for the call and `buffer` holds `capacity` UTF-16 units.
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
                return Ok(PathBuf::from(OsString::from_wide(&buffer)));
            }
            if written > 32_768 {
                return Err(io::Error::other("final path exceeds 32768 UTF-16 units"));
            }
            buffer = vec![0u16; written + 1];
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "final_handle_path is only supported on Windows",
        ))
    }
}

/// Reads [`HandleFileFacts`] directly from an open `File` handle.
///
/// # Errors
/// Returns an [`io::Error`] if querying the handle metadata fails.
pub fn handle_file_facts(file: &fs::File) -> io::Result<HandleFileFacts> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        #[expect(
            unsafe_code,
            reason = "a file's number of names is read only through the Windows API (windows-sys)"
        )]
        // SAFETY: `file` is open for the call and `info` lives through it.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
        let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        Ok(HandleFileFacts {
            attributes: info.dwFileAttributes,
            is_reparse_point: info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
            is_directory: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
            size,
            link_count: u64::from(info.nNumberOfLinks),
            identity: (u64::from(info.dwVolumeSerialNumber), index),
        })
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = file.metadata()?;
        Ok(HandleFileFacts {
            attributes: 0,
            is_reparse_point: meta.file_type().is_symlink(),
            is_directory: meta.is_dir(),
            size: meta.len(),
            link_count: meta.nlink(),
            identity: (meta.dev(), meta.ino()),
        })
    }
    #[cfg(not(any(windows, unix)))]
    {
        let meta = file.metadata()?;
        Ok(HandleFileFacts {
            attributes: 0,
            is_reparse_point: meta.file_type().is_symlink(),
            is_directory: meta.is_dir(),
            size: meta.len(),
            link_count: 1,
            identity: (0, 0),
        })
    }
}

/// Marks an open Windows `File` handle (opened with `DELETE` access) for
/// deletion via `SetFileInformationByHandle(..., FileDispositionInfo,...)`.
///
/// # Errors
/// Returns an [`io::Error`] if Windows rejects the disposition or on
/// non-Windows platforms.
pub fn mark_handle_deleted(file: &fs::File) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
        };
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        let size = u32::try_from(size_of::<FILE_DISPOSITION_INFO>()).map_err(io::Error::other)?;
        #[expect(
            unsafe_code,
            reason = "a file is deleted through its own handle only through the Windows API (windows-sys)"
        )]
        // SAFETY: `file` is open with DELETE access and `info` lives through the call.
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
    #[cfg(not(windows))]
    {
        let _ = file;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "mark_handle_deleted is only supported on Windows",
        ))
    }
}

/// Owner PID marker filename inside `llama-cpu-<16-hex>` runtime folders.
pub const CPU_COPY_OWNER_FILE: &str = "runvil-gateway-owner.pid";

/// Directory name prefix for processor-only `llama.cpp` copies.
pub const CPU_COPY_PREFIX: &str = "llama-cpu-";

/// Whether `name` has the CPU fallback copy folder shape `llama-cpu-<16-hex>`.
#[must_use]
pub fn is_cpu_copy_name(name: &str) -> bool {
    name.strip_prefix(CPU_COPY_PREFIX)
        .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Reads the owner PID from `<folder>/runvil-gateway-owner.pid` (up to 64 bytes).
#[must_use]
pub fn cpu_copy_owner(folder: &Path) -> Option<u32> {
    let mut text = String::new();
    fs::File::open(folder.join(CPU_COPY_OWNER_FILE))
        .ok()?
        .take(64)
        .read_to_string(&mut text)
        .ok()?;
    text.trim().parse().ok()
}

/// Returns an unmapped Windows drive letter in `D..=Z` for unit tests (`None`
/// on non-Windows platforms).
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[must_use]
pub fn unused_drive_letter() -> Option<char> {
    if !cfg!(windows) {
        return None;
    }
    let used = SystemDriveTable.letters();
    (b'D'..=b'Z')
        .rev()
        .map(char::from)
        .find(|letter| !used.contains(letter))
}

/// Crate-internal fake drive table backing [`FakeDrives`] in tests.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub(crate) struct Fake {
    pub(crate) drives: Vec<(char, Option<String>, u32, PathBuf)>,
    pub(crate) asked: Mutex<Vec<char>>,
    pub(crate) probed: Mutex<Vec<PathBuf>>,
    pub(crate) slow: Vec<PathBuf>,
    pub(crate) remote_folders: Vec<PathBuf>,
    pub(crate) mounted_roots: Vec<PathBuf>,
}

#[cfg(any(test, feature = "test-support"))]
impl Fake {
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

#[cfg(any(test, feature = "test-support"))]
impl Table for Fake {
    fn letters(&self) -> Vec<char> {
        self.drives.iter().map(|drive| drive.0).collect()
    }

    fn target(&self, letter: char) -> Option<String> {
        self.find(letter).and_then(|drive| drive.1.clone())
    }

    fn kind(&self, letter: char) -> u32 {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(letter);
        self.find(letter).map_or(NO_ROOT_DIR, |drive| drive.2)
    }

    fn root(&self, letter: char) -> PathBuf {
        self.find(letter).map_or_else(
            || PathBuf::from(format!("{letter}:\\")),
            |drive| drive.3.clone(),
        )
    }

    fn answers(&self, root: &Path) -> bool {
        self.probed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(root.to_path_buf());
        if self.slow.iter().any(|slow| slow == root) {
            std::thread::sleep(Duration::from_secs(3));
        }
        fs::read_dir(root).is_ok()
    }

    fn marked_remote(&self, path: &Path) -> bool {
        self.remote_folders
            .iter()
            .any(|folder| path.starts_with(folder))
    }

    fn candidate_roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = self
            .letters()
            .into_iter()
            .filter(|letter| classify(self, *letter) == DriveKind::Fixed)
            .map(|letter| self.root(letter))
            .collect();
        roots.extend(
            self.mounted_roots
                .iter()
                .filter(|root| !self.marked_remote(root))
                .cloned(),
        );
        roots
    }
}

/// Encapsulated fake drive table for unit tests (`test-support` feature only);
/// all fields are private so no internal mutexes leak across crate boundaries.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct FakeDrives {
    inner: Fake,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeDrives {
    /// Empty fake drive table with no mapped drive letters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Fake drive table mapping only the drive letter of `std::env::temp_dir()`
    /// as a fixed local disk.
    #[must_use]
    pub fn here() -> Self {
        Self {
            inner: Fake::here(),
        }
    }

    /// Registers a fixed drive (`DRIVE_FIXED`) at `letter`.
    pub fn push_fixed(&mut self, letter: char, target: &str, root: impl Into<PathBuf>) {
        self.inner
            .drives
            .push((letter, Some(target.to_owned()), FIXED, root.into()));
    }

    /// Registers a removable drive (`DRIVE_REMOVABLE`) at `letter`.
    pub fn push_removable(&mut self, letter: char, target: &str, root: impl Into<PathBuf>) {
        self.inner
            .drives
            .push((letter, Some(target.to_owned()), REMOVABLE, root.into()));
    }

    /// Registers a remote drive (`DRIVE_REMOTE`) at `letter`.
    pub fn push_remote(&mut self, letter: char, target: &str, root: impl Into<PathBuf>) {
        self.inner
            .drives
            .push((letter, Some(target.to_owned()), REMOTE, root.into()));
    }

    /// Marks `root` to sleep 3 seconds when probed by [`Drives::fixed_roots`].
    pub fn push_slow(&mut self, root: impl Into<PathBuf>) {
        self.inner.slow.push(root.into());
    }

    /// Marks local directory `folder` as remote in test stand-ins.
    pub fn push_remote_folder(&mut self, folder: impl Into<PathBuf>) {
        self.inner.remote_folders.push(folder.into());
    }

    /// Registers a mounted external-drive root offered by
    /// [`Drives::fixed_roots`] (and tested alongside fixed roots).
    pub fn push_mounted_root(&mut self, root: impl Into<PathBuf>) {
        self.inner.mounted_roots.push(root.into());
    }

    /// Returns a drive letter not mapped in this table.
    #[must_use]
    pub fn no_device_letter(&self) -> char {
        self.inner.no_device_letter()
    }

    /// Converts this fake table into a shared [`Drives`] handle and returns an
    /// optional inspector attached to the same underlying state.
    #[must_use]
    pub fn into_drives(self) -> Drives {
        Drives(Arc::new(self.inner))
    }

    /// Converts this fake table into `(Drives, FakeDrivesProbe)` sharing state
    /// so tests can inspect probed roots and queried drive letters after running.
    #[must_use]
    pub fn into_probed_drives(self) -> (Drives, FakeDrivesProbe) {
        let shared = Arc::new(self.inner);
        let drives = Drives(Arc::clone(&shared) as Arc<dyn Table>);
        (drives, FakeDrivesProbe(shared))
    }

    /// Installs this fake table as the process-wide stand-in until the returned
    /// [`StandIn`] guard is dropped.
    #[must_use]
    pub fn install(self) -> StandIn {
        StandIn::put(Arc::new(self.inner))
    }

    /// Installs this fake table as the process-wide stand-in and returns a
    /// [`Drives`] handle backed by the same fake table.
    #[must_use]
    pub fn install_and_drives(self) -> (StandIn, Drives) {
        let shared = Arc::new(self.inner);
        let guard = StandIn::put(Arc::clone(&shared) as Arc<dyn Table>);
        (guard, Drives(shared))
    }
}

/// Read-only inspector for [`FakeDrives::into_probed_drives`] (`test-support`
/// only).
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct FakeDrivesProbe(Arc<Fake>);

#[cfg(any(test, feature = "test-support"))]
impl FakeDrivesProbe {
    /// Drive letters whose `GetDriveTypeW` kind was queried.
    #[must_use]
    pub fn asked(&self) -> Vec<char> {
        self.0
            .asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Root paths probed by [`Drives::fixed_roots`].
    #[must_use]
    pub fn probed(&self) -> Vec<PathBuf> {
        self.0
            .probed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
#[path = "path_safety-protected-tests.rs"]
mod protected_tests;

#[cfg(test)]
#[path = "path_safety-drives-tests.rs"]
mod drives_tests;
