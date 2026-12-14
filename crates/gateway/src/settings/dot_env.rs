//! The `.env` file beside the settings file (S-2.3): values for `${NAME}`
//! references, which the Gateway loads into its environment before reading
//! the settings; variables already set win. The Gateway never writes it.
//!
//! The file is read with `dotenvy`, as REQUIREMENTS.md R-7 asks (the
//! owner's answer, 2026-11-21; OVERNIGHT-DECISIONS.md 88 and 139):
//! `NAME=value` lines (`export ` before them allowed; a name is letters,
//! digits, `_` and `.`, not starting with a digit), blank and `#` lines
//! skipped, a `# note` after a value dropped, `'...'` taken as written,
//! escapes (`\"`, `\\`, `\$`, `\n`) outside single quotes, `$NAME` and
//! `${NAME}` replaced by the variable (from the environment, else the
//! file's earlier lines), and a quoted value may span lines. A byte-order
//! mark at the start is skipped. Any line dotenvy refuses (or a value
//! holding NUL) makes the configuration invalid, naming the file and the
//! line.

use std::borrow::Cow;
use std::cell::Cell;
use std::io;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
/// The `.env` file's name.
pub(crate) const FILE_NAME: &str = ".env";

/// What `.env` holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DotEnv {
    /// Its variables, in order.
    pub(crate) values: Vec<(String, String)>,
    /// A problem for each line that cannot be read, or for the file.
    pub(crate) problems: Vec<String>,
}

/// The `.env` file beside the settings file `settings_file`.
pub(crate) fn beside(settings_file: &Path) -> PathBuf {
    settings_file.with_file_name(FILE_NAME)
}

/// Reads the `.env` file at `path`; one that is not there holds nothing.
/// A network or device path, a drive with no device now, or a file over
/// 1 MiB is never read: it cannot be read (S-2.18).
pub(crate) fn read(path: &Path) -> DotEnv {
    match gateway_platform::PathPolicy::read_capped(path)
        .map_err(gateway_platform::PlatformError::into_io)
    {
        Ok(text) => parse(path, &text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => DotEnv::default(),
        Err(error) => DotEnv {
            values: Vec::new(),
            problems: vec![cannot_read(path, &error)],
        },
    }
}

/// The problem for a `.env` at `path` that cannot be read.
fn cannot_read(path: &Path, error: &dyn std::error::Error) -> String {
    format!("{FILE_NAME} ({}) cannot be read: {error}", path.display())
}

/// The variables in `text`, read from `path`.
pub(crate) fn parse(path: &Path, text: &str) -> DotEnv {
    let mut read = DotEnv::default();
    // Notepad and other editors may begin the file with a byte-order mark;
    // dotenvy's iterator keeps it.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // dotenvy refuses a last line ending in a space but no line end.
    let text = if text.is_empty() || text.ends_with('\n') {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(format!("{text}\n"))
    };
    let feed = LineFeed::new(text.as_bytes());
    let problem = |line: usize| {
        format!(
            "{FILE_NAME} ({}) line {line}: expected NAME=value",
            path.display()
        )
    };
    for item in dotenvy::from_read_iter(&feed) {
        match item {
            Ok((name, value)) if !value.contains('\0') => read.values.push((name, value)),
            Ok(_) => read.problems.push(problem(feed.line())),
            Err(dotenvy::Error::LineParse(refused, _)) => {
                read.problems.push(problem(feed.first_line_of(&refused)));
            }
            Err(error) => {
                read.problems.push(cannot_read(path, &error));
                break;
            }
        }
    }
    read
}

/// The file's text handed to dotenvy one line per read, so the line it is
/// at is known: it reads through a buffer that asks for more only once it
/// has used up what it was given.
#[derive(Debug)]
struct LineFeed<'text> {
    /// The whole text.
    text: &'text [u8],
    /// How many bytes were handed out.
    at: Cell<usize>,
    /// How many line ends were handed out.
    ends: Cell<usize>,
    /// Whether part of a line after the last line end was handed out.
    mid_line: Cell<bool>,
}

impl<'text> LineFeed<'text> {
    /// `text`, nothing handed out yet.
    fn new(text: &'text [u8]) -> Self {
        Self {
            text,
            at: Cell::new(0),
            ends: Cell::new(0),
            mid_line: Cell::new(false),
        }
    }

    /// The number of the last line handed out (from 1).
    fn line(&self) -> usize {
        self.ends.get() + usize::from(self.mid_line.get())
    }

    /// The number of the line where `refused` starts: the text dotenvy
    /// refused, which ends on the last line handed out.
    fn first_line_of(&self, refused: &str) -> usize {
        let ends = refused.matches('\n').count();
        let inner = if refused.ends_with('\n') {
            ends.saturating_sub(1)
        } else {
            ends
        };
        self.line().saturating_sub(inner).max(1)
    }
}

impl Read for &LineFeed<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let at = self.at.get();
        let rest = self.text.get(at..).unwrap_or_default();
        let line = rest
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(rest.len(), |end| end + 1);
        let count = line.min(out.len());
        let (Some(to), Some(from)) = (out.get_mut(..count), rest.get(..count)) else {
            return Ok(0);
        };
        to.copy_from_slice(from);
        self.at.set(at + count);
        // Each read hands out at most one line end, as its last byte.
        if from.ends_with(b"\n") {
            self.ends.set(self.ends.get() + 1);
            self.mid_line.set(false);
        } else if count > 0 {
            self.mid_line.set(true);
        }
        Ok(count)
    }
}

use crate::settings::problem::Place;
use crate::settings::problem::Problems;
use std::cell::RefCell;
use toml::Table;
use toml::Value;
/// Resolves every reference in `document`'s text values through `var`,
/// adding a problem for each one that cannot be.
pub(super) fn expand(
    document: &mut Table,
    var: &dyn Fn(&str) -> Option<String>,
    problems: &mut Problems,
) {
    for (key, value) in document.iter_mut() {
        expand_value(value, (key, &Place::key(&[key])), var, problems);
    }
}

/// [`expand`] for one value, found at `at` (named so in messages) and
/// `place`.
fn expand_value(
    value: &mut Value,
    (at, place): (&str, &Place),
    var: &dyn Fn(&str) -> Option<String>,
    problems: &mut Problems,
) {
    match value {
        Value::String(text) => match resolve(text, var) {
            Ok(resolved) => *text = resolved,
            Err(problem) => problems.at(place.clone(), format!("{problem} (in {at})")),
        },
        Value::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                let named = format!("{at}[{}]", index + 1);
                expand_value(item, (&named, &place.clone().at(index)), var, problems);
            }
        }
        Value::Table(table) => {
            for (key, item) in table.iter_mut() {
                let named = format!("{at}.{key}");
                expand_value(item, (&named, &place.clone().then(key)), var, problems);
            }
        }
        _ => {}
    }
}

/// `text` with its references resolved through `var`, or why it cannot be.
pub(super) fn resolve(text: &str, var: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut resolved = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(dollar) = rest.find('$') {
        resolved.push_str(&rest[..dollar]);
        let after = &rest[dollar + 1..];
        if let Some(after) = after.strip_prefix('$') {
            resolved.push('$');
            rest = after;
        } else if let Some(inside) = after.strip_prefix('{') {
            let Some(end) = inside.find('}') else {
                return Err("a ${ is not closed with }".to_owned());
            };
            let name = &inside[..end];
            match var(name) {
                Some(value) => resolved.push_str(&value),
                None => return Err(format!("the variable {name} is not set")),
            }
            rest = &inside[end + 1..];
        } else {
            resolved.push('$');
            rest = after;
        }
    }
    resolved.push_str(rest);
    Ok(resolved)
}

/// The names of the variables `value`'s texts refer to, added to `names`.
fn names_in(value: &Value, names: &RefCell<Vec<String>>) {
    match value {
        Value::String(text) => {
            // Read as `resolve` reads it; the values given are thrown away.
            let _ = resolve(text, &|name| {
                names.borrow_mut().push(name.to_owned());
                Some(String::new())
            });
        }
        Value::Array(items) => items.iter().for_each(|item| names_in(item, names)),
        Value::Table(table) => table.values().for_each(|item| names_in(item, names)),
        _ => {}
    }
}

/// Each value (not empty) the references in `tables`' texts are given by
/// `var`, with the reference that gave it (`${NAME}`): what
/// [`written_back`] puts back.
pub(crate) fn used(
    tables: &[&Table],
    var: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let names = RefCell::new(Vec::new());
    for table in tables {
        table.values().for_each(|value| names_in(value, &names));
    }
    let mut names = names.into_inner();
    names.sort();
    names.dedup();
    let mut used: Vec<(String, String)> = names
        .into_iter()
        .filter_map(|name| {
            let value = var(&name).filter(|value| !value.is_empty())?;
            Some((value, format!("${{{name}}}")))
        })
        .collect();
    used.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
    used
}

/// `message` with each value of `used` written back as its reference, in
/// one pass, the longest value first where several start at the same
/// place; a `${...}` already in the message is kept as it is.
pub(crate) fn written_back(message: &str, used: &[(String, String)]) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(next) = rest.chars().next() {
        if let Some((value, reference)) = used
            .iter()
            .filter(|(value, _)| rest.starts_with(value.as_str()))
            .max_by_key(|(value, _)| value.len())
        {
            out.push_str(reference);
            rest = &rest[value.len()..];
        } else if let Some(end) = rest.strip_prefix("${").and_then(|inside| inside.find('}')) {
            out.push_str(&rest[..end + 3]);
            rest = &rest[end + 3..];
        } else {
            out.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
#[path = "dot_env-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dot_env-expand-tests.rs"]
mod expand_tests;
