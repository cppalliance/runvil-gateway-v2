//! The saved keys (S-2.13, S-2.14): `gateway.secrets.toml` beside the
//! settings file, one entry per saved key, each encrypted under the key in
//! `<home>/.runvil/secret.key` (`key_file`, `cipher`).
//!
//! An entry holds the setting it belongs to (`setting`), the format version
//! (`version`, [`FORMAT_VERSION`]), the nonce and the encrypted value with
//! its tag, each as lower-case hexadecimal (`nonce`, `sealed`), and when it
//! was saved (`saved`). Every save uses a fresh random nonce and writes the
//! whole file safely ([`gateway_platform::atomic_replace_private`], S-2.33); entries for other
//! settings are kept as they are, readable or not.
//!
//! A saved key that cannot be read (the key file missing or damaged, an
//! unknown version, a nonce that is not 12 bytes, a value that does not
//! decrypt or is not UTF-8) reads as "must be entered again" with the
//! reason, and a warning names it (S-2.14; the owner's answer,
//! OVERNIGHT-DECISIONS.md 358). Saved keys join the log's hidden values as
//! soon as they are read ([`Saved::hide`], S-3.15). A saved key never
//! appears in plain text in a file the Gateway writes.

use gateway_platform::{
    PlatformError, Secrets, atomic_link_new, atomic_replace_private, create_owner_only, hex_decode,
    hex_encode, temp_beside,
};
use rand::TryRng as _;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
/// The format version of the entries this Gateway writes and reads.
pub(crate) const FORMAT_VERSION: i64 = 1;

/// The setting under which the Gateway's own generated key is saved
/// (S-2.15).
pub(crate) const OWN_KEY: &str = "server.api_key";

/// A saved key's text. Never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Secret(String);

impl Secret {
    /// The key's text.
    pub(crate) fn as_str(&self) -> &str {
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
pub(crate) enum Status {
    /// It was read.
    Set(Secret),
    /// It cannot be read and must be entered again (S-2.14); why.
    Reenter(String),
}

/// The saved keys as read at start-up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Saved {
    /// Each setting with a saved key, in the file's order.
    keys: Vec<(String, Status)>,
    /// Why the store itself could not be read, with its path.
    problem: Option<String>,
}

impl Saved {
    /// Saved keys that were all read, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(keys: &[(&str, &str)]) -> Self {
        Self {
            keys: keys
                .iter()
                .map(|(name, value)| ((*name).to_owned(), Status::Set(Secret((*value).to_owned()))))
                .collect(),
            problem: None,
        }
    }

    /// The saved key of `setting`, as read; `None` when there is none.
    pub(crate) fn status(&self, setting: &str) -> Option<&Status> {
        self.keys
            .iter()
            .find(|(name, _)| name == setting)
            .map(|(_, status)| status)
    }

    /// Every setting with a saved key, readable or not, in the file's
    /// order.
    pub(crate) fn settings(&self) -> Vec<String> {
        self.keys.iter().map(|(name, _)| name.clone()).collect()
    }

    /// The saved key of `setting` when it could be read.
    pub(crate) fn value(&self, setting: &str) -> Option<&str> {
        match self.status(setting) {
            Some(Status::Set(secret)) => Some(secret.as_str()),
            _ => None,
        }
    }

    /// The settings whose saved keys must be entered again on the Settings
    /// page, in the file's order (the Gateway's own key is made anew
    /// instead, S-2.15).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "kept for the Settings page, which shows these keys later (OVERNIGHT-DECISIONS.md 358)"
        )
    )]
    pub(crate) fn reenter(&self) -> Vec<&str> {
        self.keys
            .iter()
            .filter(|(name, status)| name != OWN_KEY && matches!(status, Status::Reenter(_)))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The warnings for the log: one for each saved key that must be
    /// entered again, naming it and why, and one when the store itself
    /// cannot be read.
    pub(crate) fn warnings(&self) -> Vec<String> {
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

    /// Hides every saved key that was read from every log line from now on
    /// (S-3.15).
    pub(crate) fn hide(&self, secrets: &Secrets) {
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

/// Where the saved keys are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Store {
    /// `gateway.secrets.toml` beside the settings file.
    file: PathBuf,
    /// `<home>/.runvil/secret.key`.
    key_file: PathBuf,
}

impl Store {
    /// The store `file` with its key in `key_file`.
    pub(crate) fn new(file: PathBuf, key_file: PathBuf) -> Self {
        Self { file, key_file }
    }

    /// The store's file.
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    /// Reads every saved key. With no store there is none; a store that
    /// cannot be read is named in [`Saved::warnings`]. When a setting has
    /// several entries, the last counts.
    pub(crate) fn read(&self) -> Saved {
        let entries = match self.entries() {
            Ok(entries) => entries,
            Err(problem) => {
                return Saved {
                    keys: Vec::new(),
                    problem: Some(problem),
                };
            }
        };
        let key = self::read_key_file(&self.key_file);
        let mut keys: Vec<(String, Status)> = Vec::new();
        for entry in entries {
            let status = self.open(&entry, &key);
            keys.retain(|(name, _)| *name != entry.setting);
            keys.push((entry.setting, status));
        }
        Saved {
            keys,
            problem: None,
        }
    }

    /// The entries in the store; none when there is no store. Why, with the
    /// store's path, when it cannot be read.
    fn entries(&self) -> Result<Vec<Entry>, String> {
        match fs::read_to_string(&self.file) {
            Ok(text) => self::parse(&text)
                .map_err(|why| format!("{} cannot be read ({why})", self.file.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(format!("{} cannot be read: {error}", self.file.display())),
        }
    }

    /// The saved key in `entry`, read with the key file `key` (S-2.14).
    fn open(&self, entry: &Entry, key: &KeyFile) -> Status {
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
        let key = match self.usable(key.clone()) {
            Ok(key) => key,
            Err(why) => return Status::Reenter(why),
        };
        let plain = entry
            .sealed
            .as_deref()
            .and_then(hex_decode)
            .and_then(|sealed| self::open(&key.0, nonce, &entry.setting, &sealed));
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

    /// The key in `key`, or why it cannot be used, with the key file's path.
    fn usable(&self, key: KeyFile) -> Result<Key, String> {
        match key {
            KeyFile::Key(key) => Ok(key),
            KeyFile::Missing => Err(format!(
                "the key file {} is missing",
                self.key_file.display()
            )),
            KeyFile::Damaged => Err(self::damaged(&self.key_file)),
            KeyFile::Unreadable(why) => Err(format!(
                "the key file {} cannot be read: {why}",
                self.key_file.display()
            )),
        }
    }

    /// The key to save with: the key file's, or a new one in a new key file
    /// when there is none (S-2.13, S-2.14).
    fn key_for_saving(&self) -> Result<Key, String> {
        let read = self::read_key_file(&self.key_file);
        if read != KeyFile::Missing {
            return self.usable(read);
        }
        let cannot = |error: io::Error| {
            format!(
                "cannot make the key file {}: {error}",
                self.key_file.display()
            )
        };
        if let Some(folder) = self.key_file.parent() {
            fs::create_dir_all(folder).map_err(cannot)?;
        }
        let key = Key(random()?);
        let temp = temp_beside(&self.key_file)
            .map_err(PlatformError::into_io)
            .map_err(cannot)?;
        let made = self::create(&self.key_file, &temp, &key).map_err(cannot)?;
        self.usable(made)
    }

    /// Saves `value` as the key of `setting`, replacing any saved before;
    /// the other entries are kept as they are. The key file is made when
    /// there is none. The reason, with the file's path, when it cannot be
    /// saved: the key file is damaged or unreadable, the store cannot be
    /// read (it is then kept as it is), or a file cannot be written.
    pub(crate) fn save(&self, setting: &str, value: &str) -> Result<(), String> {
        let mut entries = self
            .entries()
            .map_err(|problem| format!("{problem}; it is kept as it is"))?;
        let entry = self.sealed(setting, value)?;
        entries.retain(|entry| entry.setting != setting);
        entries.push(entry);
        atomic_replace_private(&self.file, self::render(&entries).as_bytes())
            .map_err(|error| format!("cannot write {}: {error}", self.file.display()))
    }

    /// The entry of `value` as the key of `setting`, encrypted under a
    /// fresh nonce with the key file's key (made when there is none).
    fn sealed(&self, setting: &str, value: &str) -> Result<Entry, String> {
        let key = self.key_for_saving()?;
        let nonce = random::<NONCE_LEN>()?;
        let sealed = self::seal(&key.0, nonce, setting, value.as_bytes())
            .ok_or_else(|| format!("cannot encrypt the key of {setting}"))?;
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
}

/// `N` bytes from the operating system's random source.
fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| format!("cannot make random bytes: {error}"))?;
    Ok(bytes)
}

/// The setting under which a Hugging Face token saved from the Settings
/// page is kept.
pub(crate) const HF_TOKEN: &str = "hf.token";

/// The Hugging Face token in effect (S-2.2, S-18.13): `[hf] token` from the
/// settings file (`file`), else the `HF_TOKEN` variable (`variable`), else
/// the token saved from the Settings page; each only when not blank, and
/// without surrounding spaces.
pub(crate) fn hf_token(
    file: Option<&str>,
    variable: Option<&str>,
    saved: &Saved,
) -> Option<String> {
    [file, variable, saved.value(HF_TOKEN)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|token| !token.is_empty())
        .map(str::to_owned)
}

use aws_lc_rs::aead::AES_256_GCM;
use aws_lc_rs::aead::Aad;
use aws_lc_rs::aead::LessSafeKey;
use aws_lc_rs::aead::Nonce;
use aws_lc_rs::aead::UnboundKey;
/// The nonce's length in bytes.
pub(crate) const NONCE_LEN: usize = 12;

/// The encryption key's length in bytes.
pub(crate) const KEY_LEN: usize = 32;

/// `plain` encrypted under `key` and `nonce` for the setting `setting`,
/// with its tag at the end; `None` when the library refuses (it does not
/// for these lengths).
pub(crate) fn seal(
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

/// The plain bytes of `sealed` (as [`seal`] made it) for the setting
/// `setting`; `None` when it does not decrypt: another key, nonce or
/// setting, or changed bytes.
pub(crate) fn open(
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

use crate::settings::profiles::toml_string;
use std::fmt::Write as _;
/// One saved key as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The setting it belongs to, such as `hf.token`.
    pub(crate) setting: String,
    /// The format version.
    pub(crate) version: Option<i64>,
    /// The nonce, as hexadecimal.
    pub(crate) nonce: Option<String>,
    /// The encrypted value with its tag, as hexadecimal.
    pub(crate) sealed: Option<String>,
    /// When it was saved (RFC 3339).
    pub(crate) saved: Option<String>,
}

/// The entries in `text`, in order; an entry with no `setting` text is left
/// out. Why, when `text` is not TOML or its `key` is not a list of tables.
pub(crate) fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let table: toml::Table =
        toml::from_str(text).map_err(|error| error.message().trim().to_owned())?;
    let Some(list) = table.get("key") else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| "`key` is not a list of entries".to_owned())?;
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

/// The file's text for `entries`.
pub(crate) fn render(entries: &[Entry]) -> String {
    let mut text = String::from(
        "# Keys entered on the Settings page, encrypted with the key in\n\
         # secret.key (S-2.13). Written by the Gateway: a key changed by hand\n\
         # can no longer be read and must be entered again.\n",
    );
    for entry in entries {
        // Writing to a `String` cannot fail.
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

use std::io::Write as _;
/// The key file's name in the state folder.
pub(crate) const NAME: &str = "secret.key";

/// The encryption key. Never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key(pub(crate) [u8; KEY_LEN]);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(<redacted>)")
    }
}

/// What the key file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyFile {
    /// There is none.
    Missing,
    /// It is there but does not hold 64 lower-case hexadecimal characters.
    Damaged,
    /// It could not be read; why.
    Unreadable(String),
    /// The key.
    Key(Key),
}

/// S-2.13's words for the damaged key file `path`.
pub(crate) fn damaged(path: &Path) -> String {
    format!(
        "{} is damaged (it should hold 64 hex characters)",
        path.display()
    )
}

/// Reads the key file `path`.
pub(crate) fn read_key_file(path: &Path) -> KeyFile {
    match fs::read(path) {
        Ok(bytes) => parse_key_file(&bytes).map_or(KeyFile::Damaged, KeyFile::Key),
        Err(error) if error.kind() == io::ErrorKind::NotFound => KeyFile::Missing,
        Err(error) => KeyFile::Unreadable(error.to_string()),
    }
}

/// The key in the text `bytes`: 64 lower-case hexadecimal characters with
/// only spaces, tabs and line ends around them.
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
    let decoded = self::hex_decode(text)?;
    Some(Key(decoded.try_into().ok()?))
}

/// Makes the key file `path` with the new key `key`, by way of the
/// temporary file `temp` (removed either way). When another file appeared
/// there first, that one is read and kept.
pub(crate) fn create(path: &Path, temp: &Path, key: &Key) -> io::Result<KeyFile> {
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

/// Writes `bytes` and a line end to the new file `path`, readable by its
/// owner only from the start, and syncs.
fn write_owner_only(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = create_owner_only(path).map_err(PlatformError::into_io)?;
    file.write_all(bytes)?;
    file.write_all(b"\n")?;
    file.sync_all()
}

use self as entries;
use std::ffi::OsString;
/// One saved key as written in a store file. Its encrypted value is never
/// shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Raw(Entry);

impl Raw {
    /// The setting it belongs to.
    pub(crate) fn setting(&self) -> &str {
        &self.0.setting
    }

    /// A text that differs whenever the saved value was written again (its
    /// nonce), never the value; for telling two saves apart.
    pub(crate) fn mark(&self) -> String {
        self.0.nonce.clone().unwrap_or_default()
    }

    /// A stand-in for a key a dry run would save for `setting` (E-1.4):
    /// nothing is encrypted and no key file is made; its `mark` tells it
    /// apart from every saved key. Never written.
    pub(crate) fn stand_in(setting: &str, mark: &str) -> Self {
        Self(Entry {
            setting: setting.to_owned(),
            version: None,
            nonce: Some(mark.to_owned()),
            sealed: None,
            saved: None,
        })
    }
}

impl fmt::Debug for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Raw({})", self.0.setting)
    }
}

/// A store file's entries, and the staged settings file it was staged with
/// (`paired`, for the staged store only).
pub(crate) type Read = (Vec<Raw>, Option<String>);

/// The entries of the store file `path`; `None` when there is none. Why,
/// with its path, when it cannot be read.
fn read_store_file(path: &Path) -> Result<Option<Read>, String> {
    let cannot = |why: String| format!("{} cannot be read ({why})", path.display());
    match fs::read_to_string(path) {
        Ok(text) => {
            let list = entries::parse(&text).map_err(cannot)?;
            let paired = toml::from_str::<toml::Table>(&text)
                .ok()
                .and_then(|table| table.get(PAIRED)?.as_str().map(str::to_owned));
            Ok(Some((list.into_iter().map(Raw).collect(), paired)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{} cannot be read: {error}", path.display())),
    }
}

/// The staged store's own key naming the staged settings file it goes
/// with: a digest of that file's text, so keys staged with another edit
/// (a stop between writing the two files) are never taken for this one's.
const PAIRED: &str = "paired";

impl Store {
    /// `gateway.secrets.toml.next`, the saved keys of the staged edit.
    pub(crate) fn next_file(&self) -> PathBuf {
        let mut name = self
            .file
            .file_name()
            .map_or_else(OsString::new, OsString::from);
        name.push(".next");
        self.file.with_file_name(name)
    }

    /// Every key of the staged store, read as [`Store::read`] reads the
    /// store (S-2.14): how the keys will read once the edit is applied.
    pub(crate) fn read_next(&self) -> self::Saved {
        Self::new(self.next_file(), self.key_file.clone()).read()
    }

    /// The entries of the store as applied; none when there is no store.
    pub(crate) fn raw(&self) -> Result<Vec<Raw>, String> {
        read_store_file(&self.file).map(|read| read.map_or_else(Vec::new, |(list, _)| list))
    }

    /// The entries of the staged store, with the digest of the staged
    /// settings file it was staged with; `None` when there is none.
    pub(crate) fn raw_next(&self) -> Result<Option<Read>, String> {
        read_store_file(&self.next_file())
    }

    /// `value` as the key of `setting`, encrypted under a fresh nonce
    /// (S-2.13); the key file is made when there is none. Why, with the key
    /// file's path, when it cannot be: the key file is damaged or cannot be
    /// read.
    pub(crate) fn seal(&self, setting: &str, value: &str) -> Result<Raw, String> {
        self.sealed(setting, value).map(Raw)
    }

    /// Writes `keys` as the whole staged store, readable by its owner
    /// only, going with the staged settings file whose digest is `paired`.
    pub(crate) fn write_next(&self, keys: &[Raw], paired: &str) -> io::Result<()> {
        let entries: Vec<Entry> = keys.iter().map(|raw| raw.0.clone()).collect();
        let text = format!(
            "{PAIRED} = {}
{}",
            crate::settings::profiles::toml_string(paired),
            entries::render(&entries)
        );
        atomic_replace_private(&self.next_file(), text.as_bytes()).map_err(PlatformError::into_io)
    }

    /// Puts `bytes` back as the staged store, readable by its owner only.
    pub(crate) fn restore_next(&self, bytes: &[u8]) -> io::Result<()> {
        atomic_replace_private(&self.next_file(), bytes).map_err(PlatformError::into_io)
    }

    /// `gateway.secrets.toml.previous`, the store as it was, kept only
    /// while an apply is writing (S-2.9 a).
    pub(crate) fn previous_file(&self) -> PathBuf {
        let mut name = self
            .file
            .file_name()
            .map_or_else(OsString::new, OsString::from);
        name.push(".previous");
        self.file.with_file_name(name)
    }

    /// The store's bytes as they are, or the text of a store with no keys
    /// when there is none: what `.previous` keeps.
    pub(crate) fn bytes_or_empty(&self) -> io::Result<Vec<u8>> {
        match fs::read(&self.file) {
            Ok(bytes) => Ok(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(entries::render(&[]).into_bytes())
            }
            Err(error) => Err(error),
        }
    }

    /// Writes `keys` as the whole store, readable by its owner only.
    pub(crate) fn write_all(&self, keys: &[Raw]) -> io::Result<()> {
        let entries: Vec<Entry> = keys.iter().map(|raw| raw.0.clone()).collect();
        atomic_replace_private(&self.file, entries::render(&entries).as_bytes())
            .map_err(PlatformError::into_io)
    }

    /// Writes `bytes` as the whole store at `path` (the store or its
    /// `.previous` copy), readable by its owner only.
    pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
        atomic_replace_private(path, bytes).map_err(PlatformError::into_io)
    }

    /// Why keys cannot be saved with the key file now: it is damaged
    /// (S-2.13's message) or cannot be read. `None` when it can be used or
    /// is missing (keys saved then read as "must be entered again", S-2.14).
    pub(crate) fn key_problem(&self) -> Option<String> {
        match self::read_key_file(&self.key_file) {
            self::KeyFile::Damaged => Some(self::damaged(&self.key_file)),
            self::KeyFile::Unreadable(why) => Some(format!(
                "the key file {} cannot be read: {why}",
                self.key_file.display()
            )),
            _ => None,
        }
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
