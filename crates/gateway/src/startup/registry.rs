//! The current user's registry values the Gateway reads and writes, behind
//! a small trait ([`Registry`]) so tests use an in-memory stand-in
//! ([`StandIn`]) and never the real registry:
//!
//! - **Launch at Login** (C-3.10): `HKCU\Software\Microsoft\Windows\
//!   CurrentVersion\Run`, value `RunvilGateway`, text
//!   `"<path to runvil-gateway.exe>" --login`. The tray's tick reads only
//!   whether that value is there; ticking writes it, unticking removes it.
//! - **The installer's speech choice** (C-3.11): `HKCU\Software\Runvil\
//!   Runvil`, value `InstallSTT`; DWORD 0 leaves the recommended speech
//!   models out of the first-run file, anything else (absent above all)
//!   keeps them. Read only when the first-run file is written.
//!
//! Test builds (any build with debug assertions, R-41) use an empty
//! stand-in in place of the real registry, so a test never reads or writes
//! it (OVERNIGHT-DECISIONS.md 121). Other systems than Windows have no
//! registry: an empty stand-in, so speech is included (C-3.11); their
//! login entries are stage 6.

use crate::settings::Speech;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The key holding the login entries (C-3.10), under the current user.
pub(crate) const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The Gateway's login entry's value name (C-3.10).
pub(crate) const RUN_VALUE: &str = "RunvilGateway";

/// The key the Windows installer records its choices in (C-3.11), under the
/// current user.
pub(crate) const INSTALLER_KEY: &str = r"Software\Runvil\Runvil";

/// The installer's "Speech to Text" choice's value name (C-3.11).
pub(crate) const INSTALL_STT: &str = "InstallSTT";

/// A registry value, as far as the Gateway cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    /// Text (`REG_SZ` or `REG_EXPAND_SZ`).
    Text(String),
    /// A DWORD.
    Number(u32),
    /// Any other kind.
    Other,
}

/// The current user's registry values (`HKCU`).
pub(crate) trait Registry: Send + Sync {
    /// The value `name` under `key`, or `None` when the key or the value is
    /// not there.
    fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>>;
    /// Writes the text value `name` under `key`, making the key if needed.
    fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()>;
    /// Removes the value `name` under `key`; one not there is fine.
    fn remove(&self, key: &str, name: &str) -> io::Result<()>;
}

/// An in-memory registry: the tests' stand-in, and test builds' (R-41).
#[derive(Debug, Default)]
pub(crate) struct StandIn(Mutex<BTreeMap<(String, String), Value>>);

impl StandIn {
    /// Sets `name` under `key` to `value`.
    #[cfg(test)]
    pub(crate) fn set(&self, key: &str, name: &str, value: Value) {
        self.values()
            .insert((key.to_owned(), name.to_owned()), value);
    }

    /// How many values it holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.values().len()
    }

    fn values(&self) -> std::sync::MutexGuard<'_, BTreeMap<(String, String), Value>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Registry for StandIn {
    fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
        Ok(self
            .values()
            .get(&(key.to_owned(), name.to_owned()))
            .cloned())
    }

    fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()> {
        self.values().insert(
            (key.to_owned(), name.to_owned()),
            Value::Text(text.to_owned()),
        );
        Ok(())
    }

    fn remove(&self, key: &str, name: &str) -> io::Result<()> {
        self.values().remove(&(key.to_owned(), name.to_owned()));
        Ok(())
    }
}

/// The registry this run uses: the current user's on Windows in a release
/// build; an empty stand-in in test builds (R-41, logged) and elsewhere.
pub(crate) fn for_this_run() -> Arc<dyn Registry> {
    if cfg!(debug_assertions) {
        tracing::info!(
            "the Windows registry is left alone in test builds (R-41): a stand-in is used"
        );
        return Arc::new(StandIn::default());
    }
    system()
}

#[cfg(windows)]
fn system() -> Arc<dyn Registry> {
    Arc::new(windows::CurrentUser)
}

#[cfg(not(windows))]
fn system() -> Arc<dyn Registry> {
    Arc::new(StandIn::default())
}

/// The login entry's text for the Gateway at `program` (C-3.10).
pub(crate) fn login_entry(program: &Path) -> String {
    format!("\"{}\" --login", program.display())
}

/// Whether the Gateway's login entry is there (C-3.10). One that cannot be
/// read counts as not there, with a warning.
pub(crate) fn launches_at_login(registry: &dyn Registry) -> bool {
    match registry.get(RUN_KEY, RUN_VALUE) {
        Ok(value) => value.is_some(),
        Err(error) => {
            tracing::warn!("cannot read the Launch at Login entry: {error}");
            false
        }
    }
}

/// Writes (`on`) or removes the login entry for the Gateway at `program`
/// (C-3.10).
pub(crate) fn set_launch_at_login(
    registry: &dyn Registry,
    program: &Path,
    on: bool,
) -> io::Result<()> {
    if on {
        registry.set_text(RUN_KEY, RUN_VALUE, &login_entry(program))
    } else {
        registry.remove(RUN_KEY, RUN_VALUE)
    }
}

/// The installer's speech choice (C-3.11): declined only by DWORD 0. One
/// that cannot be read keeps speech, with a warning.
pub(crate) fn installer_speech(registry: &dyn Registry) -> Speech {
    match registry.get(INSTALLER_KEY, INSTALL_STT) {
        Ok(Some(Value::Number(0))) => Speech::Declined,
        Ok(_) => Speech::Included,
        Err(error) => {
            tracing::warn!(
                "cannot read the installer's speech choice ({INSTALL_STT}): {error}; speech is included"
            );
            Speech::Included
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::io;

    use windows_registry::{CURRENT_USER, Key, Type};

    use super::{Registry, Value};

    /// The current user's registry, through `windows-registry` (no unsafe
    /// code here).
    pub(super) struct CurrentUser;

    /// `ERROR_FILE_NOT_FOUND` and `ERROR_PATH_NOT_FOUND` as HRESULTs: the
    /// key or the value is not there.
    const NOT_FOUND: [u32; 2] = [0x8007_0002, 0x8007_0003];

    /// `result`, with "not there" as `None` and other errors as I/O errors.
    fn found<T>(result: windows_registry::Result<T>) -> io::Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) if NOT_FOUND.contains(&error.code().0.cast_unsigned()) => Ok(None),
            Err(error) => Err(io::Error::other(error.message())),
        }
    }

    fn read(key: &str) -> io::Result<Option<Key>> {
        found(CURRENT_USER.options().read().open(key))
    }

    impl Registry for CurrentUser {
        fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
            let Some(key) = read(key)? else {
                return Ok(None);
            };
            let Some(kind) = found(key.get_type(name))? else {
                return Ok(None);
            };
            let value = match kind {
                Type::String | Type::ExpandString => found(key.get_string(name))?.map(Value::Text),
                Type::U32 => found(key.get_u32(name))?.map(Value::Number),
                _ => Some(Value::Other),
            };
            Ok(value)
        }

        fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()> {
            CURRENT_USER
                .create(key)
                .and_then(|key| key.set_string(name, text))
                .map_err(|error| io::Error::other(error.message()))
        }

        fn remove(&self, key: &str, name: &str) -> io::Result<()> {
            let opened = found(CURRENT_USER.options().read().write().open(key))?;
            let Some(key) = opened else {
                return Ok(());
            };
            found(key.remove_value(name)).map(drop)
        }
    }
}

#[cfg(test)]
#[path = "registry-tests.rs"]
mod tests;
