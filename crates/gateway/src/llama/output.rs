//! A model server's output (S-1.12): its log file, the last lines kept in
//! memory for error messages (and S-11.17's refusals found in them), and a
//! count of lines for load progress (S-1.11).
//!
//! The log file is `llama-<safe name>-<port>.log` in the logs folder,
//! `<home>/.runvil/logs`, beside `gateway.log` (S-1.12). Its first line is
//! `# <program> <arguments>`; every line of standard output and standard
//! error follows, with trailing carriage returns and line feeds removed and
//! invalid UTF-8 replaced. Every line, the first included, has keys hidden
//! as it is written, with the log's rules and the values the Gateway knows
//! then (S-3.15, [`crate::log::mask`]), and is kept in memory hidden too, so
//! load errors quote hidden lines. Both streams are read continuously,
//! each on a thread of its own, so a model server that writes a lot never
//! blocks.

use crate::log::Secrets;
use crate::log::mask::mask;
use std::collections::VecDeque;
use std::fs;
use std::fs::File;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Read;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;
/// How many lines are kept in memory (S-1.12).
const KEPT: usize = 200;

/// How many lines a load error quotes (S-1.10, S-1.11).
pub(crate) const QUOTED: usize = 20;

/// `<safe name>`: `name` with every character other than ASCII letters,
/// digits, `-` and `.` replaced by `_` (S-1.12).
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

/// The names in a `<why>` that mean the value is not a number (S-11.17).
const NOT_A_NUMBER: [&str; 7] = [
    "stoi",
    "stof",
    "stod",
    "stol",
    "stoul",
    "stoull",
    "invalid_argument",
];

/// S-11.17's message for the output line `line`, when it is a refusal:
/// `error: invalid argument: <arg>`, or `error while handling argument
/// "<arg>": <why>`, a `<why>` naming one of [`NOT_A_NUMBER`] (as a whole
/// word) said as `the value is not a number`.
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

/// The log file of a model server for `name` on `port` in `folder`.
pub(crate) fn log_path(folder: &Path, name: &str, port: u16) -> PathBuf {
    folder.join(format!("llama-{}-{port}.log", safe_name(name)))
}

/// What has been read so far; clones share it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Output(Arc<Mutex<Inner>>);

#[derive(Debug, Default)]
struct Inner {
    /// The last [`KEPT`] lines.
    lines: VecDeque<String>,
    /// Every line read so far.
    count: u64,
    /// The log file, when it could be opened.
    file: Option<File>,
    /// Its path.
    path: Option<PathBuf>,
    /// The values hidden by value (S-3.15).
    secrets: Secrets,
}

impl Output {
    /// Opens the log file at `path` (making its folder, emptying a file of
    /// the same name) and writes its first line, `# <command line>`, every
    /// line with keys hidden, `secrets` by value. A failure is logged; the
    /// output is then kept in memory only.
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

    /// Reads `stream` line by line on a thread of its own until it ends.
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

    /// Adds one line as read, with keys hidden.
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

    /// The log file's path, when it was made with one.
    pub(crate) fn path(&self) -> Option<PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .path
            .clone()
    }

    /// How many lines have been read so far.
    pub(crate) fn count(&self) -> u64 {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).count
    }

    /// The last `n` lines, oldest first.
    pub(crate) fn last(&self, n: usize) -> Vec<String> {
        let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let skip = inner.lines.len().saturating_sub(n);
        inner.lines.iter().skip(skip).cloned().collect()
    }

    /// S-11.17's message when the kept lines hold the model server's
    /// refusal of an option, the latest such line counting; `Last output:`
    /// and the lines are added by [`Output::quoted`].
    pub(crate) fn refusal(&self) -> Option<String> {
        let inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        inner.lines.iter().rev().find_map(|line| refusal(line))
    }

    /// `message`, then `Last output:` and the last [`QUOTED`] lines, one per
    /// line (S-1.10, S-1.11).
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
mod tests {
    use std::fs;

    use super::{Output, log_path, safe_name};
    use crate::llama::scratch::Scratch;

    #[test]
    fn s1_12_the_log_file_is_named_from_the_safe_name_and_port() {
        assert_eq!(
            safe_name("Qwen/Qwen3-4B-GGUF:Q4_K_M"),
            "Qwen_Qwen3-4B-GGUF_Q4_K_M"
        );
        assert_eq!(safe_name("a b.c-é"), "a_b.c-_");
        let folder = std::path::Path::new("logs");
        assert_eq!(
            log_path(folder, "m:x", 8123),
            folder.join("llama-m_x-8123.log")
        );
    }

    #[test]
    fn s1_12_the_log_starts_with_the_command_line_and_keeps_the_last_200_lines() {
        let scratch = Scratch::new("output");
        let path = scratch.path().join("logs").join("llama-m-1.log");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "left from an earlier start\n").unwrap();
        let output = Output::create(
            &path,
            "C:/llama-server.exe -m m.gguf",
            &crate::log::Secrets::default(),
        );
        for n in 0..250 {
            output.add(&format!("line {n}\r\n"));
        }
        output.read(&b"bytes \xff here\nlast"[..]);
        let started = std::time::Instant::now();
        while output.count() < 252 {
            assert!(started.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# C:/llama-server.exe -m m.gguf\nline 0\nline 1\n"));
        assert!(!text.contains("earlier"));
        assert!(!text.contains('\r'));
        assert!(text.ends_with("bytes \u{fffd} here\nlast\n"), "{text}");
        assert_eq!(output.last(2), ["bytes \u{fffd} here", "last"]);
        assert_eq!(output.last(1000).len(), 200);
        let quoted = output.quoted("it failed.");
        assert!(
            quoted.starts_with("it failed. Last output:\nline 232\n"),
            "{quoted}"
        );
        assert_eq!(quoted.lines().count(), 21);
    }

    #[test]
    fn s3_15_model_server_log_lines_masked_when_written() {
        let scratch = Scratch::new("output-masked");
        let path = scratch.path().join("llama-m-2.log");
        let secrets = crate::log::Secrets::default();
        secrets.hide("Gw7plainGatewayKey");
        let output = Output::create(
            &path,
            "C:/llama-server.exe --api-key sk-abcdefghijklmnopqrstuvwx",
            &secrets,
        );
        output.add("loaded with key Gw7plainGatewayKey\n");
        output.add("token=abc123 and hf_abcdefghijklmnopqrstuvwxyz\n");
        // A secret learned later is hidden from then on.
        secrets.hide("LaterSecretValue99");
        output.add("then LaterSecretValue99\n");
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "# C:/llama-server.exe --api-key <redacted>\n\
             loaded with key <redacted>\n\
             token=<redacted> and <redacted>\n\
             then <redacted>\n"
        );
        assert_eq!(
            output.last(3),
            [
                "loaded with key <redacted>",
                "token=<redacted> and <redacted>",
                "then <redacted>"
            ]
        );
        assert_eq!(output.path(), Some(path));
    }

    /// The refusal message of an output made of `text`'s lines.
    fn refusal(text: &str) -> Option<String> {
        let output = Output::default();
        for line in text.lines() {
            output.add(line);
        }
        output.refusal()
    }

    #[test]
    fn s11_17_an_unknown_argument_is_explained() {
        assert_eq!(
            refusal("build: 1\nerror: invalid argument: --frobnicate \r\nusage: ...").as_deref(),
            Some(
                "llama-server does not recognise the argument '--frobnicate'. Check it in this model's extra arguments, or reinstall llama.cpp if you did not set it."
            )
        );
    }

    #[test]
    fn s11_17_a_rejected_value_is_explained_and_a_number_error_said_plainly() {
        assert_eq!(
            refusal("error while handling argument \"--fit\": unknown value for --fit: 'maybe'")
                .as_deref(),
            Some(
                "llama-server rejected the value for '--fit': unknown value for --fit: 'maybe'. Fix it in the extra arguments for this model."
            )
        );
        for why in [
            "stoi",
            "stof",
            "stod",
            "stol",
            "stoul",
            "stoull",
            "invalid_argument",
            "std::invalid_argument: stoi",
        ] {
            assert_eq!(
                refusal(&format!("error while handling argument \"-b\": {why}")).as_deref(),
                Some(
                    "llama-server rejected the value for '-b': the value is not a number. Fix it in the extra arguments for this model."
                ),
                "{why}"
            );
        }
        // A word only containing one of those names is said as it is.
        assert_eq!(
            refusal("error while handling argument \"-x\": stoic value").as_deref(),
            Some(
                "llama-server rejected the value for '-x': stoic value. Fix it in the extra arguments for this model."
            )
        );
    }

    #[test]
    fn s11_17_other_output_is_no_refusal_and_the_latest_refusal_counts() {
        assert_eq!(
            refusal("error: failed to open GGUF file 'm.gguf'\nout of memory"),
            None
        );
        assert_eq!(refusal(""), None);
        let both = refusal(
            "error: invalid argument: --first\nerror while handling argument \"--second\": bad",
        )
        .unwrap();
        assert!(both.contains("'--second': bad."), "{both}");
    }
}
