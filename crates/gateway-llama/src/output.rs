//! Secret-masked stdout/stderr capture and CLI argument-refusal extraction for
//! `llama-server` child processes.

use gateway_platform::{Secrets, mask};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

const KEPT: usize = 200;
pub(crate) const QUOTED: usize = 20;

const NOT_A_NUMBER: [&str; 7] = [
    "stoi",
    "stof",
    "stod",
    "stol",
    "stoul",
    "stoull",
    "invalid_argument",
];

pub(crate) fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn refusal(line: &str) -> Option<String> {
    const UNKNOWN: &str = "error: invalid argument: ";
    const REJECTED: &str = "error while handling argument \"";
    if let Some((_, arg)) = line.split_once(UNKNOWN) {
        let arg = arg.trim();
        return Some(format!(
            "llama-server does not recognise the argument '{arg}'. Check it in this model's extra arguments, or reinstall llama.cpp if you did not set it."
        ));
    }
    let (_, rest) = line.split_once(REJECTED)?;
    let (arg, why) = rest.split_once("\": ")?;
    let why = why.trim();
    let named = why
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| NOT_A_NUMBER.contains(&word));
    let why = if named {
        "the value is not a number"
    } else {
        why
    };
    Some(format!(
        "llama-server rejected the value for '{arg}': {why}. Fix it in the extra arguments for this model."
    ))
}

pub(crate) fn log_path(folder: &Path, name: &str, port: u16) -> PathBuf {
    folder.join(format!("llama-{}-{port}.log", safe_name(name)))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Output(Arc<Mutex<Inner>>);

#[derive(Debug, Default)]
struct Inner {
    lines: VecDeque<String>,
    count: u64,
    file: Option<File>,
    path: Option<PathBuf>,
    secrets: Secrets,
}

impl Output {
    pub(crate) fn create(path: &Path, command_line: &str, secrets: &Secrets) -> Self {
        let first = mask(&format!("# {command_line}"), &secrets.values());
        let opened = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| File::create(path))
            .and_then(|mut file| {
                writeln!(file, "{first}")?;
                Ok(file)
            });
        let file = match opened {
            Ok(file) => Some(file),
            Err(error) => {
                tracing::warn!(
                    "cannot write the model server log {}: {error}",
                    path.display()
                );
                None
            }
        };
        Self(Arc::new(Mutex::new(Inner {
            file,
            path: Some(path.to_path_buf()),
            secrets: secrets.clone(),
            ..Inner::default()
        })))
    }

    pub(crate) fn read(&self, stream: impl Read + Send + 'static) {
        let output = self.clone();
        let started = thread::Builder::new()
            .name("llama-output".to_owned())
            .spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut bytes = Vec::new();
                loop {
                    bytes.clear();
                    match reader.read_until(b'\n', &mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => output.add(&String::from_utf8_lossy(&bytes)),
                    }
                }
            });
        if let Err(error) = started {
            tracing::warn!("cannot read a model server's output: {error}");
        }
    }

    pub(crate) fn add(&self, line: &str) {
        let line = line.trim_end_matches(['\r', '\n']);
        let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let line = mask(line, &inner.secrets.values());
        let line = line.as_str();
        if let Some(file) = &mut inner.file {
            let _ = writeln!(file, "{line}");
        }
        if inner.lines.len() == KEPT {
            inner.lines.pop_front();
        }
        inner.lines.push_back(line.to_owned());
        inner.count += 1;
    }

    pub(crate) fn path(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .path
            .clone()
    }

    pub(crate) fn count(&self) -> u64 {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).count
    }

    pub(crate) fn last(&self, n: usize) -> Vec<String> {
        let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let skip = inner.lines.len().saturating_sub(n);
        inner.lines.iter().skip(skip).cloned().collect()
    }

    pub(crate) fn refusal(&self) -> Option<String> {
        let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        inner.lines.iter().rev().find_map(|line| refusal(line))
    }

    pub(crate) fn quoted(&self, message: &str) -> String {
        let mut text = format!("{message} Last output:");
        for line in self.last(QUOTED) {
            text.push('\n');
            text.push_str(&line);
        }
        text
    }
}

#[cfg(test)]
#[path = "output-tests.rs"]
mod tests;
