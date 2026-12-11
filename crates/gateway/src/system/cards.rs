//! The graphics cards, as the MVP finds them: the model server program's
//! build from the file names beside it (S-12.1), and its own device list,
//! `llama-server --list-devices` (S-12.6), read as S-12.6 to S-12.8 say.
//!
//! The other tools of S-12.2 (`nvidia-smi`, `amd-smi`, llama.cpp's Vulkan
//! library) are not asked in the MVP (PLAN-MVP2.md, "Library, loading and
//! hardware"): the device list is the source the MVP's build already gives.

use crate::llama::place::run_with_limit;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
/// How long the device list may take (S-12.2).
pub(crate) const LIST_LIMIT: Duration = Duration::from_secs(30);

/// How long its output is waited for after it ends.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// One graphics card (S-12.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Card {
    /// Its number: the digits in its device name.
    pub(crate) index: u32,
    /// Its device name, such as `Vulkan0`.
    pub(crate) device: String,
    /// Its maker (S-12.8).
    pub(crate) vendor: &'static str,
    /// Its graphics library (S-12.6).
    pub(crate) backend: &'static str,
    /// Its name.
    pub(crate) name: String,
    /// Its memory, in bytes.
    pub(crate) total_bytes: u64,
    /// Its free memory, in bytes, at most the total.
    pub(crate) free_bytes: u64,
    /// Whether it is built into the processor; null when not known.
    pub(crate) integrated: Option<bool>,
}

/// What a device list gave: the cards, or why it gave none (S-12.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Listed {
    /// The program answered; the cards it listed, possibly none.
    Cards(Vec<Card>),
    /// The program failed: the reason, kept for `gpu_note` (S-12.10).
    Failed(String),
}

/// The build of the model server program at `program`, from the file names
/// in its folder (S-12.1): `cuda`, `rocm`, `vulkan`, `metal`, `sycl`, `cpu`
/// or `unknown`.
pub(crate) fn backend(program: &Path) -> &'static str {
    let Some(entries) = program
        .parent()
        .and_then(|folder| std::fs::read_dir(folder).ok())
    else {
        return backend_without_program();
    };
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect();
    backend_of(names.iter().map(String::as_str), apple_silicon())
}

/// The build when no model server program is found: as for a folder that
/// cannot be read (S-12.1).
pub(crate) const fn backend_without_program() -> &'static str {
    if apple_silicon() { "metal" } else { "unknown" }
}

/// Whether the Gateway runs on Apple Silicon.
const fn apple_silicon() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// S-12.1's rule over lower-cased file `names`; on Apple Silicon a build
/// that is not found otherwise is `metal`.
pub(crate) fn backend_of<'a>(names: impl Iterator<Item = &'a str>, on_apple: bool) -> &'static str {
    let libraries: Vec<&str> = names
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "dll" || extension == "dylib")
                || name.contains(".so")
        })
        .map(|name| name.strip_prefix("lib").unwrap_or(name))
        .collect();
    let starting = |prefix: &str| libraries.iter().any(|name| name.starts_with(prefix));
    if starting("ggml-cuda") {
        "cuda"
    } else if starting("ggml-hip") || starting("ggml-rocm") {
        "rocm"
    } else if starting("ggml-vulkan") {
        "vulkan"
    } else if starting("ggml-metal") || on_apple {
        "metal"
    } else if starting("ggml-sycl") {
        "sycl"
    } else if starting("ggml") {
        "cpu"
    } else {
        "unknown"
    }
}

/// Runs `program --list-devices` with no window and no input, stopped
/// after [`LIST_LIMIT`], and reads its answer (S-12.6).
pub(crate) fn list_devices(program: &Path) -> Listed {
    let mut command = Command::new(program);
    command.arg("--list-devices");
    match run_with_limit(command, LIST_LIMIT, OUTPUT_GRACE) {
        Ok((status, output)) if status.success() => Listed::Cards(parse(&output)),
        Ok((status, output)) => Listed::Failed(failed(&status.to_string(), &output)),
        Err((reason, output)) => Listed::Failed(failed(&reason, &output)),
    }
}

/// The reason a device list failed, with the end of what it printed.
fn failed(how: &str, output: &str) -> String {
    const SHOWN: usize = 300;
    let output = output.trim();
    let start = output
        .char_indices()
        .rev()
        .nth(SHOWN - 1)
        .map_or(0, |(at, _)| at);
    let tail = &output[start..];
    if tail.is_empty() {
        format!("llama-server --list-devices failed ({how})")
    } else {
        format!("llama-server --list-devices failed ({how}): {tail}")
    }
}

/// The cards in a device list's output (standard output and error
/// together): each trimmed line `<device>: <name> (<total> MiB, <free> MiB
/// free)` (S-12.6, S-12.7, S-12.8). Other lines are ignored.
pub(crate) fn parse(output: &str) -> Vec<Card> {
    output
        .lines()
        .filter_map(|line| card(line.trim()))
        .collect()
}

/// The card on one trimmed line, if it is one.
fn card(line: &str) -> Option<Card> {
    let (device, rest) = line.split_once(": ")?;
    if device.is_empty() || device.contains(char::is_whitespace) {
        return None;
    }
    let memory = rest.strip_suffix(" MiB free)")?;
    let open = memory.rfind(" (")?;
    let name = &memory[..open];
    let (total, free) = memory[open + 2..].split_once(" MiB, ")?;
    let total = mib(total)?;
    let free = mib(free)?.min(total);
    let backend = device_backend(device);
    let metal = backend == "metal";
    Some(Card {
        index: if metal { 0 } else { digits(device) },
        device: device.to_owned(),
        vendor: if metal { "apple" } else { vendor(name) },
        backend,
        name: name.to_owned(),
        total_bytes: total,
        free_bytes: free,
        integrated: metal.then_some(true),
    })
}

/// A whole number of MiB, in bytes.
fn mib(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()?.checked_mul(1024 * 1024)
}

/// The number made of the digits in `device` (0 when it has none).
fn digits(device: &str) -> u32 {
    let digits: String = device.chars().filter(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// A device's graphics library, from the start of its name (S-12.6).
fn device_backend(device: &str) -> &'static str {
    if device.starts_with("CUDA") {
        "cuda"
    } else if device.starts_with("ROCm") || device.starts_with("HIP") {
        "rocm"
    } else if device.starts_with("Vulkan") {
        "vulkan"
    } else if device.starts_with("MTL") || device.starts_with("Metal") {
        "metal"
    } else if device.starts_with("SYCL") {
        "sycl"
    } else {
        "unknown"
    }
}

/// A card's maker, from its name (S-12.8).
pub(crate) fn vendor(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if any(&["nvidia", "geforce", "quadro", "tesla", "rtx"]) {
        "nvidia"
    } else if any(&["amd", "radeon", "instinct"]) {
        "amd"
    } else if any(&["intel", "arc(", "iris", "uhd graphics"]) {
        "intel"
    } else if any(&["apple"]) {
        "apple"
    } else {
        "other"
    }
}

#[cfg(test)]
#[path = "cards-tests.rs"]
mod tests;
