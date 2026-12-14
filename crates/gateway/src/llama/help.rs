//! What the installed model server accepts, read from its `--help`
//! (S-11.13), and the start-up options that depend on it (S-11.8's flash
//! attention and memory formats, S-11.11's defaults).
//!
//! The program is run with `--help` (10-second limit) once per program
//! file, told apart by its path, change time and size, and again when the
//! file changes ([`Cache`]). An option counts when it is named in the
//! option column of a line beginning with `-`: the leading words that look
//! like `-x` or `--long-name` (a letter first), separated by commas and
//! spaces, up to the first other word. That word is the option's value
//! placeholder only when exactly one space separates it from the last name
//! (S-11.14's reading), so `-fa, --flash-attn [on|off|auto]  ...` takes a
//! value and `--metrics, --no-metrics      ...` does not. A help that cannot
//! be read (the program cannot be started, it gives no answer within the
//! limit, or it prints nothing) leaves the options unknown, and the
//! fallback of S-11.13 applies.

use gateway_platform::run_with_limit;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::SystemTime;
/// How long `--help` may take (S-11.13).
pub(crate) const HELP_LIMIT: Duration = Duration::from_secs(10);

/// How long the output of a finished `--help` is still waited for.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// What the model server program's help says it accepts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Help {
    /// Each option name the help lists, and whether it takes a value;
    /// `None` when the help could not be read.
    options: Option<BTreeMap<String, bool>>,
    /// Each option name the help's blocks give, with its description
    /// (S-11.14); empty when the help could not be read.
    flags: BTreeMap<String, String>,
}

/// What the help says of one option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listed {
    /// The help could not be read.
    Unknown,
    /// The help does not list it.
    No,
    /// The help lists it; whether it takes a value.
    Yes {
        /// Whether a value placeholder follows its names.
        takes_value: bool,
    },
}

impl Help {
    /// A help that could not be read.
    pub(crate) fn unread() -> Self {
        Self {
            options: None,
            flags: BTreeMap::new(),
        }
    }

    /// The options listed in the help text `text`.
    pub(crate) fn parse(text: &str) -> Self {
        let mut options = BTreeMap::new();
        for line in text.lines() {
            let (names, takes_value) = option_column(line.trim_end());
            for name in names {
                options.insert(name.to_owned(), takes_value);
            }
        }
        Self {
            options: Some(options),
            flags: self::described(text),
        }
    }

    /// Whether the help was read (S-11.14's `probe_ok`).
    pub(crate) fn was_read(&self) -> bool {
        self.options.is_some()
    }

    /// Each option name with its description (S-11.14's `flags`),
    /// leaving out the blocks whose description says "argument has been
    /// removed".
    pub(crate) fn flags(&self) -> &BTreeMap<String, String> {
        &self.flags
    }

    /// The names in [`Self::flags`] that take no value (S-11.14's
    /// `switch_flags`), sorted.
    pub(crate) fn switch_flags(&self) -> Vec<&str> {
        self.flags
            .keys()
            .filter(|name| self.option(name) == Listed::Yes { takes_value: false })
            .map(String::as_str)
            .collect()
    }

    /// What the help says of the option `name`.
    pub(crate) fn option(&self, name: &str) -> Listed {
        match &self.options {
            None => Listed::Unknown,
            Some(options) => match options.get(name) {
                None => Listed::No,
                Some(&takes_value) => Listed::Yes { takes_value },
            },
        }
    }

    /// Whether the help was read and lists `name`.
    pub(crate) fn lists(&self, name: &str) -> bool {
        matches!(self.option(name), Listed::Yes { .. })
    }
}

/// The option names of `line` and whether a value placeholder follows
/// them; no names unless the line begins with `-`.
fn option_column(line: &str) -> (Vec<&str>, bool) {
    let (names, takes_value, _) = option_head(line);
    (names, takes_value)
}

/// [`option_column`], and the rest of `line` from the first word after
/// the names (the value placeholder when there is one); empty when the
/// line names nothing.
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

/// Whether `word` looks like `-x` or `--long-name`: one or two dashes, a
/// letter, then letters, digits, `-` or `_`.
fn is_option_name(word: &str) -> bool {
    let body = word
        .strip_prefix("--")
        .or_else(|| word.strip_prefix('-'))
        .unwrap_or("");
    let mut chars = body.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Runs `program --help`, allowed `limit`, and reads its answer (standard
/// output and standard error). A program that cannot be started, gives no
/// answer in time, or prints nothing gives [`Help::unread`], with a warning
/// in the log.
pub(crate) fn read(program: &Path, limit: Duration) -> Help {
    let mut command = Command::new(program);
    command.arg("--help");
    read_from(command, program, limit)
}

/// [`read`] with the `--help` command `command` of `program`.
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

/// What tells one program file from another: its path, change time and
/// size.
type FileKey = (PathBuf, Option<SystemTime>, u64);

/// The help of the program file last read; one per Gateway.
#[derive(Debug, Default)]
pub(crate) struct Cache {
    last: Mutex<Option<(FileKey, Arc<Help>)>>,
}

impl Cache {
    /// The help of `program`, read with `reader` unless the same file (path,
    /// change time and size) was read before. A file whose details cannot
    /// be read is read every time.
    pub(crate) fn get(&self, program: &Path, reader: impl FnOnce(&Path) -> Help) -> Arc<Help> {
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

/// S-11.8's flash attention, `wanted` or not (S-11.25): `--flash-attn on`
/// (`off` when not wanted), when the build has the option or its help could
/// not be read (S-11.13; OVERNIGHT-DECISIONS.md 338); nothing when the help was read and does not list
/// it. When the help shows the option takes no value: a bare
/// `--flash-attn` when wanted, else nothing, off being those builds' own
/// default (OVERNIGHT-DECISIONS.md 331).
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

/// S-11.8's memory formats: `--cache-type-k <key>` and `--cache-type-v
/// <value>` for each format given (read by [`crate::settings::LocalModel`]),
/// each only when the build has the option (S-11.3): under the long name
/// when `help` lists it, else under the short name (`-ctk`, `-ctv`) when it
/// lists that; a help that could not be read counts as listing the long
/// name (S-11.13). Without flash attention (`flash_attention` false: the
/// build has none, or the entry turns it off), a quantized value format (anything but `f16`, `bf16`
/// and `f32`) is given as `f16`, which llama.cpp needs.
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

/// The model server's own number of request slots when `parallel` is not
/// set (S-11.14): 4, or 1 when the help was read and does not list
/// `--kv-unified`.
pub(crate) fn default_parallel_slots(help: &Help) -> u32 {
    if matches!(help.option("--kv-unified"), Listed::No) {
        1
    } else {
        4
    }
}

/// S-11.11's defaults: `--metrics` always; `--no-context-shift` when the
/// help was read and lists it; `--slot-save-path <slots>` when `slots` is
/// given (see [`slots_folder`]).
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

/// The saved-conversations folder to pass with `--slot-save-path`
/// (S-11.11): `folder` as an absolute path, when the help was read and
/// lists the option, and, on Windows, the path is plain ASCII. The folder
/// is created first (readable by its owner only on Linux and macOS); when
/// that fails, the option is left out with a warning.
pub(crate) fn slots_folder(help: &Help, folder: &Path) -> Option<PathBuf> {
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

/// Creates `folder` and its parents; on Linux and macOS readable by its
/// owner only.
fn create_private(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// What marks a block as an option that no longer works (S-11.14).
const REMOVED: &str = "argument has been removed";

/// One block being read: its names and the pieces of its description.
struct Block<'a> {
    names: Vec<&'a str>,
    pieces: Vec<&'a str>,
}

/// Each option name the blocks of the help text `text` give, with its
/// description (S-11.14).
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

/// Adds the names of `block` with its description to `flags`, unless it
/// names nothing or its option has been removed.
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
