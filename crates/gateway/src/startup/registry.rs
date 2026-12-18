//! Launch at Login and the installer's speech choice: the Windows `HKCU`
//! registry ([`Registry`]) and the Linux XDG autostart desktop entry, using an
//! unavailable registry in release builds without a usable location and an
//! in-memory [`StandIn`] in debug/test builds, so tests never touch the real
//! OS registry or autostart folder.

use crate::settings::Speech;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The key holding the login entries, under the current user.
#[cfg(any(windows, target_os = "linux", test))]
pub(in crate::startup) const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The Gateway's login entry's value name.
#[cfg(any(windows, target_os = "linux", test))]
pub(in crate::startup) const RUN_VALUE: &str = "RunvilGateway";

/// The key the Windows installer records its choices in, under the
/// current user.
pub(in crate::startup) const INSTALLER_KEY: &str = r"Software\Runvil\Runvil";

/// The installer's "Speech to Text" choice's value name.
pub(in crate::startup) const INSTALL_STT: &str = "InstallSTT";

/// A registry value, as far as the Gateway cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::startup) enum Value {
    /// Text (`REG_SZ` or `REG_EXPAND_SZ`).
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(
            dead_code,
            reason = "only the Windows registry and the Linux XDG autostart entry hold text values"
        )
    )]
    Text(String),
    /// A DWORD.
    #[cfg_attr(
        not(any(windows, test)),
        expect(
            dead_code,
            reason = "the Windows registry is the only source of DWORD values"
        )
    )]
    Number(u32),
    /// Any other kind.
    #[cfg_attr(
        not(any(windows, test)),
        expect(
            dead_code,
            reason = "the Windows registry is the only source of other value kinds"
        )
    )]
    Other,
}

/// The current user's registry values (`HKCU`).
pub(in crate::startup) trait Registry: Send + Sync {
    /// The value `name` under `key`, or `None` when the key or the value is
    /// not there.
    fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>>;
    /// Writes the text value `name` under `key`, making the key if needed.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(
            dead_code,
            reason = "Launch at Login uses the Windows registry and the Linux XDG autostart entry"
        )
    )]
    fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()>;
    /// Removes the value `name` under `key`; one not there is fine.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(
            dead_code,
            reason = "Launch at Login uses the Windows registry and the Linux XDG autostart entry"
        )
    )]
    fn remove(&self, key: &str, name: &str) -> io::Result<()>;

    /// Writes (`on`) or removes the login entry for the Gateway at `program`.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(
            dead_code,
            reason = "Launch at Login uses the Windows registry and the Linux XDG autostart entry"
        )
    )]
    fn set_login_entry(&self, program: &Path, on: bool) -> io::Result<()> {
        #[cfg(any(windows, target_os = "linux", test))]
        {
            if on {
                self.set_text(RUN_KEY, RUN_VALUE, &login_entry(program))
            } else {
                self.remove(RUN_KEY, RUN_VALUE)
            }
        }
        #[cfg(not(any(windows, target_os = "linux", test)))]
        {
            let _ = (program, on);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Launch at Login is not built for this system",
            ))
        }
    }
}

/// An in-memory registry: the tests' stand-in, and test builds'.
#[derive(Debug, Default)]
pub(in crate::startup) struct StandIn(Mutex<BTreeMap<(String, String), Value>>);

impl StandIn {
    /// Sets `name` under `key` to `value`.
    #[cfg(test)]
    pub(in crate::startup) fn set(&self, key: &str, name: &str, value: Value) {
        self.values()
            .insert((key.to_owned(), name.to_owned()), value);
    }

    /// How many values it holds.
    #[cfg(test)]
    pub(in crate::startup) fn len(&self) -> usize {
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

/// A registry for a release build with no usable autostart location: it
/// reads as absent and refuses every write instead of pretending to save.
#[cfg(not(windows))]
#[derive(Debug)]
pub(in crate::startup) struct Unavailable;

#[cfg(not(windows))]
impl Registry for Unavailable {
    fn get(&self, _: &str, _: &str) -> io::Result<Option<Value>> {
        Ok(None)
    }

    fn set_text(&self, _: &str, _: &str, _: &str) -> io::Result<()> {
        Err(unavailable())
    }

    fn remove(&self, _: &str, _: &str) -> io::Result<()> {
        Err(unavailable())
    }
}

#[cfg(not(windows))]
fn unavailable() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the autostart folder is unknown: Launch at Login is unavailable",
    )
}

/// The registry this run uses: the current user's on Windows in a release
/// build, the XDG autostart entry on Linux, an unavailable registry in a
/// release build without a usable location, and an empty stand-in in test
/// builds (R-41).
pub(in crate::startup) fn for_this_run() -> Arc<dyn Registry> {
    if cfg!(debug_assertions) {
        tracing::info!(
            "the OS autostart entry is left alone in test builds (R-41): a stand-in is used"
        );
        return Arc::new(StandIn::default());
    }
    system()
}

#[cfg(windows)]
fn system() -> Arc<dyn Registry> {
    Arc::new(windows::CurrentUser)
}

#[cfg(target_os = "linux")]
fn system() -> Arc<dyn Registry> {
    let var = |name: &str| std::env::var_os(name);
    if let Some(path) = linux::autostart_path(&var, &dirs::home_dir) {
        Arc::new(linux::XdgAutostart::at(path))
    } else {
        tracing::warn!("the autostart folder is unknown: Launch at Login is unavailable");
        Arc::new(Unavailable)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn system() -> Arc<dyn Registry> {
    Arc::new(Unavailable)
}

/// The Windows registry's login entry's text for the Gateway at `program`.
#[cfg(any(windows, target_os = "linux", test))]
pub(in crate::startup) fn login_entry(program: &Path) -> String {
    format!("\"{}\" --login", program.display())
}

/// Whether the Gateway's login entry is there. One that cannot be
/// read counts as not there, with a warning.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(
        dead_code,
        reason = "Launch at Login uses the Windows registry and the Linux XDG autostart entry"
    )
)]
pub(in crate::startup) fn launches_at_login(registry: &dyn Registry) -> bool {
    #[cfg(any(windows, target_os = "linux", test))]
    {
        match registry.get(RUN_KEY, RUN_VALUE) {
            Ok(value) => value.is_some(),
            Err(error) => {
                tracing::warn!("cannot read the Launch at Login entry: {error}");
                false
            }
        }
    }
    #[cfg(not(any(windows, target_os = "linux", test)))]
    {
        let _ = registry;
        false
    }
}

/// Writes (`on`) or removes the login entry for the Gateway at `program`.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(
        dead_code,
        reason = "Launch at Login uses the Windows registry and the Linux XDG autostart entry"
    )
)]
pub(in crate::startup) fn set_launch_at_login(
    registry: &dyn Registry,
    program: &Path,
    on: bool,
) -> io::Result<()> {
    registry.set_login_entry(program, on)
}

/// The installer's speech choice: declined only by DWORD 0. One
/// that cannot be read keeps speech, with a warning.
pub(in crate::startup) fn installer_speech(registry: &dyn Registry) -> Speech {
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

#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
mod windows;

#[cfg(test)]
#[path = "registry-tests.rs"]
mod tests;
