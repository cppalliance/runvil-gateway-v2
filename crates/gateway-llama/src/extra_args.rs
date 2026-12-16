//! `extra_args` validation, managed-flag allowlisting,
//! Windows command-line length budgeting, and `--reasoning-budget` bounds.

use crate::error::LlamaError;
use gateway_platform::PathPolicy;
use std::path::Path;

pub(crate) const MAX_ITEMS: usize = 256;

/// Maximum Windows command-line character budget for `extra_args` after quoting.
pub const WINDOWS_COMMAND_BUDGET: usize = 24_575;

const RANGE: &str = "--control-vector-layer-range";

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

/// Maximum total UTF-8 byte length of a checked `extra_args` list (`24,576` on
/// Windows, `32,768` elsewhere).
#[must_use]
pub const fn max_bytes() -> usize {
    if cfg!(windows) { 24_576 } else { 32_768 }
}

/// Validates `--reasoning-budget` (`None` when not an integer; valid range
/// `-1..=2_147_483_647`).
#[must_use]
pub fn budget_problem(budget: Option<i64>) -> Option<String> {
    let start = "llama-server --reasoning-budget requires";
    match budget {
        None => Some(format!("{start} an integer value")),
        Some(..-1) => Some(format!("{start} a value of at least -1")),
        Some(2_147_483_648..) => Some(format!("{start} a value of at most 2147483647")),
        Some(_) => None,
    }
}

struct Flag<'a> {
    name: String,
    trimmed: &'a str,
    attached: Option<&'a str>,
}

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

pub(crate) fn read_option(item: &str) -> Option<(String, Option<&str>)> {
    option(item).map(|flag| (flag.name, flag.attached))
}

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

pub(crate) fn last_use<'a>(list: &'a [String], names: &[&str]) -> Option<Vec<&'a str>> {
    uses_of(list)
        .into_iter()
        .rev()
        .find(|used| names.contains(&used.name.as_str()))
        .map(|used| used.values)
}

struct Use<'a> {
    name: String,
    values: Vec<&'a str>,
}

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

fn first(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Runs the full `S-11.15` validation pipeline on a staged `extra_args` list.
///
/// # Errors
/// Returns [`LlamaError::InvalidExtraArgs`] on the first violation.
pub fn check(list: &[String]) -> Result<(), LlamaError> {
    check_on(list, cfg!(windows)).map_err(|message| LlamaError::InvalidExtraArgs { message })
}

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
        let length = command_line_length(list);
        if length > WINDOWS_COMMAND_BUDGET {
            return Err(format!(
                "extra llama-server args are too long for a Windows command line ({length} characters after quoting, limit {WINDOWS_COMMAND_BUDGET})"
            ));
        }
    }
    check_values(&uses)?;
    files(list)
}

/// Runs step 6 (`S-11.16` file-path safety) on a hand-written `gateway.toml`
/// `extra_args` list.
///
/// # Errors
/// Returns [`LlamaError::InvalidExtraArgs`] if a file-bearing flag names a
/// network/device or private app folder.
pub fn check_files(list: &[String]) -> Result<(), LlamaError> {
    files(list).map_err(|message| LlamaError::InvalidExtraArgs { message })
}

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
        if let Some(refusal) = refusal(&found.name) {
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

fn file_value(name: &str, value: &str) -> Result<(), String> {
    let parts = || value.split(',');
    if parts().any(PathPolicy::is_network_path) {
        return Err(format!(
            "llama-server flag '{name}' names a network or device path ('{}'); only files on this computer's drives may be given (Windows would contact the computer it names)",
            first(value, 64)
        ));
    }
    if parts().any(|part| {
        PathPolicy::is_private(Path::new(part)) || PathPolicy::is_private(Path::new(part.trim()))
    }) {
        return Err(format!(
            "llama-server flag '{name}' names a file inside another app's private folder, which the Gateway never reads or writes"
        ));
    }
    Ok(())
}

/// Flags managed exclusively by the Gateway (`GET /admin/llama/flags`).
pub const MANAGED: &[&str] = &[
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
    "--host",
    "--port",
    "--path",
    "--api-prefix",
    "--reuse-port",
    "--api-key",
    "--api-key-file",
    "--ssl-key-file",
    "--ssl-cert-file",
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
    "--models-dir",
    "--models-preset",
    "--models-max",
    "--models-autoload",
    "--no-models-autoload",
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
    "--cors-origins",
    "--cors-headers",
    "--cors-methods",
    "--cors-credentials",
    "--no-cors-credentials",
    "--media-path",
    "--log-file",
    "--log-disable",
    "--slot-save-path",
    "-h",
    "--help",
    "--usage",
    "--version",
    "--list-devices",
    "-cl",
    "--cache-list",
    "--completion-bash",
];

const SLOTS: [&str; 3] = ["-np", "--parallel", "--n-parallel"];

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

pub(crate) fn command_line_length(list: &[String]) -> usize {
    let items: usize = list.iter().map(|item| quoted(item).chars().count()).sum();
    items + list.len().saturating_sub(1)
}

const CONTEXT: [&str; 2] = ["-c", "--ctx-size"];
const LAYERS: [&str; 3] = ["-ngl", "--gpu-layers", "--n-gpu-layers"];
const SPLIT: [&str; 2] = ["-ts", "--tensor-split"];
const BUDGET: [&str; 1] = ["--reasoning-budget"];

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
        if let Some(problem) = budget_problem(budget) {
            return Err(problem);
        }
    }
    Ok(())
}

fn last<'u, 'a>(uses: &'u [Use<'a>], names: &[&str]) -> Option<&'u Use<'a>> {
    uses.iter()
        .rev()
        .find(|one| names.contains(&one.name.as_str()))
}

fn value<'a>(one: &Use<'a>) -> Option<&'a str> {
    one.values.first().copied()
}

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
