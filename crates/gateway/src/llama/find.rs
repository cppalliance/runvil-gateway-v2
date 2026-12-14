//! Where the model server program is looked for (S-13.1).
//!
//! The first of these that applies wins: `[local] llama_server_path`;
//! `RUNVIL_LLAMA_SERVER`; the program's own llama.cpp install, by its record
//! (S-13.2); each folder on `PATH`, in order. A setting or variable that
//! finds nothing is an error, with no fallback.

use self as record;
use gateway_platform::{Hardware, PathPolicy, PlatformError, atomic_save};
use std::ffi::OsStr;
use std::path::Path;
use std::path::PathBuf;
/// The program's name: `llama-server.exe` on Windows, `llama-server`
/// elsewhere.
pub(crate) const PROGRAM: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// The reason local models are unavailable when nothing at all is found.
pub(crate) const NOTHING_FOUND: &str = "could not find llama-server: set [local] llama_server_path in gateway.toml or the RUNVIL_LLAMA_SERVER environment variable";

/// Where the program in use came from (S-13.22's names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// `[local] llama_server_path`.
    ConfigFile,
    /// `RUNVIL_LLAMA_SERVER`.
    Env,
    /// The program's own llama.cpp install.
    Own,
    /// A folder on `PATH`.
    Path,
}

/// What the look found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    /// The program, and where it came from.
    Program(PathBuf, Source),
    /// The setting or the variable names nothing usable: the reason.
    Error(String),
    /// Nothing at all.
    Nothing,
}

impl Found {
    /// Why local models are unavailable, when they are.
    pub(crate) fn reason(&self) -> Option<&str> {
        match self {
            Self::Program(..) => None,
            Self::Error(reason) => Some(reason),
            Self::Nothing => Some(NOTHING_FOUND),
        }
    }
}

/// What the look reads.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Lookup<'a> {
    /// `[local] llama_server_path`.
    pub(crate) setting: Option<&'a Path>,
    /// `RUNVIL_LLAMA_SERVER`; empty counts as not set.
    pub(crate) variable: Option<&'a OsStr>,
    /// The program's own llama.cpp folder.
    pub(crate) own_dir: &'a Path,
    /// `PATH`.
    pub(crate) path: Option<&'a OsStr>,
}

/// Whether `place` may be looked at on disk: not another computer or a
/// device (S-2.18, a mapped network drive included) and not a drive letter
/// with no device now (a network drive not connected, which looking at
/// would reconnect). Such a place is simply not there.
fn may_look(place: &Path) -> bool {
    !PathPolicy::is_network_path(&place.to_string_lossy()) && !PathPolicy::without_device(place)
}

/// Looks for the program as S-13.1 says.
pub(crate) fn find(lookup: &Lookup<'_>) -> Found {
    if let Some(setting) = lookup.setting {
        return if may_look(setting) && setting.is_file() {
            Found::Program(setting.to_path_buf(), Source::ConfigFile)
        } else {
            Found::Error(format!(
                "local.llama_server_path is set to {} but no file is there",
                setting.display()
            ))
        };
    }
    if let Some(variable) = lookup.variable.filter(|value| !value.is_empty()) {
        return from_variable(Path::new(variable));
    }
    if let Some(program) = record::read(lookup.own_dir)
        .and_then(|record| record.program_in(lookup.own_dir))
        .filter(|program| program.is_file())
    {
        return Found::Program(program, Source::Own);
    }
    lookup
        .path
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|folder| !folder.as_os_str().is_empty() && may_look(folder))
        .map(|folder| folder.join(PROGRAM))
        .find(|program| program.is_file())
        .map_or(Found::Nothing, |program| {
            Found::Program(program, Source::Path)
        })
}

/// `RUNVIL_LLAMA_SERVER`: a file, or a folder searched in `<dir>/`,
/// `<dir>/build/bin/` and `<dir>/build/bin/Release/`.
fn from_variable(named: &Path) -> Found {
    if PathPolicy::is_network_path(&named.to_string_lossy()) {
        return Found::Error(PathPolicy::network_path_problem(
            "RUNVIL_LLAMA_SERVER",
            named,
        ));
    }
    if !may_look(named) {
        return Found::Error(format!(
            "RUNVIL_LLAMA_SERVER is set to {} but no llama-server is there",
            named.display()
        ));
    }
    if named.is_file() {
        return Found::Program(named.to_path_buf(), Source::Env);
    }
    let bin = named.join("build").join("bin");
    [named.to_path_buf(), bin.clone(), bin.join("Release")]
        .into_iter()
        .map(|folder| folder.join(PROGRAM))
        .find(|program| program.is_file())
        .map_or_else(
            || {
                Found::Error(format!(
                    "RUNVIL_LLAMA_SERVER is set to {} but no llama-server is there",
                    named.display()
                ))
            },
            |program| Found::Program(program, Source::Env),
        )
}

/// The value that asks for the automatic choice.
pub(crate) const AUTO: &str = "auto";

/// The operating system and processor, as Rust names them
/// (`std::env::consts::OS` and `ARCH`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platform {
    /// `windows`, `linux`, `macos`, ...
    pub(crate) os: &'static str,
    /// `x86_64`, `aarch64`, ...
    pub(crate) arch: &'static str,
}

impl Platform {
    /// This computer.
    pub(crate) const fn this() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    /// Whether this is a Mac.
    fn macos(self) -> bool {
        self.os == "macos"
    }

    /// Whether this is a Mac with Apple Silicon.
    fn apple_silicon(self) -> bool {
        self.macos() && self.arch == "aarch64"
    }
}

/// A backend, and whether it was chosen automatically (which lets the
/// build pick step down, S-13.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choice {
    /// `cpu`, `cuda`, `rocm`, `vulkan` or `metal`.
    pub(crate) backend: &'static str,
    /// Whether it is the automatic choice.
    pub(crate) automatic: bool,
}

/// The backend (S-13.6): `asked` (`--backend`, the routes' `backend`),
/// else `remembered` (the record's `backend_choice`, S-13.19), else
/// automatic; `auto` asks for the automatic choice.
pub(crate) fn choose(
    asked: Option<&str>,
    remembered: Option<&str>,
    hardware: &Hardware,
    platform: Platform,
) -> Result<Choice, String> {
    if let Some(asked) = asked {
        if asked == AUTO {
            return Ok(automatic(hardware, platform));
        }
        let backend = known(asked).ok_or_else(|| unknown(asked))?;
        return named(backend, hardware, platform);
    }
    match remembered {
        None | Some(AUTO) => Ok(automatic(hardware, platform)),
        Some(remembered) => {
            let backend = known(remembered).ok_or_else(|| unsupported(remembered))?;
            named(backend, hardware, platform)
        }
    }
}

/// S-13.19's refusal of a remembered choice that is none of the five.
pub(crate) fn unsupported(remembered: &str) -> String {
    format!(
        "this install records an unsupported llama.cpp backend choice (\"{remembered}\"); install with --backend to replace it"
    )
}

/// `value` checked as a backend someone may ask for (`--backend`, S-1.6):
/// `auto` or one of the five, exact text; else S-13.6's refusal.
pub(crate) fn check_name(value: &str) -> Result<String, String> {
    if value == AUTO || known(value).is_some() {
        Ok(value.to_owned())
    } else {
        Err(unknown(value))
    }
}

/// S-13.6's refusal of a backend name that is none of the six.
fn unknown(value: &str) -> String {
    format!(
        "unknown llama.cpp backend \"{value}\"; choose one of auto, cpu, cuda, rocm, vulkan, metal"
    )
}

/// `value` as one of the five backends, if it is one.
fn known(value: &str) -> Option<&'static str> {
    BACKENDS.into_iter().find(|backend| *backend == value)
}

/// A backend named by someone: checked against the hardware; on Apple
/// Silicon `cpu` means `metal`.
fn named(backend: &'static str, hardware: &Hardware, platform: Platform) -> Result<Choice, String> {
    match backend {
        "cuda" if hardware.nvidia_generations.is_empty() => {
            Err("a CUDA build needs an NVIDIA card that nvidia-smi can see".to_owned())
        }
        // Without the driver's CUDA version no CUDA build can be picked
        // (S-13.7); saying so is clearer than "no cuda build is published"
        // (OVERNIGHT-DECISIONS.md 179).
        "cuda" if hardware.cuda_version.is_none() => Err(
            "a CUDA build needs the CUDA version of the NVIDIA driver, and nvidia-smi did not report one"
                .to_owned(),
        ),
        "rocm" if hardware.amd_targets.is_empty() => Err(
            "a ROCm build needs an AMD card that ROCm's tools (rocminfo or hipinfo) can see"
                .to_owned(),
        ),
        "cpu" if platform.apple_silicon() => Ok(Choice {
            backend: "metal",
            automatic: false,
        }),
        _ => Ok(Choice {
            backend,
            automatic: false,
        }),
    }
}

/// The automatic choice: macOS `metal`; any NVIDIA card `cuda`; AMD with a
/// target ROCm's tools see `rocm`; Intel or AMD `vulkan`; otherwise `cpu`.
pub(crate) fn automatic(hardware: &Hardware, platform: Platform) -> Choice {
    let backend = if platform.macos() {
        "metal"
    } else if !hardware.nvidia_generations.is_empty() {
        "cuda"
    } else if hardware.amd && !hardware.amd_targets.is_empty() {
        "rocm"
    } else if hardware.intel || hardware.amd {
        "vulkan"
    } else {
        "cpu"
    };
    Choice {
        backend,
        automatic: true,
    }
}

use crate::llama::github::Release;
use gateway_platform::GitHubAsset as Asset;
/// Where a version goes in a `<system>` part.
const VERSION: &str = "{v}";

/// The steps an automatic choice goes down, in order (S-13.7).
const STEPS_DOWN: [&str; 2] = ["vulkan", "cpu"];

/// The build file picked, and NVIDIA's libraries file with a CUDA build.
#[derive(Debug, Clone)]
pub(crate) struct Picked<'a> {
    /// The backend of the build picked (after any step down).
    pub(crate) backend: &'static str,
    /// The build file.
    pub(crate) build: &'a Asset,
    /// NVIDIA's libraries file, for a CUDA build (S-13.17).
    pub(crate) runtime: Option<&'a Asset>,
    /// Why an automatic choice stepped down, for the log; `None` when it
    /// did not.
    pub(crate) step_down: Option<String>,
}

/// The `<system>` part of a build file's name for `backend` on `platform`
/// (S-13.7's table), with `{v}` where the CUDA or ROCm version goes; `None`
/// when llama.cpp publishes no such build.
pub(crate) fn system_part(platform: Platform, backend: &str) -> Option<&'static str> {
    Some(match (platform.os, platform.arch, backend) {
        ("windows", "x86_64", "cpu") => "win-cpu-x64",
        ("windows", "x86_64", "vulkan") => "win-vulkan-x64",
        ("windows", "x86_64", "cuda") => "win-cuda-{v}-x64",
        ("windows", "x86_64", "rocm") => "win-rocm-{v}-x64",
        ("windows", "aarch64", "cpu") => "win-cpu-arm64",
        ("windows", "aarch64", "vulkan") => "win-vulkan-arm64",
        ("windows", "aarch64", "cuda") => "win-cuda-{v}-arm64",
        ("linux", "x86_64", "cpu") => "ubuntu-x64",
        ("linux", "x86_64", "vulkan") => "ubuntu-vulkan-x64",
        ("linux", "x86_64", "cuda") => "ubuntu-cuda-{v}-x64",
        ("linux", "x86_64", "rocm") => "ubuntu-rocm-{v}-x64",
        ("linux", "aarch64", "cpu") => "ubuntu-arm64",
        ("linux", "aarch64", "vulkan") => "ubuntu-vulkan-arm64",
        ("linux", "aarch64", "cuda") => "ubuntu-cuda-{v}-arm64",
        ("macos", "aarch64", "cpu" | "metal") => "macos-arm64",
        ("macos", "x86_64", "cpu" | "metal") => "macos-x64",
        _ => return None,
    })
}

/// The build of `release` for `choice` (S-13.7): the backend's own, else,
/// for an automatic choice, the steps below it: `vulkan`, then `cpu`.
pub(crate) fn pick<'a>(
    release: &'a Release,
    choice: Choice,
    hardware: &Hardware,
    platform: Platform,
) -> Result<Picked<'a>, String> {
    // An automatic choice only ever steps down (OVERNIGHT-DECISIONS.md
    // 179): only the steps below the backend chosen are tried.
    let mut order = vec![choice.backend];
    if choice.automatic {
        let below = STEPS_DOWN
            .iter()
            .position(|step| *step == choice.backend)
            .map_or(0, |at| at + 1);
        order.extend(STEPS_DOWN.iter().skip(below));
    }
    for (index, backend) in order.iter().enumerate() {
        if let Some(mut picked) = pick_backend(release, backend, hardware, platform) {
            if let Some(missing) = order.get(..index).filter(|missing| !missing.is_empty()) {
                picked.step_down = Some(step_down_text(
                    missing,
                    backend,
                    platform,
                    &release.tag_name,
                ));
            }
            return Ok(picked);
        }
    }
    Err(no_build(choice.backend, platform, &release.tag_name))
}

/// Why an automatic choice stepped down to `backend`: the `missing` builds
/// (OVERNIGHT-DECISIONS.md 179).
fn step_down_text(missing: &[&str], backend: &str, platform: Platform, tag: &str) -> String {
    format!(
        "{}; using the {backend} build instead",
        no_build(&missing.join(" or "), platform, tag)
    )
}

/// S-13.7's error for a backend with no build.
pub(crate) fn no_build(backend: &str, platform: Platform, tag: &str) -> String {
    format!(
        "no {backend} build of llama.cpp is published for this computer ({} {}) in release {tag}",
        platform.os, platform.arch
    )
}

/// The build of `release` for exactly `backend`, if it has one.
fn pick_backend<'a>(
    release: &'a Release,
    backend: &'static str,
    hardware: &Hardware,
    platform: Platform,
) -> Option<Picked<'a>> {
    let part = system_part(platform, backend)?;
    let tag = &release.tag_name;
    let Some((before, after)) = part.split_once(VERSION) else {
        let build = build_file(release, part)?;
        return Some(Picked {
            backend,
            build,
            runtime: None,
            step_down: None,
        });
    };
    let start = format!("llama-{tag}-bin-{before}");
    let driver_major = hardware.cuda_version.map(|(major, _)| major);
    let mut best: Option<(Vec<u32>, Picked<'a>)> = None;
    for asset in &release.assets {
        let Some(version) = archive_stem(&asset.name)
            .and_then(|stem| stem.strip_prefix(&start))
            .and_then(|rest| rest.strip_suffix(after))
        else {
            continue;
        };
        let Some(numbers) = version_numbers(version) else {
            continue;
        };
        let runtime = if backend == "cuda" {
            // The driver's major number caps the version (S-13.7), and a
            // build without its libraries counts as not published
            // (S-13.17).
            if driver_major.is_none_or(|major| numbers.first().is_none_or(|first| *first > major)) {
                continue;
            }
            let system = format!("{before}{version}{after}");
            let Some(runtime) = runtime_file(release, &system, platform) else {
                continue;
            };
            Some(runtime)
        } else {
            None
        };
        if best.as_ref().is_none_or(|(highest, _)| numbers > *highest) {
            let picked = Picked {
                backend,
                build: asset,
                runtime,
                step_down: None,
            };
            best = Some((numbers, picked));
        }
    }
    best.map(|(_, picked)| picked)
}

/// `name` without its `.zip` or `.tar.gz`, if it has one.
fn archive_stem(name: &str) -> Option<&str> {
    name.strip_suffix(".zip")
        .or_else(|| name.strip_suffix(".tar.gz"))
}

/// The numbers of a version such as `12.4`; `None` when it is not one.
fn version_numbers(version: &str) -> Option<Vec<u32>> {
    version
        .split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        })
        .collect()
}

/// The build file `llama-<tag>-bin-<system>.zip` (or `.tar.gz`).
fn build_file<'a>(release: &'a Release, system: &str) -> Option<&'a Asset> {
    let stem = format!("llama-{}-bin-{system}", release.tag_name);
    release
        .assets
        .iter()
        .find(|asset| archive_stem(&asset.name) == Some(stem.as_str()))
}

/// NVIDIA's libraries file for the CUDA build `system` (S-13.17):
/// `cudart-llama-bin-<system>.zip` on Windows,
/// `cudart-llama-<tag>-bin-<system>.tar.gz` elsewhere.
fn runtime_file<'a>(release: &'a Release, system: &str, platform: Platform) -> Option<&'a Asset> {
    let name = if platform.os == "windows" {
        format!("cudart-llama-bin-{system}.zip")
    } else {
        format!("cudart-llama-{}-bin-{system}.tar.gz", release.tag_name)
    };
    release.assets.iter().find(|asset| asset.name == name)
}

use serde::Deserialize;
use serde::Serialize;
use std::fs;
use std::io;
use std::path::Component;
use std::time::SystemTime;
/// The record's file name, inside the install folder.
pub(crate) const RECORD_FILE: &str = "runvil-llama.json";

/// What an install records about itself (S-13.2), in the spec's order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// The release, such as `b12503`.
    pub(crate) tag: String,
    /// `cpu`, `cuda`, `rocm`, `vulkan` or `metal`.
    pub(crate) backend: String,
    /// The build file's name.
    pub(crate) asset: String,
    /// The build file's SHA-256, lower-case hex.
    pub(crate) sha256: String,
    /// The build file's size.
    pub(crate) size_bytes: u64,
    /// The program's path relative to the folder, with `/`.
    pub(crate) binary: String,
    /// When it was installed, UTC, `YYYY-MM-DDTHH:MM:SSZ`.
    pub(crate) installed_at: String,
    /// The backend asked for, or `auto` (S-13.19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) backend_choice: Option<String>,
    /// Set when the remembered choice had no build (S-13.19).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) backend_choice_unavailable: bool,
    /// NVIDIA's libraries file installed with a CUDA build (S-13.17).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) runtime_asset: Option<String>,
    /// That file's SHA-256, lower-case hex (S-13.17).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) runtime_sha256: Option<String>,
}

impl Record {
    /// The program the record names inside `folder`, if it stays inside
    /// it: a `binary` with `..`, a drive or a root part names nothing.
    pub(crate) fn program_in(&self, folder: &Path) -> Option<PathBuf> {
        let relative = Path::new(&self.binary);
        let inside = !self.binary.is_empty()
            && relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        inside.then(|| folder.join(relative))
    }
}

/// The backends of llama.cpp's official builds a record may name (S-13.2).
pub(crate) const BACKENDS: [&str; 5] = ["cpu", "cuda", "rocm", "vulkan", "metal"];

/// The record in `folder`; `None` when it is missing or cannot be read,
/// so the folder does not count as an install (S-13.2), and when it names
/// a backend that is none of [`BACKENDS`] (the existing Gateway's
/// `cuda-blackwell` build, never used, S-13.21), so the folder counts as
/// someone else's (the owner's answer of 2026-11-21,
/// OVERNIGHT-DECISIONS.md 97).
pub(crate) fn read(folder: &Path) -> Option<Record> {
    let bytes = fs::read(folder.join(RECORD_FILE)).ok()?;
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    BACKENDS
        .contains(&record.backend.as_str())
        .then_some(record)
}

/// Writes `record` in `folder` through a new file and a rename
/// ([`gateway_platform::atomic_save`]), so a stop half-way never leaves half a
/// record.
pub(crate) fn write(folder: &Path, record: &Record) -> io::Result<()> {
    let text = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    atomic_save(&folder.join(RECORD_FILE), &text).map_err(PlatformError::into_io)
}

/// `when` as UTC `YYYY-MM-DDTHH:MM:SSZ`.
pub(crate) fn utc_seconds(when: SystemTime) -> Result<String, String> {
    let seconds = when
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let seconds = i64::try_from(seconds).map_err(|error| error.to_string())?;
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .map_err(|error| error.to_string())?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|error| error.to_string())
}

/// `relative` written with `/` between its parts, as the record keeps it.
pub(crate) fn with_slashes(relative: &Path) -> String {
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
#[path = "find-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "find-choose-tests.rs"]
mod choose_tests;

#[cfg(test)]
#[path = "find-pick-tests.rs"]
mod pick_tests;
