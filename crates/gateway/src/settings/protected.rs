//! The places the Gateway keeps away from (S-2.19, REQUIREMENTS R-55, R-56,
//! R-68).
//!
//! - **Other apps' private folders** ([`is_private`]): a path any of whose
//!   parts is named as one, letter case ignored, judged after `.` and `..`
//!   are worked out from the text. The same check judges where a path
//!   leads once the disk has resolved it (links followed): the caller gives
//!   the resolved path. On Windows a part is first cut at its first `:`
//!   (a stream name such as `::$INDEX_ALLOCATION`) and its trailing dots
//!   and spaces are left out, as Windows itself opens the folder so named.
//!   8.3 short names (`UNSLOT~1`) and links are judged only once resolved.
//! - **System folders** ([`system_folder`]) and **credential and
//!   configuration folders** ([`credential_folder`]), for the Hugging Face
//!   cache, scan folders and download folders.
//! - **Folders walks never enter** ([`never_walked`]): the private folders,
//!   other apps' link folders and the Gateway's own folder of links to
//!   Ollama's files (S-19.12).
//!
//! Every check here reads text only; nothing is looked at on disk.

use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
/// Other apps' private folders (R-55, R-68).
const PRIVATE_FOLDERS: &[&str] = &[".unsloth"];

/// Other apps' folders of model links (R-56, R-68).
const LINK_FOLDERS: &[&str] = &[".studio_links"];

/// Credential and configuration folders (S-2.19).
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

/// S-2.19's refusal for being inside another app's private folder, after
/// the `<setting> (<path>) ` it starts with ([`private_problem`]).
pub(crate) const PRIVATE_REASON: &str =
    "is inside another app's private folder, which the Gateway never reads or writes.";

/// S-2.19's refusal of `path`, named by `setting`, for being inside another
/// app's private folder.
pub(crate) fn private_problem(setting: &str, path: &str) -> String {
    format!("{setting} ({path}) {PRIVATE_REASON}")
}

/// Whether a part of `path` is named as a credential or configuration
/// folder (S-2.19).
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

/// The system folder (S-2.19) that `path` is, or is inside, if any, with the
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
/// folder (S-2.19, R-56), from its text: never entered, never deleted.
pub(crate) fn other_apps_folder(path: &Path) -> bool {
    is_private(path) || has_part_named(path, LINK_FOLDERS)
}

#[cfg(test)]
#[path = "protected-tests.rs"]
mod tests;
