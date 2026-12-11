//! The settings that place the program's folders (S-2.16, S-2.23), the
//! Hugging Face cache (S-2.17, S-2.25) and the scan folders (S-19.15):
//! `[local] cache_dir`, `[local] model_storage_dir`, `[hf] cache_dir` and
//! `[local] scan_dirs`.
//!
//! Each is read as written; blank counts as left out. A leading `~` is the
//! home folder (S-2.17, S-2.18). A network or device path is refused from
//! the text alone (S-2.18), and so is a path inside another app's private
//! folder (S-2.19), judged after `.` and `..` are worked out. A relative
//! `[local]` folder is read from the settings file's folder; a relative
//! `[hf] cache_dir` is refused, as S-2.17 says (OVERNIGHT-DECISIONS.md 84).
//! A scan folder is checked by `super::scan_dirs`; a relative one is
//! read from the settings file's folder too (OVERNIGHT-DECISIONS.md 229).

use crate::settings::problem::Place;
use crate::settings::problem::Problems;
use crate::settings::protected;
use crate::settings::protected::folded;
use crate::startup::places::Placed;
use std::path::Path;
use std::path::PathBuf;
/// The one folder setting that must be an absolute path (S-2.17).
const HF_CACHE: &str = "hf.cache_dir";

/// The three folder settings as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Folders {
    /// `[local] cache_dir`.
    pub(crate) cache_dir: Option<String>,
    /// `[local] model_storage_dir`.
    pub(crate) model_storage_dir: Option<String>,
    /// `[hf] cache_dir`.
    pub(crate) hf_cache: Option<String>,
    /// `[local] scan_dirs`' folders as written, in order.
    pub(crate) scan_dirs: Vec<String>,
    /// Each scan folder's `subfolders` switch, in the same order.
    pub(crate) scan_subfolders: Vec<bool>,
}

impl Folders {
    /// The settings as written, blank ones left out, adding a problem for
    /// each one refused.
    pub(crate) fn checked(
        cache_dir: Option<String>,
        model_storage_dir: Option<String>,
        hf_cache: Option<String>,
        scan_dirs: Option<&toml::Value>,
        problems: &mut Problems,
    ) -> Self {
        let mut check = |setting: &str, value: Option<String>| {
            let value = value.filter(|text| !text.trim().is_empty())?;
            let mut add = |problem: String| problems.at(Place::setting(setting), problem);
            if crate::settings::is_network_path(&value) {
                add(crate::settings::network_path_problem(
                    setting,
                    Path::new(&value),
                ));
            } else if setting != HF_CACHE
                && crate::library::browse::without_device(Path::new(value.trim()))
            {
                // The Gateway writes into these folders: on a drive letter
                // with no device now (a network drive not connected) it
                // would have to touch it, so start-up stops (the cache is
                // only read, and never is there).
                add(format!("{setting} ({value}): Path does not exist"));
            } else if setting == HF_CACHE && !is_absolute(&value) {
                add(format!("{setting} ({value}) must be an absolute path"));
            } else if protected::is_private(Path::new(value.trim())) {
                add(protected::private_problem(setting, &value));
            }
            Some(value)
        };
        let cache_dir = check("local.cache_dir", cache_dir);
        let model_storage_dir = check("local.model_storage_dir", model_storage_dir);
        let hf_cache = check(HF_CACHE, hf_cache);
        let (scan_dirs, scan_subfolders) = self::with_subfolders(scan_dirs, problems)
            .into_iter()
            .unzip();
        Self {
            cache_dir,
            model_storage_dir,
            hf_cache,
            scan_dirs,
            scan_subfolders,
        }
    }

    /// Where they lead, with `~` read as `home` and a relative `[local]`
    /// folder (a scan folder too) read from `settings_folder`, the settings
    /// file's folder.
    pub(crate) fn placed(&self, home: &Path, settings_folder: &Path) -> Placed {
        let at = |value: &Option<String>| value.as_deref().map(|text| expand(text, home));
        let local =
            |value: &Option<String>| at(value).map(|path| folded(&settings_folder.join(path)));
        Placed {
            cache_dir: local(&self.cache_dir),
            model_storage_dir: local(&self.model_storage_dir),
            hf_cache: at(&self.hf_cache),
            scan_dirs: self
                .scan_dirs
                .iter()
                .map(|text| folded(&settings_folder.join(expand(text, home))))
                .collect(),
        }
    }
}

/// `text` without surrounding spaces, its leading `~` (alone, or before a
/// `/` or `\`) read as `home`.
pub(super) fn expand(text: &str, home: &Path) -> PathBuf {
    let text = text.trim();
    match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(text),
    }
}

/// Whether `text` is an absolute path once a leading `~` is the home folder.
fn is_absolute(text: &str) -> bool {
    let text = text.trim();
    text == "~"
        || text.starts_with("~/")
        || text.starts_with("~\\")
        || Path::new(text).is_absolute()
}

/// Whether the path written `text` names another computer or a device
/// (S-2.18): on Windows, after surrounding spaces, two `\` or `/` in any
/// mix, or `\??\`; or a drive letter that Windows' own table of drives
/// says is another computer's, such as a mapped network drive
/// (`crate::library::browse::drives`). Judged from the text and that
/// table alone, so nothing is contacted.
pub(crate) fn is_network_path(text: &str) -> bool {
    let text = text.trim();
    cfg!(windows)
        && (text.starts_with(r"\??\")
            || text
                .get(..2)
                .is_some_and(|start| start.chars().all(|c| c == '\\' || c == '/'))
            || crate::library::browse::on_another_computer(Path::new(text)))
}

/// S-2.18's refusal of the network or device path `path` named by `setting`.
pub(crate) fn network_path_problem(setting: &str, path: &Path) -> String {
    format!(
        "{setting} ({}) is a network or device path; only files and folders on this computer's drives may be named (Windows would contact the computer it names)",
        path.display()
    )
}

/// The most bytes read from `.env` or the settings file, at start-up and
/// for the settings routes: 1 MiB.
pub(crate) const READ_CAP: usize = 1 << 20;

/// Whether `path` must never be touched: it names another computer or a
/// device (S-2.18), or its drive letter has no device now (a network drive
/// not connected, which Windows would reconnect and sign in to).
pub(crate) fn untouchable(path: &Path) -> bool {
    is_network_path(&path.to_string_lossy()) || crate::library::browse::without_device(path)
}

/// The text of the file at `path`, read only when it may be touched
/// ([`untouchable`]) and holds at most [`READ_CAP`] bytes; else why not.
pub(crate) fn read_capped(path: &Path) -> std::io::Result<String> {
    use std::io::{Error, ErrorKind, Read as _};
    if untouchable(path) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "a network or device path, or a drive with no device now, is never read",
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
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

/// S-2.18 for the settings file `path`, judged before anything at it or
/// beside it is touched: on another computer or a device the start stops
/// with S-2.18's message, inside another app's private folder with
/// S-2.19's (judged from the text); on a drive letter with no device now (a network
/// drive not connected) there is no file there, and nothing is touched.
pub(crate) fn settings_file_place(path: &Path) -> Result<(), crate::settings::SettingsError> {
    if is_network_path(&path.to_string_lossy()) {
        return Err(crate::settings::SettingsError::Refused(
            network_path_problem("the settings file", path),
        ));
    }
    if crate::settings::protected::is_private(path) {
        return Err(crate::settings::SettingsError::Refused(
            crate::settings::protected::private_problem(
                "the settings file",
                &path.display().to_string(),
            ),
        ));
    }
    if crate::library::browse::without_device(path) {
        return Err(crate::settings::SettingsError::Read {
            path: path.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "Path does not exist"),
        });
    }
    Ok(())
}

use std::path::Component;
/// The setting's name in messages.
const SETTING: &str = "local.scan_dirs";

/// S-19.16 step 1.
const EMPTY: &str = "Path cannot be empty";

/// S-19.16 step 2.
pub(crate) const NETWORK: &str = "A network or device path can't be a scan folder: only folders on this computer's drives may be named (Windows would contact the computer it names).";

/// S-19.16 step 7.
const ROOT: &str = "The filesystem root cannot be registered";

/// S-19.16 step 8.
const CREDENTIAL: &str = "Credential or configuration directories are not allowed";

/// [`with_subfolders`] without the switches, for the tests.
#[cfg(test)]
pub(super) fn checked(
    value: Option<&toml::Value>,
    problems: &mut crate::settings::problem::Problems,
) -> Vec<String> {
    with_subfolders(value, problems)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// The folders `[local] scan_dirs` lists (`value`, already checked for
/// shape), without surrounding spaces, adding a problem for each one
/// refused, which is left out; each with its `subfolders` switch (S-2.23; off
/// unless a table says `subfolders = true`).
pub(super) fn with_subfolders(
    value: Option<&toml::Value>,
    problems: &mut crate::settings::problem::Problems,
) -> Vec<(String, bool)> {
    listed(value, &mut |index, text, message| {
        problems.at(
            crate::settings::problem::Place::setting(SETTING).at(index),
            format!("{SETTING} ({text}): {message}"),
        );
    })
    .into_iter()
    .map(|(_, text, subfolders)| (text, subfolders))
    .collect()
}

/// The folders `[local] scan_dirs` lists (`value`) that S-19.16's text
/// steps accept, without surrounding spaces, each with its place in the
/// list and its `subfolders` switch (for the staged steps on disk).
pub(super) fn accepted(value: Option<&toml::Value>) -> Vec<(usize, String, bool)> {
    listed(value, &mut |_, _, _| {})
}

/// [`accepted`], giving each folder refused to `refused` with its place in
/// the list, its text and the refusal's message.
fn listed(
    value: Option<&toml::Value>,
    refused: &mut dyn FnMut(usize, &str, String),
) -> Vec<(usize, String, bool)> {
    let items = value
        .and_then(toml::Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut folders = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let (text, subfolders) = match item {
            toml::Value::Table(table) => (
                table.get("path").and_then(toml::Value::as_str),
                table
                    .get("subfolders")
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false),
            ),
            other => (other.as_str(), false),
        };
        let Some(text) = text.map(str::trim) else {
            continue;
        };
        match text_refusal(text) {
            Some(message) => refused(index, text, message),
            None => folders.push((index, text.to_owned(), subfolders)),
        }
    }
    folders
}

/// Why the `local.scan_dirs` folder written `text` (without surrounding
/// spaces) is refused by S-19.16's text steps, if it is. Step 3's message is
/// S-2.19's without its leading `local.scan_dirs (<folder>)`, which the
/// problem already starts with (OVERNIGHT-DECISIONS.md 227 and 346).
fn text_refusal(text: &str) -> Option<String> {
    early_reason(text).or_else(|| late_refusal(text))
}

/// A refusal by S-19.16's steps 1 to 3.
enum Early {
    /// Step 1 or 2, with its message.
    Message(&'static str),
    /// Step 3: inside another app's private folder.
    Private,
}

/// S-19.16's steps 1 to 3 on the text `text`.
fn early(text: &str) -> Option<Early> {
    if text.is_empty() {
        Some(Early::Message(EMPTY))
    } else if crate::settings::is_network_path(text) {
        Some(Early::Message(NETWORK))
    } else if protected::is_private(Path::new(text)) {
        Some(Early::Private)
    } else {
        None
    }
}

/// S-19.16's steps 1 to 3 on the text `text`; step 3's message is S-2.19's,
/// naming the folder's `setting` (`--scan-dir`, S-1.5).
pub(crate) fn early_refusal(setting: &str, text: &str) -> Option<String> {
    early(text).map(|refusal| match refusal {
        Early::Message(message) => message.to_owned(),
        Early::Private => protected::private_problem(setting, text),
    })
}

/// S-19.16's steps 1 to 3 on the text `text` of a `[local] scan_dirs`
/// folder: step 3's message is S-2.19's without its leading
/// `local.scan_dirs (<folder>)`, which the problem starts with.
pub(crate) fn early_reason(text: &str) -> Option<String> {
    early(text).map(|refusal| match refusal {
        Early::Message(message) => message.to_owned(),
        Early::Private => protected::PRIVATE_REASON.to_owned(),
    })
}

/// S-19.16's steps 7 and 8 on the text `text`, which come after the disk
/// steps 5 and 6 for a folder that is looked at on disk.
pub(crate) fn late_refusal(text: &str) -> Option<String> {
    let path = Path::new(text);
    if is_root(text) {
        Some(ROOT.to_owned())
    } else if protected::credential_folder(path) {
        Some(CREDENTIAL.to_owned())
    } else {
        None
    }
}

/// Where the scan folder written `text` leads: a leading `~` read as `home`
/// (S-19.16 step 4), a relative folder read from `base`, `.` and `..`
/// worked out from the text.
pub(crate) fn placed(text: &str, home: &Path, base: &Path) -> std::path::PathBuf {
    folded(&base.join(self::expand(text, home)))
}

/// Whether `text` names a bare drive or `/`: once `.` and `..` are worked
/// out, a drive or root and no folder. A leading `~` is the home folder,
/// never a root.
fn is_root(text: &str) -> bool {
    if text.starts_with('~') {
        return false;
    }
    let path = folded(Path::new(text));
    let mut parts = path.components().peekable();
    parts.peek().is_some()
        && parts.all(|part| matches!(part, Component::Prefix(_) | Component::RootDir))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Folders;
    use crate::settings::SettingsError;

    /// An absolute path on this system, from a drive-less one.
    fn absolute(path: &str) -> String {
        if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        }
    }

    /// The problems of a settings file holding `sections`.
    fn problems(sections: &str) -> Vec<String> {
        let text = format!("config-version = 0\n[server]\napi_key = \"k\"\n{sections}");
        match crate::settings::parse(Path::new("s.toml"), &text) {
            Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
            other => panic!("expected problems, got {other:?}"),
        }
    }

    const PRIVATE: &str =
        "is inside another app's private folder, which the Gateway never reads or writes.";

    #[test]
    fn s2_16_cache_dir_inside_a_private_folder_is_an_invalid_configuration() {
        let cache = absolute("/x/.unsloth");
        let found = problems(&format!(
            "[local]\ncache_dir = \"{cache}\"\nmodel_storage_dir = \"~/.UNSLOTH/models\"\n"
        ));
        assert_eq!(
            found,
            [
                format!("local.cache_dir ({cache}) {PRIVATE}"),
                format!("local.model_storage_dir (~/.UNSLOTH/models) {PRIVATE}"),
            ]
        );
        // `..` is worked out first: this one leads out again.
        let away = absolute("/x/.unsloth/../models");
        let text = format!(
            "config-version = 0\n[server]\napi_key = \"k\"\n[local]\nmodel_storage_dir = \"{away}\"\n"
        );
        assert!(crate::settings::parse(Path::new("s.toml"), &text).is_ok());
    }

    #[test]
    fn s2_19_s13_1_the_hugging_face_cache_and_the_model_server_in_a_private_folder() {
        let hub = absolute("/y/.Unsloth/hub");
        let server = absolute("/y/.unsloth/llama.cpp/llama-server.exe");
        let found = problems(&format!(
            "[local]\nllama_server_path = \"{server}\"\n[hf]\ncache_dir = \"{hub}\"\n"
        ));
        assert_eq!(
            found,
            [
                format!("local.llama_server_path ({server}) {PRIVATE}"),
                format!("hf.cache_dir ({hub}) {PRIVATE}"),
            ]
        );
    }

    #[test]
    fn s2_16_tilde_is_the_home_folder_and_blank_is_left_out() {
        let mut problems = crate::settings::problem::Problems::default();
        let folders = Folders::checked(
            Some("~/cache".to_owned()),
            Some("  ".to_owned()),
            Some("~".to_owned()),
            None,
            &mut problems,
        );
        assert!(problems.is_empty(), "{problems:?}");
        // An absolute home: `~` leads there, not into the settings folder.
        let home = std::env::temp_dir().join("home");
        let placed = folders.placed(&home, Path::new("base"));
        assert_eq!(placed.cache_dir, Some(home.join("cache")));
        assert_eq!(placed.model_storage_dir, None);
        assert_eq!(placed.hf_cache, Some(home));
    }

    #[test]
    fn s2_16_a_relative_folder_is_read_from_the_settings_file_s_folder() {
        let mut problems = crate::settings::problem::Problems::default();
        let folders = Folders::checked(
            Some("cache".to_owned()),
            Some("../models".to_owned()),
            None,
            None,
            &mut problems,
        );
        assert!(problems.is_empty(), "{problems:?}");
        let base = std::env::temp_dir().join("settings-folder");
        let placed = folders.placed(Path::new("home"), &base);
        assert_eq!(placed.cache_dir, Some(base.join("cache")));
        // `..` is worked out from the text, so routes give a plain path.
        assert_eq!(
            placed.model_storage_dir,
            Some(std::env::temp_dir().join("models"))
        );
    }

    #[test]
    fn s2_16_a_relative_hugging_face_cache_is_a_problem() {
        let mut problems = crate::settings::problem::Problems::default();
        Folders::checked(None, None, Some("hub".to_owned()), None, &mut problems);
        assert_eq!(
            problems.messages(),
            ["hf.cache_dir (hub) must be an absolute path"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn s2_18_network_folders_are_problems() {
        let mut problems = crate::settings::problem::Problems::default();
        Folders::checked(
            None,
            Some(r"\\server\share".to_owned()),
            Some("//server/hub".to_owned()),
            None,
            &mut problems,
        );
        assert_eq!(problems.len(), 2, "{problems:?}");
        let problems = problems.messages();
        assert!(
            problems[0].starts_with(
                r"local.model_storage_dir (\\server\share) is a network or device path"
            )
        );
        assert!(problems[1].starts_with("hf.cache_dir (//server/hub) is a network"));
    }
}

#[cfg(test)]
#[path = "folders-network-tests.rs"]
mod network_tests;

#[cfg(test)]
#[path = "folders-scan_dirs-tests.rs"]
mod scan_dirs_tests;
