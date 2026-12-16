//! `llama-server --help` flag probing, description extraction, and file-keyed
//! caching.

use gateway_platform::run_with_limit;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// Timeout for `llama-server --help` probes.
pub const HELP_LIMIT: Duration = Duration::from_secs(10);

const OUTPUT_GRACE: Duration = Duration::from_secs(2);
const REMOVED: &str = "argument has been removed";

/// Parsed `--help` options and descriptions for one `llama-server` executable.
/// All fields are private.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Help {
    options: Option<BTreeMap<String, bool>>,
    flags: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listed {
    Unknown,
    No,
    Yes { takes_value: bool },
}

impl Help {
    /// Constructs an unread [`Help`] (fallback semantics when `--help` fails).
    #[must_use]
    pub fn unread() -> Self {
        Self {
            options: None,
            flags: BTreeMap::new(),
        }
    }

    /// Parses raw `--help` output into a [`Help`] table.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut options = BTreeMap::new();
        for line in text.lines() {
            let (names, takes_value) = option_column(line.trim_end());
            for name in names {
                options.insert(name.to_owned(), takes_value);
            }
        }
        Self {
            options: Some(options),
            flags: described(text),
        }
    }

    /// Whether `--help` output was successfully read (`probe_ok`).
    #[must_use]
    pub const fn was_read(&self) -> bool {
        self.options.is_some()
    }

    /// Flag-to-description map (excluding flags marked removed).
    #[must_use]
    pub const fn flags(&self) -> &BTreeMap<String, String> {
        &self.flags
    }

    /// Sorted list of boolean switch flags taking no value.
    #[must_use]
    pub fn switch_flags(&self) -> Vec<&str> {
        self.flags
            .keys()
            .filter(|name| self.option(name) == Listed::Yes { takes_value: false })
            .map(String::as_str)
            .collect()
    }

    pub(crate) fn option(&self, name: &str) -> Listed {
        match &self.options {
            None => Listed::Unknown,
            Some(options) => match options.get(name) {
                None => Listed::No,
                Some(&takes_value) => Listed::Yes { takes_value },
            },
        }
    }

    pub(crate) fn lists(&self, name: &str) -> bool {
        matches!(self.option(name), Listed::Yes { .. })
    }
}

fn option_column(line: &str) -> (Vec<&str>, bool) {
    let (names, takes_value, _) = option_head(line);
    (names, takes_value)
}

fn option_head(line: &str) -> (Vec<&str>, bool, &str) {
    let mut names = Vec::new();
    if !line.starts_with('-') {
        return (names, false, "");
    }
    let mut rest = line;
    loop {
        let word_end = rest.find([',', ' ']).unwrap_or(rest.len());
        let word = &rest[..word_end];
        if !is_option_name(word) {
            return (names, false, "");
        }
        names.push(word);
        let after = &rest[word_end..];
        let gap_end = after
            .find(|c: char| c != ',' && c != ' ')
            .unwrap_or(after.len());
        let gap = &after[..gap_end];
        rest = &after[gap_end..];
        if rest.is_empty() {
            return (names, false, rest);
        }
        let next_end = rest.find([',', ' ']).unwrap_or(rest.len());
        if !is_option_name(&rest[..next_end]) {
            return (names, gap == " ", rest);
        }
    }
}

fn is_option_name(word: &str) -> bool {
    let body = word
        .strip_prefix("--")
        .or_else(|| word.strip_prefix('-'))
        .unwrap_or("");
    let mut chars = body.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Runs `program --help` within `limit`, returning [`Help::unread()`] with a
/// warning if spawning fails, times out, or produces empty output.
#[must_use]
pub fn probe(program: &Path, limit: Duration) -> Help {
    let mut command = Command::new(program);
    command.arg("--help");
    read_from(command, program, limit)
}

fn read_from(command: Command, program: &Path, limit: Duration) -> Help {
    let unread = |why: &str| {
        tracing::warn!(
            "could not read the options of {} from its --help ({why})",
            program.display()
        );
        Help::unread()
    };
    match run_with_limit(command, limit, OUTPUT_GRACE) {
        Ok((_, output)) if output.trim().is_empty() => unread("it printed nothing"),
        Ok((_, output)) => Help::parse(&output),
        Err(error) => unread(&error.to_string()),
    }
}

type FileKey = (PathBuf, Option<SystemTime>, u64);

/// Single-entry `--help` cache keyed by `(path, mtime, size)`. All fields are
/// private.
#[derive(Debug, Default)]
pub struct Cache {
    last: Mutex<Option<(FileKey, Arc<Help>)>>,
}

impl Cache {
    /// Returns cached [`Help`] for `program` if its `(path, mtime, size)` has
    /// not changed, otherwise runs `reader(program)`.
    pub fn get(&self, program: &Path, reader: impl FnOnce(&Path) -> Help) -> Arc<Help> {
        let key = std::fs::metadata(program)
            .ok()
            .map(|meta| (program.to_path_buf(), meta.modified().ok(), meta.len()));
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let (Some(key), Some((known, help))) = (&key, last.as_ref())
            && key == known
        {
            return Arc::clone(help);
        }
        let help = Arc::new(reader(program));
        if let Some(key) = key {
            *last = Some((key, Arc::clone(&help)));
        }
        help
    }
}

pub(crate) fn flash_attention(help: &Help, wanted: bool) -> Vec<OsString> {
    match (help.option("--flash-attn"), wanted) {
        (Listed::No, _) | (Listed::Yes { takes_value: false }, false) => Vec::new(),
        (Listed::Yes { takes_value: false }, true) => vec!["--flash-attn".into()],
        (Listed::Unknown | Listed::Yes { takes_value: true }, wanted) => {
            vec![
                "--flash-attn".into(),
                if wanted { "on" } else { "off" }.into(),
            ]
        }
    }
}

pub(crate) fn memory_formats(
    help: &Help,
    flash_attention: bool,
    key: Option<&str>,
    value: Option<&str>,
) -> Vec<OsString> {
    let value = value.map(|format| {
        if flash_attention || matches!(format, "f16" | "bf16" | "f32") {
            format
        } else {
            "f16"
        }
    });
    let mut args: Vec<OsString> = Vec::new();
    for (long, short, format) in [
        ("--cache-type-k", "-ctk", key),
        ("--cache-type-v", "-ctv", value),
    ] {
        let option = match (help.option(long), help.lists(short)) {
            (Listed::Unknown | Listed::Yes { .. }, _) => long,
            (Listed::No, true) => short,
            (Listed::No, false) => continue,
        };
        if let Some(format) = format {
            args.push(option.into());
            args.push(format.into());
        }
    }
    args
}

/// Default `--parallel` slot count (`4`, or `1` when `--help` was read and
/// omits `--kv-unified`).
#[must_use]
pub fn default_parallel_slots(help: &Help) -> u32 {
    if matches!(help.option("--kv-unified"), Listed::No) {
        1
    } else {
        4
    }
}

pub(crate) fn start_up_defaults(help: &Help, slots: Option<&Path>) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["--metrics".into()];
    if help.lists("--no-context-shift") {
        args.push("--no-context-shift".into());
    }
    if let Some(slots) = slots {
        args.push("--slot-save-path".into());
        args.push(slots.as_os_str().to_owned());
    }
    args
}

/// Validates and creates the `--slot-save-path` directory when supported by
/// `help` (and ASCII on Windows).
#[must_use]
pub fn slots_folder(help: &Help, folder: &Path) -> Option<PathBuf> {
    if !help.lists("--slot-save-path") {
        return None;
    }
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    if cfg!(windows) && !folder.to_str().is_some_and(str::is_ascii) {
        tracing::info!(
            "saved conversations are off: the folder {} is not plain ASCII",
            folder.display()
        );
        return None;
    }
    if let Err(error) = create_private(&folder) {
        tracing::warn!(
            "saved conversations are off: cannot create {}: {error}",
            folder.display()
        );
        return None;
    }
    Some(folder)
}

fn create_private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

struct Block<'a> {
    names: Vec<&'a str>,
    pieces: Vec<&'a str>,
}

pub(crate) fn described(text: &str) -> BTreeMap<String, String> {
    let mut flags = BTreeMap::new();
    let mut block: Option<Block<'_>> = None;
    for line in text.lines() {
        let line = line.trim_end();
        if line.starts_with('-') {
            finish(block.take(), &mut flags);
            let (names, takes_value, rest) = option_head(line);
            let first = if takes_value {
                rest.split_once(' ').map_or("", |(_, after)| after)
            } else {
                rest
            };
            block = Some(Block {
                names,
                pieces: vec![first.trim()],
            });
        } else if line.is_empty() || !line.starts_with(char::is_whitespace) {
            finish(block.take(), &mut flags);
        } else if let Some(block) = block.as_mut() {
            block.pieces.push(line.trim());
        }
    }
    finish(block, &mut flags);
    flags
}

fn finish(block: Option<Block<'_>>, flags: &mut BTreeMap<String, String>) {
    let Some(block) = block else {
        return;
    };
    let description = block
        .pieces
        .iter()
        .filter(|piece| !piece.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    if description.to_ascii_lowercase().contains(REMOVED) {
        return;
    }
    for name in block.names {
        flags.insert(name.to_owned(), description.clone());
    }
}

#[cfg(test)]
#[path = "help-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "help-flags-tests.rs"]
mod flags_tests;
