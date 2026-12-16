//! The saved keys: `gateway.secrets.toml` beside the
//! settings file, one entry per saved key, each encrypted under the key in
//! `<home>/.runvil/secret.key` (`key_file`, `cipher`).
//!
//! An entry holds the setting it belongs to (`setting`), the format version
//! (`version`, [`FORMAT_VERSION`]), the nonce and the encrypted value with
//! its tag, each as lower-case hexadecimal (`nonce`, `sealed`), and when it
//! was saved (`saved`). Every save uses a fresh random nonce and writes the
//! whole file safely ([`gateway_platform::atomic_replace_private`], S-2.33);
//! entries for other settings are kept as they are, readable or not.
//!
//! A saved key that cannot be read (the key file missing or damaged, an
//! unknown version, a nonce that is not 12 bytes, a value that does not
//! decrypt or is not UTF-8) reads as "must be entered again" with the
//! reason, and a warning names it (S-2.14; the owner's answer,
//! OVERNIGHT-DECISIONS.md 358). Saved keys join the log's hidden values as
//! soon as they are read ([`Saved::hide`], S-3.15). A saved key never
//! appears in plain text in a file the Gateway writes.

use crate::error::SecretsError;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use gateway_platform::{
    PlatformError, Secrets, atomic_link_new, atomic_replace_private, create_owner_only, hex_decode,
    hex_encode, temp_beside,
};
use rand::TryRng as _;
use std::ffi::OsString;
use std::fmt::{self, Write as _};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// The format version of the entries this Gateway writes and reads.
pub(crate) const FORMAT_VERSION: i64 = 1;

/// The setting under which the Gateway's own generated key is saved.
pub const OWN_KEY: &str = "server.api_key";

/// The setting under which a Hugging Face token saved from the Settings page
/// is kept.
pub const HF_TOKEN: &str = "hf.token";

/// The key file's name in the state folder.
pub const NAME: &str = "secret.key";

/// The nonce's length in bytes.
pub(crate) const NONCE_LEN: usize = 12;

/// The encryption key's length in bytes.
pub(crate) const KEY_LEN: usize = 32;

/// The staged store's own key naming the staged settings file it goes with: a
/// digest of that file's text, so keys staged with another edit (a stop between
/// writing the two files) are never taken for this one's.
const PAIRED: &str = "paired";

/// `value`'s hint: for a value longer than 10 characters its first 3
/// characters, `…` and its last 4 (`sk-…6789`), otherwise `••••`; `None` when
/// there is no value.
#[must_use]
pub fn hint(value: Option<&str>) -> Option<String> {
    let value = value.filter(|value| !value.is_empty())?;
    let chars: Vec<char> = value.chars().collect();
    if chars.len() > 10 {
        let first: String = chars.iter().take(3).collect();
        let last: String = chars.iter().skip(chars.len() - 4).collect();
        Some(format!("{first}\u{2026}{last}"))
    } else {
        Some("\u{2022}\u{2022}\u{2022}\u{2022}".to_owned())
    }
}

/// `text` as a TOML basic string, quotes included.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(quoted, "\\u{:04X}", u32::from(c));
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// A saved key's plaintext. Never shown by [`fmt::Debug`].
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The key's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// One saved key as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// It was read.
    Set(Secret),
    /// It cannot be read and must be entered again; why.
    Reenter(String),
}

/// The saved keys as read at start-up; all fields are private.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// Each setting with a saved key, in the file's order.
    keys: Vec<(String, Status)>,
    /// Why the store itself could not be read, with its path.
    problem: Option<String>,
}

impl Saved {
    /// Saved keys that were all read, for unit tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(keys: &[(&str, &str)]) -> Self {
        Self {
            keys: keys
                .iter()
                .map(|(name, value)| ((*name).to_owned(), Status::Set(Secret((*value).to_owned()))))
                .collect(),
            problem: None,
        }
    }

    /// The saved key of `setting`, as read; `None` when there is none.
    #[must_use]
    pub fn status(&self, setting: &str) -> Option<&Status> {
        self.keys
            .iter()
            .find(|(name, _)| name == setting)
            .map(|(_, status)| status)
    }

    /// Every setting with a saved key, readable or not, in the file's order.
    #[must_use]
    pub fn settings(&self) -> Vec<String> {
        self.keys.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The saved key of `setting` when it could be read.
    #[must_use]
    pub fn value(&self, setting: &str) -> Option<&str> {
        match self.status(setting) {
            Some(Status::Set(secret)) => Some(secret.as_str()),
            _ => None,
        }
    }

    /// The settings whose saved keys must be entered again on the Settings
    /// page, in the file's order (the Gateway's own key is made anew instead,
    /// S-2.15).
    #[must_use]
    pub fn reenter(&self) -> Vec<&str> {
        self.keys
            .iter()
            .filter(|(name, status)| name != OWN_KEY && matches!(status, Status::Reenter(_)))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The warnings for the log: one for each saved key that must be entered
    /// again, naming it and why, and one when the store itself cannot be read.
    #[must_use]
    pub fn warnings(&self) -> Vec<String> {
        let store = self.problem.iter().map(|problem| {
            format!(
                "{problem}; keys saved from the Settings page cannot be used until they are entered again there"
            )
        });
        let keys = self.keys.iter().filter_map(|(name, status)| match status {
            Status::Reenter(why) if name != OWN_KEY => Some(format!(
                "{} ({name}) saved from the Settings page cannot be read ({why}); it must be entered again on the Settings page",
                label(name)
            )),
            _ => None,
        });
        store.chain(keys).collect()
    }

    /// Hides every saved key that was read from every log line from now on.
    pub fn hide(&self, secrets: &Secrets) {
        for (_, status) in &self.keys {
            if let Status::Set(secret) = status {
                secrets.hide(secret.as_str());
            }
        }
    }
}

/// The saved key of `setting` in plain words, for the log.
fn label(setting: &str) -> String {
    match setting {
        HF_TOKEN => "the Hugging Face token".to_owned(),
        "tools.web_search.api_key" => "the web search key".to_owned(),
        OWN_KEY => "the Gateway's own key".to_owned(),
        _ => match setting
            .strip_prefix("endpoint.")
            .and_then(|rest| rest.strip_suffix(".api_key"))
        {
            Some(id) => format!("the key of endpoint {id}"),
            None => format!("the key of {setting}"),
        },
    }
}

/// The Hugging Face token in effect: `[hf] token` from the
/// settings file (`file`), else the `HF_TOKEN` variable (`variable`), else
/// the token saved from the Settings page; each only when not blank, and
/// without surrounding spaces.
#[must_use]
pub fn hf_token(file: Option<&str>, variable: Option<&str>, saved: &Saved) -> Option<String> {
    [file, variable, saved.value(HF_TOKEN)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|token| !token.is_empty())
        .map(str::to_owned)
}

/// Where the saved keys are kept; all fields are private.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretStore {
    /// `gateway.secrets.toml` beside the settings file.
    file: PathBuf,
    /// `<home>/.runvil/secret.key`.
    key_file: PathBuf,
}

impl SecretStore {
    /// The store `file` with its key in `key_file`.
    #[must_use]
    pub fn new(file: PathBuf, key_file: PathBuf) -> Self {
        Self { file, key_file }
    }

    /// The store's file.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Reads every saved key. With no store there is none; a store that
    /// cannot be read is named in [`Saved::warnings`]. When a setting has
    /// several entries, the last counts.
    #[must_use]
    pub fn read(&self) -> Saved {
        let entries = match self.entries() {
            Ok(entries) => entries,
            Err(problem) => {
                return Saved {
                    keys: Vec::new(),
                    problem: Some(problem.to_string()),
                };
            }
        };
        let key = read_key_file(&self.key_file);
        let mut keys: Vec<(String, Status)> = Vec::new();
        for entry in entries {
            let status = self.open_entry(&entry, &key);
            keys.retain(|(name, _)| *name != entry.setting);
            keys.push((entry.setting, status));
        }
        Saved {
            keys,
            problem: None,
        }
    }

    /// The entries in the store; none when there is no store.
    fn entries(&self) -> Result<Vec<Entry>, SecretsError> {
        match fs::read_to_string(&self.file) {
            Ok(text) => parse(&text).map_err(|err| SecretsError::StoreParse {
                path: self.file.clone(),
                reason: err.to_string(),
                kept_as_is: false,
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(source) => Err(SecretsError::StoreReadIo {
                path: self.file.clone(),
                source,
                kept_as_is: false,
            }),
        }
    }

    /// The saved key in `entry`, read with the key file `key`.
    fn open_entry(&self, entry: &Entry, key: &KeyFile) -> Status {
        let reenter = |why: &str| Status::Reenter(why.to_owned());
        if entry.version != Some(FORMAT_VERSION) {
            return reenter("its format version is unknown");
        }
        let nonce = entry
            .nonce
            .as_deref()
            .and_then(hex_decode)
            .and_then(|bytes| <[u8; NONCE_LEN]>::try_from(bytes).ok());
        let Some(nonce) = nonce else {
            return reenter("its nonce is not 12 bytes");
        };
        let Some(key) = Self::usable_ref(key) else {
            return Status::Reenter(self.unusable_reason(key));
        };
        let plain = entry
            .sealed
            .as_deref()
            .and_then(hex_decode)
            .and_then(|sealed| open_aead(&key.0, nonce, &entry.setting, &sealed));
        let Some(plain) = plain else {
            return Status::Reenter(format!(
                "it does not decrypt with the key in {}",
                self.key_file.display()
            ));
        };
        String::from_utf8(plain).map_or_else(
            |_| reenter("it is not UTF-8 text"),
            |text| Status::Set(Secret(text)),
        )
    }

    const fn usable_ref(key: &KeyFile) -> Option<&Key> {
        match key {
            KeyFile::Key(key) => Some(key),
            KeyFile::Missing | KeyFile::Damaged | KeyFile::Unreadable(_) => None,
        }
    }

    fn unusable_reason(&self, key: &KeyFile) -> String {
        match key {
            KeyFile::Key(_) => String::new(),
            KeyFile::Missing => format!("the key file {} is missing", self.key_file.display()),
            KeyFile::Damaged => format!(
                "{} is damaged (it should hold 64 hex characters)",
                self.key_file.display()
            ),
            KeyFile::Unreadable(source) => format!(
                "the key file {} cannot be read: {source}",
                self.key_file.display()
            ),
        }
    }

    /// The key in `key`, or why it cannot be used, preserving the underlying
    /// `io::Error` source when unreadable.
    fn usable(&self, key: KeyFile) -> Result<Key, SecretsError> {
        match key {
            KeyFile::Key(key) => Ok(key),
            KeyFile::Missing => Err(SecretsError::KeyFileMissing {
                path: self.key_file.clone(),
            }),
            KeyFile::Damaged => Err(SecretsError::KeyFileDamaged {
                path: self.key_file.clone(),
            }),
            KeyFile::Unreadable(source) => Err(SecretsError::KeyFileUnreadable {
                path: self.key_file.clone(),
                source,
            }),
        }
    }

    /// The key to save with: the key file's, or a new one in a new key file
    /// when there is none.
    fn key_for_saving(&self) -> Result<Key, SecretsError> {
        let read = read_key_file(&self.key_file);
        if !matches!(read, KeyFile::Missing) {
            return self.usable(read);
        }
        let cannot = |source: io::Error| SecretsError::KeyFileCreate {
            path: self.key_file.clone(),
            source,
        };
        if let Some(folder) = self.key_file.parent() {
            fs::create_dir_all(folder).map_err(cannot)?;
        }
        let key = Key(random()?);
        let temp = temp_beside(&self.key_file)
            .map_err(PlatformError::into_io)
            .map_err(cannot)?;
        let made = create_key_file(&self.key_file, &temp, &key).map_err(cannot)?;
        self.usable(made)
    }

    /// Saves `value` as the key of `setting`, replacing any saved before;
    /// the other entries are kept as they are. The key file is made when
    /// there is none.
    ///
    /// # Errors
    /// Returns [`SecretsError`] when `secret.key` is damaged or unreadable,
    /// the store cannot be read (it is then kept as it is), or writing fails.
    pub fn save(&self, setting: &str, value: &str) -> Result<(), SecretsError> {
        let mut entries = self.entries().map_err(SecretsError::with_kept_as_is)?;
        let entry = self.sealed(setting, value)?;
        entries.retain(|entry| entry.setting != setting);
        entries.push(entry);
        atomic_replace_private(&self.file, render(&entries).as_bytes()).map_err(|error| {
            SecretsError::StoreWrite {
                path: self.file.clone(),
                source: error.into_io(),
            }
        })
    }

    fn sealed(&self, setting: &str, value: &str) -> Result<Entry, SecretsError> {
        let key = self.key_for_saving()?;
        let nonce = random::<NONCE_LEN>()?;
        let sealed = seal_aead(&key.0, nonce, setting, value.as_bytes()).ok_or_else(|| {
            SecretsError::SealFailed {
                setting: setting.to_owned(),
            }
        })?;
        let saved = time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .ok();
        Ok(Entry {
            setting: setting.to_owned(),
            version: Some(FORMAT_VERSION),
            nonce: Some(hex_encode(&nonce)),
            sealed: Some(hex_encode(&sealed)),
            saved,
        })
    }

    /// `gateway.secrets.toml.next`, the saved keys of the staged edit.
    #[must_use]
    pub fn next_file(&self) -> PathBuf {
        let mut name = self
            .file
            .file_name()
            .map_or_else(OsString::new, OsString::from);
        name.push(".next");
        self.file.with_file_name(name)
    }

    /// Every key of the staged store, read as [`SecretStore::read`] reads the
    /// store: how the keys will read once the edit is applied.
    #[must_use]
    pub fn read_next(&self) -> Saved {
        Self::new(self.next_file(), self.key_file.clone()).read()
    }

    /// The entries of the store as applied; none when there is no store.
    ///
    /// # Errors
    /// Returns [`SecretsError`] if the store file exists and cannot be read or
    /// parsed.
    pub fn raw(&self) -> Result<Vec<RawSecret>, SecretsError> {
        read_store_file(&self.file).map(|read| read.map_or_else(Vec::new, |(list, _)| list))
    }

    /// The entries of the staged store, with the digest of the staged settings
    /// file it was staged with; `None` when there is none.
    ///
    /// # Errors
    /// Returns [`SecretsError`] if the staged store file exists and cannot be
    /// read or parsed.
    #[expect(
        clippy::type_complexity,
        reason = "returns the staged RawSecret list paired with its optional settings digest"
    )]
    pub fn raw_next(&self) -> Result<Option<(Vec<RawSecret>, Option<String>)>, SecretsError> {
        read_store_file(&self.next_file())
    }

    /// `value` as the key of `setting`, encrypted under a fresh nonce;
    /// the key file is made when there is none.
    ///
    /// # Errors
    /// Returns [`SecretsError`] if `secret.key` is damaged or unreadable or the
    /// OS random source fails.
    pub fn seal(&self, setting: &str, value: &str) -> Result<RawSecret, SecretsError> {
        self.sealed(setting, value).map(RawSecret)
    }

    /// Writes `keys` as the whole staged store, readable by its owner only,
    /// going with the staged settings file whose digest is `paired`.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreWrite`] if writing fails.
    pub fn write_next(&self, keys: &[RawSecret], paired: &str) -> Result<(), SecretsError> {
        let entries: Vec<Entry> = keys.iter().map(|raw| raw.0.clone()).collect();
        let path = self.next_file();
        let text = format!("{PAIRED} = {}\n{}", toml_string(paired), render(&entries));
        atomic_replace_private(&path, text.as_bytes()).map_err(|error| SecretsError::StoreWrite {
            path,
            source: error.into_io(),
        })
    }

    /// Puts `bytes` back as the staged store, readable by its owner only.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreWrite`] if writing fails.
    pub fn restore_next(&self, bytes: &[u8]) -> Result<(), SecretsError> {
        let path = self.next_file();
        atomic_replace_private(&path, bytes).map_err(|error| SecretsError::StoreWrite {
            path,
            source: error.into_io(),
        })
    }

    /// `gateway.secrets.toml.previous`, the store as it was, kept only while an
    /// apply is writing (S-2.9 a).
    #[must_use]
    pub fn previous_file(&self) -> PathBuf {
        let mut name = self
            .file
            .file_name()
            .map_or_else(OsString::new, OsString::from);
        name.push(".previous");
        self.file.with_file_name(name)
    }

    /// The store's bytes as they are, or the text of a store with no keys when
    /// there is none: what `.previous` keeps.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreReadIo`] if reading the store fails for
    /// reasons other than `NotFound`.
    pub fn bytes_or_empty(&self) -> Result<Vec<u8>, SecretsError> {
        match fs::read(&self.file) {
            Ok(bytes) => Ok(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(render(&[]).into_bytes()),
            Err(source) => Err(SecretsError::StoreReadIo {
                path: self.file.clone(),
                source,
                kept_as_is: false,
            }),
        }
    }

    /// Writes `keys` as the whole store, readable by its owner only.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreWrite`] if writing fails.
    pub fn write_entries(&self, keys: &[RawSecret]) -> Result<(), SecretsError> {
        let entries: Vec<Entry> = keys.iter().map(|raw| raw.0.clone()).collect();
        atomic_replace_private(&self.file, render(&entries).as_bytes()).map_err(|error| {
            SecretsError::StoreWrite {
                path: self.file.clone(),
                source: error.into_io(),
            }
        })
    }

    /// Writes `bytes` as the `.previous` backup copy of this store during
    /// settings apply (S-2.9 a), readable by its owner only.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreWrite`] if writing fails.
    pub fn write_previous(&self, bytes: &[u8]) -> Result<(), SecretsError> {
        let path = self.previous_file();
        atomic_replace_private(&path, bytes).map_err(|error| SecretsError::StoreWrite {
            path,
            source: error.into_io(),
        })
    }

    /// Restores `bytes` directly onto this store's file during rollback or
    /// interrupted-apply recovery, readable by its owner only.
    ///
    /// # Errors
    /// Returns [`SecretsError::StoreWrite`] if writing fails.
    pub fn restore_bytes(&self, bytes: &[u8]) -> Result<(), SecretsError> {
        atomic_replace_private(&self.file, bytes).map_err(|error| SecretsError::StoreWrite {
            path: self.file.clone(),
            source: error.into_io(),
        })
    }

    /// Why keys cannot be saved with the key file now: it is damaged (S-2.13's
    /// message) or cannot be read. `None` when it can be used or is missing
    /// (keys saved then read as "must be entered again", S-2.14).
    #[must_use]
    pub fn key_problem(&self) -> Option<String> {
        match read_key_file(&self.key_file) {
            KeyFile::Damaged => Some(
                SecretsError::KeyFileDamaged {
                    path: self.key_file.clone(),
                }
                .to_string(),
            ),
            KeyFile::Unreadable(why) => Some(format!(
                "the key file {} cannot be read: {why}",
                self.key_file.display()
            )),
            _ => None,
        }
    }
}

/// `N` bytes from the operating system's random source.
fn random<const N: usize>() -> Result<[u8; N], SecretsError> {
    let mut bytes = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| SecretsError::Random {
            prefix: "cannot make random bytes",
            reason: error.to_string(),
        })?;
    Ok(bytes)
}

/// `plain` encrypted under `key` and `nonce` for the setting `setting`, with its
/// tag at the end.
pub(crate) fn seal_aead(
    key: &[u8; KEY_LEN],
    nonce: [u8; NONCE_LEN],
    setting: &str,
    plain: &[u8],
) -> Option<Vec<u8>> {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut sealed = plain.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(setting.as_bytes()),
        &mut sealed,
    )
    .ok()?;
    Some(sealed)
}

/// The plain bytes of `sealed` (as [`seal_aead`] made it) for the setting
/// `setting`; `None` when it does not decrypt.
pub(crate) fn open_aead(
    key: &[u8; KEY_LEN],
    nonce: [u8; NONCE_LEN],
    setting: &str,
    sealed: &[u8],
) -> Option<Vec<u8>> {
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut bytes = sealed.to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(setting.as_bytes()),
            &mut bytes,
        )
        .ok()?;
    Some(plain.to_vec())
}

/// One saved key as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) setting: String,
    pub(crate) version: Option<i64>,
    pub(crate) nonce: Option<String>,
    pub(crate) sealed: Option<String>,
    pub(crate) saved: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum StoreFormatError {
    #[error("{0}")]
    Toml(String),
    #[error("`key` is not a list of entries")]
    KeyNotList,
}

pub(crate) fn parse(text: &str) -> Result<Vec<Entry>, StoreFormatError> {
    let table: toml::Table = toml::from_str(text)
        .map_err(|error| StoreFormatError::Toml(error.message().trim().to_owned()))?;
    let Some(list) = table.get("key") else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or(StoreFormatError::KeyNotList)?;
    Ok(list
        .iter()
        .filter_map(toml::Value::as_table)
        .filter_map(|item| {
            let text = |name: &str| {
                item.get(name)
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned)
            };
            Some(Entry {
                setting: text("setting")?,
                version: item.get("version").and_then(toml::Value::as_integer),
                nonce: text("nonce"),
                sealed: text("sealed"),
                saved: text("saved"),
            })
        })
        .collect())
}

pub(crate) fn render(entries: &[Entry]) -> String {
    let mut text = String::from(
        "# Keys entered on the Settings page, encrypted with the key in\n\
         # secret.key (S-2.13). Written by the Gateway: a key changed by hand\n\
         # can no longer be read and must be entered again.\n",
    );
    for entry in entries {
        let _ = write!(
            text,
            "\n[[key]]\nsetting = {}\n",
            toml_string(&entry.setting)
        );
        if let Some(version) = entry.version {
            let _ = writeln!(text, "version = {version}");
        }
        for (name, value) in [
            ("nonce", &entry.nonce),
            ("sealed", &entry.sealed),
            ("saved", &entry.saved),
        ] {
            if let Some(value) = value {
                let _ = writeln!(text, "{name} = {}", toml_string(value));
            }
        }
    }
    text
}

/// The encryption key. Never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key(pub(crate) [u8; KEY_LEN]);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(<redacted>)")
    }
}

/// What the key file holds.
#[derive(Debug)]
pub(crate) enum KeyFile {
    Missing,
    Damaged,
    Unreadable(io::Error),
    Key(Key),
}

pub(crate) fn read_key_file(path: &Path) -> KeyFile {
    match fs::read(path) {
        Ok(bytes) => parse_key_file(&bytes).map_or(KeyFile::Damaged, KeyFile::Key),
        Err(error) if error.kind() == io::ErrorKind::NotFound => KeyFile::Missing,
        Err(error) => KeyFile::Unreadable(error),
    }
}

fn parse_key_file(bytes: &[u8]) -> Option<Key> {
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.trim_matches([' ', '\t', '\r', '\n']);
    if text.len() != KEY_LEN * 2
        || !text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let decoded = hex_decode(text)?;
    Some(Key(decoded.try_into().ok()?))
}

fn create_key_file(path: &Path, temp: &Path, key: &Key) -> io::Result<KeyFile> {
    let _ = fs::remove_file(temp);
    let written = write_owner_only(temp, hex_encode(&key.0).as_bytes())
        .and_then(|()| atomic_link_new(temp, path).map_err(PlatformError::into_io));
    let _ = fs::remove_file(temp);
    if written? {
        Ok(KeyFile::Key(key.clone()))
    } else {
        Ok(read_key_file(path))
    }
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = create_owner_only(path).map_err(PlatformError::into_io)?;
    file.write_all(bytes)?;
    file.write_all(b"\n")?;
    file.sync_all()
}

/// One saved key as written in a store file; all fields are private and its
/// encrypted value is never shown by [`fmt::Debug`].
#[derive(Clone, PartialEq, Eq)]
pub struct RawSecret(Entry);

impl RawSecret {
    /// The setting it belongs to.
    #[must_use]
    pub fn setting(&self) -> &str {
        &self.0.setting
    }

    /// A text that differs whenever the saved value was written again (its
    /// nonce), never the value; for telling two saves apart.
    #[must_use]
    pub fn mark(&self) -> String {
        self.0.nonce.clone().unwrap_or_default()
    }

    /// A stand-in for a key a dry run would save for `setting`: nothing
    /// is encrypted and no key file is made; its `mark` tells it apart from
    /// every saved key. Never written.
    #[must_use]
    pub fn stand_in(setting: &str, mark: &str) -> Self {
        Self(Entry {
            setting: setting.to_owned(),
            version: None,
            nonce: Some(mark.to_owned()),
            sealed: None,
            saved: None,
        })
    }
}

impl fmt::Debug for RawSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RawSecret({})", self.0.setting)
    }
}

type StagedSecrets = (Vec<RawSecret>, Option<String>);

fn read_store_file(path: &Path) -> Result<Option<StagedSecrets>, SecretsError> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let list = parse(&text).map_err(|err| SecretsError::StoreParse {
                path: path.to_path_buf(),
                reason: err.to_string(),
                kept_as_is: false,
            })?;
            let paired = toml::from_str::<toml::Table>(&text)
                .ok()
                .and_then(|table| table.get(PAIRED)?.as_str().map(str::to_owned));
            Ok(Some((list.into_iter().map(RawSecret).collect(), paired)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(SecretsError::StoreReadIo {
            path: path.to_path_buf(),
            source,
            kept_as_is: false,
        }),
    }
}

#[cfg(test)]
mod entries_tests {
    use super::{Entry, parse, render};

    #[test]
    fn s2_13_entries_are_written_and_read_back_field_by_field() {
        let entries = vec![
            Entry {
                setting: "endpoint.a \"b\".api_key".to_owned(),
                version: Some(1),
                nonce: Some("00".to_owned()),
                sealed: Some("ff".to_owned()),
                saved: Some("2026-11-22T00:00:00Z".to_owned()),
            },
            Entry {
                setting: "hf.token".to_owned(),
                version: None,
                nonce: None,
                sealed: Some("ab".to_owned()),
                saved: None,
            },
        ];
        assert_eq!(parse(&render(&entries)).unwrap(), entries);
        assert_eq!(parse("").unwrap(), []);
        assert!(parse("key = 1\n").is_err());
        // A field of the wrong kind reads as absent; no setting, no entry.
        let odd =
            parse("[[key]]\nsetting = \"x\"\nversion = \"1\"\n[[key]]\nversion = 1\n").unwrap();
        assert_eq!(odd.len(), 1);
        assert_eq!(odd[0].version, None);
    }
}

#[cfg(test)]
#[path = "store-tests.rs"]
mod tests;
