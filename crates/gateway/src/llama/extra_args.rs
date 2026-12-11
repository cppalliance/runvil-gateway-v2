//! Checks on a model's extra options for the model server, `extra_args`
//! (S-11.15), and which lists get them (S-11.16).
//!
//! A **checked** list (one a staged edit adds or changes) is refused at its
//! first problem, in S-11.15's order ([`check`]): its size; each item as
//! it is walked ([`step_2`]: control characters, options the Gateway
//! manages (`managed`), values with no option before them, spaces around
//! an option, `--option=value`); `--control-vector-layer-range`'s two
//! values; on Windows its length as one command line (`quote`); the
//! values the Gateway reads, each at its last use (`values`); and files
//! on other computers or in other apps' private folders ([`files`]).
//!
//! A list **written by hand** in `gateway.toml` is the owner's: it gets
//! only that last step, the `--option=value` form included
//! ([`check_files`]), so llama.cpp is never handed such a path, and options
//! the Gateway manages may stay in it (OVERNIGHT-DECISIONS.md 359).
//!
//! Each is a plain function: [`crate::settings`] calls them at start-up and
//! for a staged edit. Everything is judged from the text alone; nothing is
//! looked at on disk.

use crate::settings::is_network_path;
use crate::settings::protected;
use std::path::Path;
/// The most items a checked list may hold (S-11.15).
pub(crate) const MAX_ITEMS: usize = 256;

/// The longest a checked list may be as one Windows command line, in
/// characters after quoting (S-11.14, S-11.15).
pub(crate) const WINDOWS_COMMAND_BUDGET: usize = 24_575;

/// The option that takes two values (S-11.15, step 3).
const RANGE: &str = "--control-vector-layer-range";

/// The options whose values name files (S-11.15, step 6).
const FILE_OPTIONS: &[&str] = &[
    "-mm",
    "--mmproj",
    "--spec-draft-model",
    "-md",
    "--model-draft",
    "-mv",
    "--model-vocoder",
    "--lora",
    "--lora-scaled",
    "--control-vector",
    "--control-vector-scaled",
    "--chat-template-file",
    "--grammar-file",
    "-jf",
    "--json-schema-file",
    "-lcs",
    "--lookup-cache-static",
    "-lcd",
    "--lookup-cache-dynamic",
    "--log-prompts-dir",
    "--video-ffmpeg-dir",
];

/// The most bytes of UTF-8 a checked list may hold, its items' added
/// together (S-11.14): 24,576 on Windows, else 32,768.
pub(crate) const fn max_bytes() -> usize {
    if cfg!(windows) { 24_576 } else { 32_768 }
}

/// One option of a list, as S-11.15 reads it.
struct Flag<'a> {
    /// Its name: the part before any `=`, without surrounding spaces, with
    /// `_` read as `-` in `--` names and `-np` followed by digits read as
    /// `-np`.
    name: String,
    /// The item without its surrounding spaces.
    trimmed: &'a str,
    /// The value after its first `=`, if any.
    attached: Option<&'a str>,
}

/// `item` as an option, or `None` for a value: an option starts with `-`
/// (after surrounding spaces), is not just `-` or `--`, and is not a number
/// (a second character that is a digit or `.`).
fn option(item: &str) -> Option<Flag<'_>> {
    let trimmed = item.trim();
    if !trimmed.starts_with('-') || trimmed == "-" || trimmed == "--" {
        return None;
    }
    if trimmed
        .chars()
        .nth(1)
        .is_some_and(|second| second.is_ascii_digit() || second == '.')
    {
        return None;
    }
    let (written, attached) = match trimmed.split_once('=') {
        Some((written, value)) => (written, Some(value)),
        None => (trimmed, None),
    };
    Some(Flag {
        name: name_of(written),
        trimmed,
        attached,
    })
}

/// `item`'s option name as S-11.15 reads it ([`Flag::name`]) and its
/// attached value, if any; `None` when `item` is a value.
pub(crate) fn read_option(item: &str) -> Option<(String, Option<&str>)> {
    option(item).map(|flag| (flag.name, flag.attached))
}

/// The name of the option written `written`.
fn name_of(written: &str) -> String {
    if let Some(rest) = written.strip_prefix("--") {
        format!("--{}", rest.replace('_', "-"))
    } else if written
        .strip_prefix("-np")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
    {
        "-np".to_owned()
    } else {
        written.to_owned()
    }
}

/// The values of the last use in `list` of any of the options `names`
/// (the one the model server takes), with options read as S-11.15 reads
/// them (an attached value, or the item after the option when it is not an
/// option itself); `None` when `list` gives none of them (S-11.3).
pub(crate) fn last_use<'a>(list: &'a [String], names: &[&str]) -> Option<Vec<&'a str>> {
    uses_of(list)
        .into_iter()
        .rev()
        .find(|used| names.contains(&used.name.as_str()))
        .map(|used| used.values)
}

/// One use of an option in a list, with the values that follow it.
struct Use<'a> {
    /// The option's name ([`Flag::name`]).
    name: String,
    /// Its values: the attached one, or the items after it that are not
    /// options (one, or two for [`RANGE`]).
    values: Vec<&'a str>,
}

/// Every use of an option in `list`, in order, with its values; values
/// with no option before them are left out.
fn uses_of(list: &[String]) -> Vec<Use<'_>> {
    let mut uses: Vec<Use<'_>> = Vec::new();
    let mut room = 0_usize;
    for item in list {
        match option(item) {
            Some(found) => {
                room = match found.attached {
                    Some(_) => 0,
                    None if found.name == RANGE => 2,
                    None => 1,
                };
                uses.push(Use {
                    name: found.name,
                    values: found.attached.into_iter().collect(),
                });
            }
            None => {
                if let Some(last) = uses.last_mut()
                    && room > 0
                {
                    last.values.push(item);
                    room -= 1;
                }
            }
        }
    }
    uses
}

/// The first `count` characters of `text`.
fn first(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// S-11.15's first problem of the checked list `list`, if any.
pub(crate) fn check(list: &[String]) -> Result<(), String> {
    check_on(list, cfg!(windows))
}

/// [`check`], with step 4 (the Windows command line) only when `windows`.
fn check_on(list: &[String], windows: bool) -> Result<(), String> {
    if list.len() > MAX_ITEMS {
        return Err("too many extra llama-server args (limit 256 tokens)".to_owned());
    }
    let bytes: usize = list.iter().map(String::len).sum();
    if bytes > max_bytes() {
        return Err(format!(
            "extra llama-server args are too large (limit {} bytes)",
            max_bytes()
        ));
    }
    step_2(list)?;
    let uses = uses_of(list);
    if uses
        .iter()
        .any(|one| one.name == RANGE && one.values.len() < 2)
    {
        return Err(format!("llama-server flag '{RANGE}' takes two values"));
    }
    if windows {
        let length = self::command_line_length(list);
        if length > WINDOWS_COMMAND_BUDGET {
            return Err(format!(
                "extra llama-server args are too long for a Windows command line ({length} characters after quoting, limit {WINDOWS_COMMAND_BUDGET})"
            ));
        }
    }
    self::check_values(&uses)?;
    files(list)
}

/// Step 6 of S-11.15 alone, for a list written by hand (S-11.16), the
/// `--option=value` form included.
pub(crate) fn check_files(list: &[String]) -> Result<(), String> {
    files(list)
}

/// Step 2 of S-11.15: the first problem found walking `list`.
fn step_2(list: &[String]) -> Result<(), String> {
    let mut room = 0_usize;
    for item in list {
        if item
            .chars()
            .any(|c| c.is_control() && c != '\t' && c != '\n')
        {
            return Err("extra llama-server args cannot contain control characters".to_owned());
        }
        let Some(found) = option(item) else {
            if room == 0 {
                return Err(format!(
                    "extra llama-server args cannot contain a bare value ('{}'); every value must follow its flag",
                    first(item, 64)
                ));
            }
            room -= 1;
            continue;
        };
        if let Some(refusal) = self::refusal(&found.name) {
            return Err(refusal);
        }
        if found.trimmed != item {
            return Err(format!(
                "llama-server does not accept the spaces around '{item}': write it as '{}'",
                found.trimmed
            ));
        }
        if let Some(value) = found.attached {
            return Err(format!(
                "llama-server does not read an attached value: write '{}' and '{}' as two separate arguments, not '{}'",
                found.name,
                first(value, 32),
                first(item, 64)
            ));
        }
        room = if found.name == RANGE { 2 } else { 1 };
    }
    Ok(())
}

/// Step 6 of S-11.15: the first value of a file option in `list` any of
/// whose `,`-separated parts names another computer or a device (S-2.18)
/// or lies inside another app's private folder (S-2.19). Each part is
/// judged as written and without surrounding spaces. A file option's value
/// is its attached one, else the item right after it, even one starting
/// with `-`, as llama.cpp reads it (the conductor's decision, 13.3
/// review); that item is not read as an option of its own.
fn files(list: &[String]) -> Result<(), String> {
    let mut items = list.iter();
    while let Some(item) = items.next() {
        let Some(found) = option(item) else {
            continue;
        };
        if !FILE_OPTIONS.contains(&found.name.as_str()) {
            continue;
        }
        let value = match found.attached {
            Some(value) => value,
            None => match items.next() {
                Some(value) => value.as_str(),
                None => continue,
            },
        };
        file_value(&found.name, value)?;
    }
    Ok(())
}

/// Step 6's problem with `value`, given to the file option `name`.
fn file_value(name: &str, value: &str) -> Result<(), String> {
    let parts = || value.split(',');
    if parts().any(is_network_path) {
        return Err(format!(
            "llama-server flag '{name}' names a network or device path ('{}'); only files on this computer's drives may be given (Windows would contact the computer it names)",
            first(value, 64)
        ));
    }
    if parts().any(|part| {
        protected::is_private(Path::new(part)) || protected::is_private(Path::new(part.trim()))
    }) {
        return Err(format!(
            "llama-server flag '{name}' names a file inside another app's private folder, which the Gateway never reads or writes"
        ));
    }
    Ok(())
}

/// The options the Gateway manages (S-11.15).
pub(crate) const MANAGED: &[&str] = &[
    // The model and slots.
    "-np",
    "--parallel",
    "--n-parallel",
    "-m",
    "--model",
    "-a",
    "--alias",
    "-mu",
    "--model-url",
    "-dr",
    "--docker-repo",
    "-hf",
    "-hfr",
    "--hf-repo",
    "-hff",
    "--hf-file",
    "-hfv",
    "-hfrv",
    "--hf-repo-v",
    "-hffv",
    "--hf-file-v",
    "-hft",
    "--hf-token",
    "-mmu",
    "--mmproj-url",
    // Network and keys.
    "--host",
    "--port",
    "--path",
    "--api-prefix",
    "--reuse-port",
    "--api-key",
    "--api-key-file",
    "--ssl-key-file",
    "--ssl-cert-file",
    // The model server's own web page.
    "--webui",
    "--no-webui",
    "--ui",
    "--no-ui",
    "--ui-config",
    "--webui-config",
    "--ui-config-file",
    "--webui-config-file",
    "--ui-mcp-proxy",
    "--webui-mcp-proxy",
    "--no-ui-mcp-proxy",
    "--no-webui-mcp-proxy",
    // Router mode.
    "--models-dir",
    "--models-preset",
    "--models-max",
    "--models-autoload",
    "--no-models-autoload",
    // Model type and tools.
    "--embedding",
    "--embeddings",
    "--rerank",
    "--reranking",
    "--pooling",
    "--tools",
    "-ag",
    "--agent",
    "-no-ag",
    "--no-agent",
    "--tools-runtime",
    "--mcp-servers-config",
    "--mcp-servers-json",
    // Cross-site access.
    "--cors-origins",
    "--cors-headers",
    "--cors-methods",
    "--cors-credentials",
    "--no-cors-credentials",
    // Files the model server writes.
    "--media-path",
    "--log-file",
    "--log-disable",
    "--slot-save-path",
    // Options that only print and exit.
    "-h",
    "--help",
    "--usage",
    "--version",
    "--list-devices",
    "-cl",
    "--cache-list",
    "--completion-bash",
];

/// The options whose refusal says to set `parallel` instead.
const SLOTS: [&str; 3] = ["-np", "--parallel", "--n-parallel"];

/// S-11.15's refusal of the option named `name`, when the Gateway manages
/// it.
pub(crate) fn refusal(name: &str) -> Option<String> {
    if !MANAGED.contains(&name) {
        return None;
    }
    let hint = if SLOTS.contains(&name) {
        "; set parallel instead"
    } else {
        ""
    };
    Some(format!(
        "llama-server flag '{name}' is managed by the Gateway and cannot be passed as an extra arg{hint}"
    ))
}

/// `item` quoted the Windows way: in quotes when it has a space or tab or
/// is empty; a quote preceded by a backslash; backslashes before a quote,
/// or before the closing quote, doubled.
pub(crate) fn quoted(item: &str) -> String {
    let wrap = item.is_empty() || item.contains([' ', '\t']);
    let mut out = String::with_capacity(item.len() + 2);
    if wrap {
        out.push('"');
    }
    let mut backslashes = 0_usize;
    for c in item.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    if wrap {
        out.push_str(&"\\".repeat(backslashes * 2));
        out.push('"');
    } else {
        out.push_str(&"\\".repeat(backslashes));
    }
    out
}

/// The length of `list` as one Windows command line, in characters.
pub(crate) fn command_line_length(list: &[String]) -> usize {
    let items: usize = list.iter().map(|item| quoted(item).chars().count()).sum();
    items + list.len().saturating_sub(1)
}

/// The context's names.
const CONTEXT: [&str; 2] = ["-c", "--ctx-size"];

/// The layers' names.
const LAYERS: [&str; 3] = ["-ngl", "--gpu-layers", "--n-gpu-layers"];

/// The cards' shares' names.
const SPLIT: [&str; 2] = ["-ts", "--tensor-split"];

/// The thinking budget's name.
const BUDGET: [&str; 1] = ["--reasoning-budget"];

/// The first problem of the values in `uses`, in S-11.15's order.
fn check_values(uses: &[Use<'_>]) -> Result<(), String> {
    if let Some(one) = last(uses, &CONTEXT) {
        context(one)?;
    }
    if let Some(one) = last(uses, &LAYERS) {
        layers(value(one))?;
    }
    if let Some(one) = last(uses, &SPLIT) {
        split(value(one))?;
    }
    if let Some(one) = last(uses, &BUDGET) {
        let budget = value(one).and_then(|text| text.parse::<i64>().ok());
        if let Some(problem) = crate::settings::budget_problem(budget) {
            return Err(problem);
        }
    }
    Ok(())
}

/// The last use in `uses` of an option named one of `names`.
fn last<'u, 'a>(uses: &'u [Use<'a>], names: &[&str]) -> Option<&'u Use<'a>> {
    uses.iter()
        .rev()
        .find(|one| names.contains(&one.name.as_str()))
}

/// The value of `one`, if it has one.
fn value<'a>(one: &Use<'a>) -> Option<&'a str> {
    one.values.first().copied()
}

/// `-c` or `--ctx-size`: a whole number from 0 up.
fn context(one: &Use<'_>) -> Result<(), String> {
    match value(one).and_then(|text| text.parse::<i64>().ok()) {
        None => Err(format!(
            "llama-server flag '{}' requires an integer value",
            one.name
        )),
        Some(..0) => Err(format!(
            "llama-server flag '{}' requires a non-negative integer value",
            one.name
        )),
        Some(_) => Ok(()),
    }
}

/// `-ngl`, `--gpu-layers` or `--n-gpu-layers`: `auto`, `all` or a whole
/// number from -1 up.
fn layers(value: Option<&str>) -> Result<(), String> {
    let start = "llama-server GPU layers flag requires an integer value";
    match value {
        Some("auto" | "all") => Ok(()),
        Some(text) => match text.parse::<i64>() {
            Ok(..-1) => Err(format!("{start} of at least -1")),
            Ok(_) => Ok(()),
            Err(_) => Err(format!("{start}, auto, or all")),
        },
        None => Err(format!("{start}, auto, or all")),
    }
}

/// `-ts` or `--tensor-split`: numbers separated by `,` or `/`, each finite
/// and from 0 up, with a positive total (S-12.12). A part that is not a
/// number gets S-12.12's message for a list that is not numbers.
fn split(value: Option<&str>) -> Result<(), String> {
    let shares: Option<Vec<f64>> = value.and_then(|text| {
        text.split([',', '/'])
            .map(|part| part.trim().parse::<f64>().ok())
            .collect()
    });
    let Some(shares) = shares else {
        return Err("`tensor_split` must be a list of numbers".to_owned());
    };
    if shares
        .iter()
        .any(|share| !share.is_finite() || *share < 0.0)
    {
        return Err("tensor_split entries must be finite and non-negative".to_owned());
    }
    if shares.iter().sum::<f64>() <= 0.0 {
        return Err("tensor_split must have a positive total".to_owned());
    }
    Ok(())
}

#[cfg(test)]
#[path = "extra_args-tests.rs"]
mod tests;
