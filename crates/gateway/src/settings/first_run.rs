//! The first-run files: `gateway.toml` with a fresh key, and the
//! profile selection beside it, each written so it is never seen half
//! written and never replaces a file that is there
//! ([`gateway_platform::atomic_create_new`], S-2.33).

use crate::settings::DEFAULT_BIND;
use crate::settings::FIRST_RUN_CONTEXT;
use crate::settings::FIRST_RUN_MEMORY_FORMAT;
use crate::settings::FIRST_RUN_MODEL;
use crate::settings::PROFILE;
use crate::settings::SettingsError;
use gateway_platform::{atomic_create_new, hex_encode};
use rand::TryRng as _;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
/// Writes the first-run file at `path` so it is never seen half written
/// and never replaces one that exists: the text goes to `temp` (any
/// leftover there is replaced), is synced, then is linked in as `path`,
/// which fails if `path` exists. `temp` is removed either way. Says whether
/// it was written (`false`: another file appeared first).
pub(super) fn create_first_run(
    path: &Path,
    temp: &Path,
    speech: &dyn Fn() -> Speech,
) -> Result<bool, SettingsError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|source| SettingsError::Folder {
            path: folder.to_path_buf(),
            source,
        })?;
    }
    let text = first_run_text(&new_key()?, speech());
    atomic_create_new(path, temp, text.as_bytes()).map_err(|error| SettingsError::Write {
        path: path.to_path_buf(),
        source: error.into_io(),
    })
}

/// The first-run saved profile selection: the profile
/// [`PROFILE`].
pub(crate) fn first_run_state_text() -> String {
    format!("active_profile = \"{PROFILE}\"\n")
}

/// A fresh key: 64 lower-case hexadecimal characters from 32 random bytes
/// of the operating system's random source.
pub(crate) fn new_key() -> Result<String, SettingsError> {
    let mut bytes = [0u8; 32];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| SettingsError::Random(error.to_string()))?;
    Ok(hex_encode(&bytes))
}

/// Whether the first-run file holds the recommended speech models:
/// the installer's "Speech to Text" choice, read only when the file is
/// written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Speech {
    /// Include them: the installer's value is absent (or any value but
    /// DWORD 0), or there was no installer.
    Included,
    /// Leave them out: the installer's value is DWORD 0.
    Declined,
}

/// When the installer declined speech, whether profile `default` still
/// names the first-run local model ([`FIRST_RUN_MODEL`]): yes, only the
/// speech models are dropped (the owner's answer, 2026-11-21: A;
/// OVERNIGHT-DECISIONS.md 120). `false` would be the spec's literal reading
/// (S-23.3: "profile `default` names nothing"). The local model's entry is
/// written either way.
pub(in crate::settings) const DECLINED_SPEECH_KEEPS_LOCAL_MODEL: bool = true;

/// One recommended speech model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::settings) struct SpeechModel {
    /// Its name.
    pub(in crate::settings) name: &'static str,
    /// `interim` or `final`.
    pub(in crate::settings) role: &'static str,
    /// Where its file comes from.
    pub(in crate::settings) source: &'static str,
    /// The file's SHA-256 pin.
    pub(in crate::settings) sha256: &'static str,
    /// The existing format's memory estimate, as written (no effect).
    pub(in crate::settings) vram_gb: &'static str,
}

/// The recommended speech models, S-23.3's exact entries and pins.
pub(in crate::settings) const RECOMMENDED_SPEECH_MODELS: [SpeechModel; 2] = [
    SpeechModel {
        name: "whisper-base-en",
        role: "interim",
        source: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin",
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
        vram_gb: "1.0",
    },
    SpeechModel {
        name: "whisper-small-en",
        role: "final",
        source: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin",
        sha256: "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
        vram_gb: "2.0",
    },
];

/// The models profile `default` names in the first-run file: the local
/// model and the speech models; with speech declined, none, or only the
/// local model when `keep_local_when_declined` (the owner's answer,
/// [`DECLINED_SPEECH_KEEPS_LOCAL_MODEL`]).
pub(in crate::settings) fn default_profile_models(
    speech: Speech,
    keep_local_when_declined: bool,
) -> Vec<&'static str> {
    match speech {
        Speech::Included => std::iter::once(FIRST_RUN_MODEL)
            .chain(RECOMMENDED_SPEECH_MODELS.iter().map(|model| model.name))
            .collect(),
        Speech::Declined if keep_local_when_declined => vec![FIRST_RUN_MODEL],
        Speech::Declined => Vec::new(),
    }
}

/// The first-run file's text for `key` and the installer's `speech`
/// choice: only the contract's settings, in the spec's section order
/// (S-2.1: `[[local_model]]`, `[[stt_model]]`, `[[profile]]`).
pub(crate) fn first_run_text(key: &str, speech: Speech) -> String {
    let mut text = format!(
        "config-version = 0\n\
         \n\
         [server]\n\
         bind = \"{DEFAULT_BIND}\"\n\
         api_key = \"{key}\"\n\
         trust_loopback = true\n\
         \n\
         [[local_model]]\n\
         name = \"{FIRST_RUN_MODEL}\"\n\
         source = \"{FIRST_RUN_MODEL}\"\n\
         context = {FIRST_RUN_CONTEXT}\n\
         cache_type_k = \"{FIRST_RUN_MEMORY_FORMAT}\"\n\
         cache_type_v = \"{FIRST_RUN_MEMORY_FORMAT}\"\n\
         \n"
    );
    if speech == Speech::Included {
        for model in &RECOMMENDED_SPEECH_MODELS {
            let _ = write!(
                text,
                "[[stt_model]]\n\
                 name = \"{}\"\n\
                 role = \"{}\"\n\
                 source = \"{}\"\n\
                 sha256 = \"{}\"\n\
                 vram_gb = {}\n\
                 \n",
                model.name, model.role, model.source, model.sha256, model.vram_gb
            );
        }
    }
    let models = default_profile_models(speech, DECLINED_SPEECH_KEEPS_LOCAL_MODEL)
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = write!(
        text,
        "[[profile]]\n\
         name = \"{PROFILE}\"\n\
         models = [{models}]\n"
    );
    text
}

use crate::settings::ApiKey;
use gateway_secrets::OWN_KEY;
use gateway_secrets::Saved;
use gateway_secrets::SecretStore as Store;
use gateway_secrets::Status;
/// Where the Gateway's own key came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::settings) enum Made {
    /// It was saved before and read now.
    Saved,
    /// It was made and saved now.
    New,
    /// The saved one could not be read (why); a new one was made and saved.
    Remade(String),
    /// It was made now but could not be saved (why): for this run only.
    ThisRunOnly(String),
}

impl Made {
    /// The log line for a key that came from here, with the store `file`;
    /// whether it is a warning.
    pub(in crate::settings) fn line(&self, file: &Path) -> (String, bool) {
        let file = file.display();
        match self {
            Self::Saved => (
                format!(
                    "the settings file has no [server] api_key, so the key the Gateway generated before is used, saved in {file}"
                ),
                false,
            ),
            Self::New => (
                format!(
                    "the settings file has no [server] api_key, so a key was generated and saved, encrypted, in {file}"
                ),
                false,
            ),
            Self::Remade(why) => (
                format!(
                    "the Gateway's own key saved in {file} cannot be read ({why}): a new key was made and saved; programs find it in gateway.json as always"
                ),
                true,
            ),
            Self::ThisRunOnly(why) => (
                format!(
                    "the settings file has no [server] api_key, and a generated key cannot be saved ({why}): a new key is used for this run only, so it changes at each start until this is fixed"
                ),
                true,
            ),
        }
    }
}

/// A new key, never saved: for runs that do not serve, and for tests.
pub(crate) fn unsaved_key() -> Result<ApiKey, SettingsError> {
    new_key().map(ApiKey)
}

/// The Gateway's own key from `store`, whose keys read at start are
/// `saved`, and where it came from.
pub(in crate::settings) fn resolve(
    store: &Store,
    saved: &Saved,
) -> Result<(ApiKey, Made), SettingsError> {
    let unreadable = match saved.status(OWN_KEY) {
        Some(Status::Set(secret)) if usable(secret.as_str()) => {
            return Ok((ApiKey(secret.as_str().to_owned()), Made::Saved));
        }
        Some(Status::Set(_)) => Some("it is empty or holds a line break".to_owned()),
        Some(Status::Reenter(why)) => Some(why.clone()),
        None => None,
    };
    let key = unsaved_key()?;
    let made = match (store.save(OWN_KEY, key.as_str()), unreadable) {
        (Err(why), _) => Made::ThisRunOnly(why.to_string()),
        (Ok(()), Some(why)) => Made::Remade(why),
        (Ok(()), None) => Made::New,
    };
    Ok((key, made))
}

/// Whether the saved text `key` may be the Gateway's key (as S-2.4 checks a
/// key written in the file): not empty, no line break.
fn usable(key: &str) -> bool {
    !key.is_empty() && !key.contains(['\r', '\n'])
}

/// [`resolve`], with its log line written.
pub(crate) fn own_key(store: &Store, saved: &Saved) -> Result<ApiKey, SettingsError> {
    let (key, made) = resolve(store, saved)?;
    match made.line(store.file()) {
        (line, true) => tracing::warn!("{line}"),
        (line, false) => tracing::info!("{line}"),
    }
    Ok(key)
}

#[cfg(test)]
#[path = "first_run-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "first_run-own_key-tests.rs"]
mod own_key_tests;
