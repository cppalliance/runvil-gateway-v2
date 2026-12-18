//! Linux XDG autostart desktop entry for Launch at Login (C-3.10).

use super::{RUN_KEY, RUN_VALUE, Registry, Value};
use gateway_platform::PlatformError;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

/// The autostart entry's file name under the autostart folder.
const DESKTOP_FILE: &str = "runvil-gateway.desktop";

/// The Settings desktop entry's icon beside the release binary (C-3.11).
pub(super) const ICON_FILE: &str = "runvil-gateway.png";

/// `$XDG_CONFIG_HOME` when it is set, non-empty and absolute.
pub(super) fn absolute_config_home(var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    var("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The autostart entry's path under `config_home`.
pub(super) fn autostart_entry_path(config_home: &Path) -> PathBuf {
    config_home.join("autostart").join(DESKTOP_FILE)
}

/// The user's home folder for Linux: `$HOME` when it is a non-empty absolute
/// path, otherwise `fallback()` when that yields an absolute path. A relative
/// path is never returned, so the autostart entry is never written relative
/// to the process's current folder.
pub(super) fn home_dir(
    var: &dyn Fn(&str) -> Option<OsString>,
    fallback: &dyn Fn() -> Option<PathBuf>,
) -> Option<PathBuf> {
    var("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| fallback().filter(|path| path.is_absolute()))
}

/// The XDG autostart entry's path for Linux: `$XDG_CONFIG_HOME/autostart/`
/// when `XDG_CONFIG_HOME` is non-empty and absolute (without consulting
/// `$HOME`), else `<home>/.config/autostart/` for an absolute home.
pub(super) fn autostart_path(
    var: &dyn Fn(&str) -> Option<OsString>,
    fallback: &dyn Fn() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let config_home = absolute_config_home(var)
        .or_else(|| home_dir(var, fallback).map(|home| home.join(".config")))?;
    Some(autostart_entry_path(&config_home))
}

/// Where the XDG autostart entry lives: `$XDG_CONFIG_HOME/autostart/` when
/// `XDG_CONFIG_HOME` is set, non-empty and absolute, otherwise
/// `<home>/.config/autostart/`.
#[cfg(test)]
pub(super) fn desktop_entry_path(home: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    let config_home = absolute_config_home(var).unwrap_or_else(|| home.join(".config"));
    autostart_entry_path(&config_home)
}

/// `program` as Desktop Entry text: UTF-8 with no ASCII control characters
/// (including line breaks and NUL), so a path cannot corrupt or inject lines
/// into a `.desktop` file.
fn desktop_path(program: &Path) -> io::Result<&str> {
    let path = program.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the program path is not valid UTF-8",
        )
    })?;
    if path.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the program path contains a control character",
        ));
    }
    Ok(path)
}

/// `program` as a quoted `Exec` command line with `arguments` after it,
/// escaped in the two layers the freedesktop Desktop Entry specification
/// applies: `Exec` argument quoting, then the generic string-value escape
/// rule.
fn quoted_exec(program: &Path, arguments: &str) -> io::Result<String> {
    let path = desktop_path(program)?;
    let mut quoted = String::with_capacity(path.len() + 2);
    quoted.push('"');
    for ch in path.chars() {
        match ch {
            '\\' => quoted.push_str("\\\\"),
            '"' | '`' | '$' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted.push_str(arguments);
    // Generic string-value escaping is applied on top of Exec quoting, so
    // every backslash in the quoted Exec value is written as `\\`.
    Ok(quoted.replace('\\', "\\\\"))
}

/// `program` as a Desktop Entry `localestring` value (for `Icon`): backslashes
/// are doubled and control characters are refused; the value is not quoted.
fn escaped_localestring(program: &Path) -> io::Result<String> {
    Ok(desktop_path(program)?.replace('\\', "\\\\"))
}

/// The `Exec` value that runs `program` with `--login`.
///
/// # Errors
/// Returns [`io::ErrorKind::InvalidInput`] for a non-UTF-8 path or one with a
/// control character.
pub(super) fn exec_line(program: &Path) -> io::Result<String> {
    quoted_exec(program, " --login")
}

/// The Settings page's desktop entry for the Gateway at `program`: an
/// absolute `Exec` opening `--browser`, and its sibling `runvil-gateway.png`
/// as the icon (C-3.11).
///
/// # Errors
/// Returns [`io::ErrorKind::InvalidInput`] for a relative, non-UTF-8 or
/// control-character program path.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the installer writes the Settings desktop entry at install time (C-3.11)"
    )
)]
pub(in crate::startup) fn settings_desktop_entry(program: &Path) -> io::Result<String> {
    if !program.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the program path is not absolute",
        ));
    }
    let exec = quoted_exec(program, " --browser")?;
    let icon = escaped_localestring(&program.with_file_name(ICON_FILE))?;
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Runvil Gateway Settings\nExec={exec}\nIcon={icon}\nCategories=Utility;Development;\nTerminal=false\n"
    ))
}

/// The desktop entry's full text for `exec`.
fn desktop_entry_text(exec: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName=Runvil Gateway\nExec={exec}\nHidden=false\n")
}

/// The Linux XDG autostart desktop entry.
#[derive(Debug)]
pub(super) struct XdgAutostart {
    path: PathBuf,
}

impl XdgAutostart {
    /// The entry at `path`.
    pub(super) fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// The entry in the autostart folder for `home` and `var`.
    #[cfg(test)]
    pub(super) fn from_home(home: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> Self {
        Self::at(desktop_entry_path(home, var))
    }

    /// The entry's file path.
    #[cfg(test)]
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// The entry's `Exec` value when it is present and enabled; `Hidden=true`,
    /// a missing `Type=Application` or a missing `Exec` counts as absent.
    fn enabled_exec(&self) -> io::Result<Option<String>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut in_desktop_entry = false;
        let mut hidden = false;
        let mut kind = None;
        let mut exec = None;
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_desktop_entry = &line[1..line.len() - 1] == "Desktop Entry";
                continue;
            }
            if !in_desktop_entry {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
                "Type" => kind = Some(value.to_owned()),
                "Exec" => exec = Some(value.to_owned()),
                _ => {}
            }
        }
        if hidden || kind.as_deref() != Some("Application") {
            return Ok(None);
        }
        Ok(exec.filter(|exec| !exec.is_empty()))
    }

    /// Writes the desktop entry with `exec`, making the autostart folder when
    /// it is missing.
    fn write_entry(&self, exec: &str) -> io::Result<()> {
        if let Some(parent) = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        gateway_platform::atomic_save(&self.path, desktop_entry_text(exec).as_bytes())
            .map_err(io_error)
    }
}

/// Maps a platform error back to an I/O error where possible.
fn io_error(error: PlatformError) -> io::Error {
    match error {
        PlatformError::Io(source) => source,
        other => io::Error::other(other),
    }
}

impl Registry for XdgAutostart {
    fn get(&self, key: &str, name: &str) -> io::Result<Option<Value>> {
        if key == RUN_KEY && name == RUN_VALUE {
            Ok(self.enabled_exec()?.map(Value::Text))
        } else {
            Ok(None)
        }
    }

    fn set_text(&self, key: &str, name: &str, text: &str) -> io::Result<()> {
        if key == RUN_KEY && name == RUN_VALUE {
            self.write_entry(text)
        } else {
            Ok(())
        }
    }

    fn remove(&self, key: &str, name: &str) -> io::Result<()> {
        if key != RUN_KEY || name != RUN_VALUE {
            return Ok(());
        }
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn set_login_entry(&self, program: &Path, on: bool) -> io::Result<()> {
        if on {
            let exec = exec_line(program)?;
            self.set_text(RUN_KEY, RUN_VALUE, &exec)
        } else {
            self.remove(RUN_KEY, RUN_VALUE)
        }
    }
}
