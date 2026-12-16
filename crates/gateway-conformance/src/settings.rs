//! Keeping a Gateway under test away from the real Hugging Face (S-17,
//! S-18).
//!
//! The Gateway reaches Hugging Face only at `[hf] base_url` in its settings
//! file, and its first-run file names none, so it would use
//! `https://huggingface.co` and download the first-run profile's model. So,
//! before every start, the harness looks at the settings file the Gateway
//! will read:
//!
//! - when there is none, it writes one ([`test_settings_text`]) whose
//!   `[hf] base_url` is [`NO_HF`], an address nothing answers at, and whose
//!   profile `default` loads nothing, with `gateway.state.toml` beside it
//!   selecting that profile as a first run does ([`select_profile`]); unless the test asks for a true first run
//!   ([`crate::GatewayCommand::first_run`]), which is allowed only when the
//!   Gateway can find no model server program (no `RUNVIL_LLAMA_SERVER`,
//!   the harness's own `PATH`, GitHub at [`crate::NO_GITHUB`], nothing in
//!   its own llama.cpp folder), because then every load fails before
//!   anything is downloaded;
//! - when there is one that reads as TOML, its `[hf] base_url` must be an
//!   address on this computer, or nothing is started. A file that is not
//!   TOML is left alone: the Gateway refuses it before it serves.
//!
//! A test of the real suite that asks for the real network
//! ([`crate::GatewayCommand::real_network`], allowed only with
//! `RUNVIL_GATEWAY_TEST_NETWORK=1`) must write its own settings file, which
//! may then name any Hugging Face address or none.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{HarnessError, NO_GITHUB, github_is_local};

/// Where a Gateway under test finds Hugging Face unless the test starts the
/// fake Hugging Face: an address no connection can be made to.
pub const NO_HF: &str = "http://127.0.0.1:0";

/// Whether the Hugging Face address `url` is on this computer (the same
/// rule as [`github_is_local`]).
#[must_use]
pub fn hf_is_local(url: &str) -> bool {
    github_is_local(url)
}

/// The settings file the harness writes when a test has none: a key of its
/// own, any free loopback port, Hugging Face at `hf`, and the profile
/// `default` loading nothing.
#[must_use]
pub fn test_settings_text(hf: &str) -> String {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let key = format!("test-key-{}-{nanos:x}-{count}", std::process::id());
    format!(
        "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"{key}\"\n\n\
         [hf]\nbase_url = \"{hf}\"\n\n[[profile]]\nname = \"default\"\nmodels = []\n"
    )
}

/// `<stem>.state.toml` beside the settings file `settings`: the saved
/// profile selection.
#[must_use]
pub fn state_file_beside(settings: &Path) -> std::path::PathBuf {
    let mut name = settings
        .file_stem()
        .map_or_else(OsString::new, OsString::from);
    name.push(".state.toml");
    settings.with_file_name(name)
}

/// Saves `name` as the profile selection beside the settings file
/// `settings`, as a user's install has it, replacing any.
///
/// # Errors
///
/// When the file cannot be written.
pub fn select_profile(settings: &Path, name: &str) -> Result<(), HarnessError> {
    let path = state_file_beside(settings);
    fs::write(&path, format!("active_profile = \"{name}\"\n")).map_err(|source| HarnessError::Io {
        action: "write",
        path,
        source,
    })
}

/// The value of `name` in `vars`, letter case ignored.
fn var(vars: &[(OsString, OsString)], name: &str) -> Option<String> {
    vars.iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.to_string_lossy().into_owned())
}

/// What a Gateway under test is started with, as the check needs it.
#[derive(Debug)]
pub(crate) struct Start<'a> {
    /// The settings file it will read.
    pub(crate) settings: &'a Path,
    /// Its own llama.cpp install folder.
    pub(crate) llama_dir: &'a Path,
    /// Whether the test asked for a true first run.
    pub(crate) first_run: bool,
    /// Whether the test asked for the real network (its own settings file
    /// may then name any Hugging Face address).
    pub(crate) real_network: bool,
    /// Its whole environment.
    pub(crate) vars: &'a [(OsString, OsString)],
    /// Whether the test chose its `PATH`.
    pub(crate) path_chosen: bool,
}

/// Whether a Gateway started as `start` says can find no model server
/// program: no `RUNVIL_LLAMA_SERVER`, the harness's own `PATH`, GitHub at
/// [`NO_GITHUB`] and nothing in its own llama.cpp folder.
fn finds_no_program(start: &Start<'_>) -> bool {
    let own_install_empty =
        fs::read_dir(start.llama_dir).map_or(true, |mut entries| entries.next().is_none());
    var(start.vars, "RUNVIL_LLAMA_SERVER").is_none()
        && !start.path_chosen
        && var(start.vars, "RUNVIL_GITHUB_API_URL").as_deref() == Some(NO_GITHUB)
        && own_install_empty
}

/// Prepares and checks the settings file as the module says.
pub(crate) fn prepare(start: &Start<'_>) -> Result<(), HarnessError> {
    let path = start.settings;
    match fs::read_to_string(path) {
        Ok(_) if start.real_network => Ok(()),
        Ok(text) => check(&text),
        Err(error) if error.kind() == ErrorKind::NotFound && start.first_run => {
            if finds_no_program(start) {
                Ok(())
            } else {
                Err(HarnessError::HfOffThisComputer(
                    "unset (a first run that could find a model server program)".to_owned(),
                ))
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => write_new(path),
        Err(source) => Err(HarnessError::Io {
            action: "read",
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Checks a settings file's `[hf] base_url`.
fn check(text: &str) -> Result<(), HarnessError> {
    let Ok(document) = text.parse::<toml::Table>() else {
        return Ok(());
    };
    let base_url = document
        .get("hf")
        .and_then(|hf| hf.get("base_url"))
        .and_then(toml::Value::as_str);
    match base_url {
        Some(url) if hf_is_local(url.trim()) => Ok(()),
        Some(url) => Err(HarnessError::HfOffThisComputer(url.to_owned())),
        None => Err(HarnessError::HfOffThisComputer("unset".to_owned())),
    }
}

/// Writes the harness's settings file at `path`, never replacing one.
fn write_new(path: &Path) -> Result<(), HarnessError> {
    let io = |action, source| HarnessError::Io {
        action,
        path: path.to_path_buf(),
        source,
    };
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|source| io("make the folder of", source))?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(mut file) => {
            file.write_all(test_settings_text(NO_HF).as_bytes())
                .map_err(|source| io("write", source))?;
            // As a first run does, the profile `default` is selected,
            // unless a selection is there already.
            let state = state_file_beside(path);
            match OpenOptions::new().write(true).create_new(true).open(&state) {
                Ok(mut file) => {
                    file.write_all(b"active_profile = \"default\"\n")
                        .map_err(|source| HarnessError::Io {
                            action: "write",
                            path: state,
                            source,
                        })
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
                Err(source) => Err(HarnessError::Io {
                    action: "write",
                    path: state,
                    source,
                }),
            }
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let text = fs::read_to_string(path).map_err(|source| io("read", source))?;
            check(&text)
        }
        Err(source) => Err(io("write", source)),
    }
}

#[cfg(test)]
mod tests {
    use super::{check, hf_is_local, test_settings_text};
    use crate::HarnessError;

    #[test]
    fn only_a_local_hugging_face_address_is_accepted() {
        assert!(check(&test_settings_text("http://127.0.0.1:5000")).is_ok());
        for text in [
            "[server]\napi_key = \"k\"\n",
            "[hf]\nbase_url = \"https://huggingface.co\"\n",
            "[hf]\nbase_url = \"\"\n",
            "[hf]\nbase_url = \"http://example.com@127.0.0.1\"\n",
        ] {
            assert!(
                matches!(check(text), Err(HarnessError::HfOffThisComputer(_))),
                "{text}"
            );
        }
        // Not TOML: the Gateway refuses it itself.
        assert!(check("[server\n").is_ok());
        assert!(hf_is_local("http://localhost:1/mirror"));
    }
}
