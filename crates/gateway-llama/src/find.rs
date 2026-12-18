//! `llama-server` binary discovery, backend selection,
//! asset picking, and validated `runvil-llama.json` install records.

use crate::error::LlamaError;
use crate::github::Release;
use gateway_platform::{GitHubAsset as Asset, Hardware, PathPolicy, PlatformError, atomic_save};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

pub(crate) const PROGRAM: &str = if cfg!(windows) {
    "llama-server.exe"
} else {
    "llama-server"
};

/// Message reported when no `llama-server` binary is found anywhere.
pub const NOTHING_FOUND: &str = "could not find llama-server: set [local] llama_server_path in gateway.toml or the RUNVIL_LLAMA_SERVER environment variable";

/// Sentinel value requesting automatic hardware-based backend selection.
pub const AUTO: &str = "auto";

/// Supported official `llama.cpp` build backend names.
pub const BACKENDS: [&str; 5] = ["cpu", "cuda", "rocm", "vulkan", "metal"];

pub(crate) const RECORD_FILE: &str = "runvil-llama.json";

/// Typed `llama.cpp` build backend recorded in `runvil-llama.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// CPU-only build.
    Cpu,
    /// NVIDIA CUDA build.
    Cuda,
    /// AMD ROCm/HIP build.
    Rocm,
    /// Vulkan GPU build.
    Vulkan,
    /// Apple Metal build.
    Metal,
}

impl Backend {
    /// Parses one of the five supported lower-case backend identifiers.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "cpu" => Some(Self::Cpu),
            "cuda" => Some(Self::Cuda),
            "rocm" => Some(Self::Rocm),
            "vulkan" => Some(Self::Vulkan),
            "metal" => Some(Self::Metal),
            _ => None,
        }
    }

    /// Lower-case wire/record identifier (`"cpu"`, `"cuda"`, `"rocm"`,
    /// `"vulkan"`, or `"metal"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Rocm => "rocm",
            Self::Vulkan => "vulkan",
            Self::Metal => "metal",
        }
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Origin from which the active `llama-server` executable was resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `[local] llama_server_path` in `gateway.toml`.
    ConfigFile,
    /// `RUNVIL_LLAMA_SERVER` environment variable.
    Env,
    /// Gateway-managed `llama.cpp` installation folder.
    Own,
    /// System `PATH`.
    Path,
}

impl Source {
    /// Wire identifier reported by `/admin/llama/backend` and `/admin/llama/update`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ConfigFile => "config_file",
            Self::Env => "env",
            Self::Own => "own",
            Self::Path => "path",
        }
    }
}

/// Outcome of searching for `llama-server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// Usable binary path and its resolution source.
    Program(PathBuf, Source),
    /// Explicit `[local] llama_server_path` or `RUNVIL_LLAMA_SERVER` failed.
    Error(String),
    /// No binary found anywhere.
    Nothing,
}

impl Found {
    /// Plain-language reason local models are unavailable, if not [`Self::Program`].
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Program(..) => None,
            Self::Error(reason) => Some(reason),
            Self::Nothing => Some(NOTHING_FOUND),
        }
    }
}

/// Inputs inspected when locating `llama-server`.
#[derive(Debug, Clone, Copy)]
pub struct Lookup<'a> {
    /// `[local] llama_server_path`.
    pub setting: Option<&'a Path>,
    /// `RUNVIL_LLAMA_SERVER` (`None` or empty when unset).
    pub variable: Option<&'a OsStr>,
    /// Gateway-managed `llama.cpp` install directory.
    pub own_dir: &'a Path,
    /// `PATH`.
    pub path: Option<&'a OsStr>,
}

fn may_look(place: &Path) -> bool {
    !PathPolicy::is_network_path(&place.to_string_lossy()) && !PathPolicy::without_device(place)
}

/// Resolves the `llama-server` binary according to `S-13.1` precedence.
#[must_use]
pub fn find(lookup: &Lookup<'_>) -> Found {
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
    if let Some(program) = read(lookup.own_dir)
        .map(|record| record.program_in(lookup.own_dir))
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

/// Host operating system and CPU architecture pair used when matching official
/// `llama.cpp` release asset names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Target OS (`"windows"`, `"linux"`, `"macos"`, etc.).
    pub os: &'static str,
    /// Target architecture (`"x86_64"`, `"aarch64"`, etc.).
    pub arch: &'static str,
}

impl Platform {
    /// Host platform (`std::env::consts::OS`, `std::env::consts::ARCH`).
    #[must_use]
    pub const fn this() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    fn macos(self) -> bool {
        self.os == "macos"
    }

    fn apple_silicon(self) -> bool {
        self.macos() && self.arch == "aarch64"
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) backend: Backend,
    pub(crate) automatic: bool,
}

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
        let backend = Backend::parse(asked).ok_or_else(|| unknown(asked))?;
        return named(backend, hardware, platform);
    }
    match remembered {
        None | Some(AUTO) => Ok(automatic(hardware, platform)),
        Some(remembered) => {
            let backend = Backend::parse(remembered).ok_or_else(|| unsupported(remembered))?;
            named(backend, hardware, platform)
        }
    }
}

pub(crate) fn unsupported(remembered: &str) -> String {
    format!(
        "this install records an unsupported llama.cpp backend choice (\"{remembered}\"); install with --backend to replace it"
    )
}

/// Validates a `--backend` CLI or route argument (`auto` or one of the five
/// [`BACKENDS`]).
///
/// # Errors
/// Returns [`LlamaError::Install`] if `value` is not recognized.
pub fn check_name(value: &str) -> Result<String, LlamaError> {
    if value == AUTO || Backend::parse(value).is_some() {
        Ok(value.to_owned())
    } else {
        Err(LlamaError::Install {
            message: unknown(value),
        })
    }
}

fn unknown(value: &str) -> String {
    format!(
        "unknown llama.cpp backend \"{value}\"; choose one of auto, cpu, cuda, rocm, vulkan, metal"
    )
}

fn named(backend: Backend, hardware: &Hardware, platform: Platform) -> Result<Choice, String> {
    match backend {
        Backend::Cuda if hardware.nvidia_generations.is_empty() => {
            Err("a CUDA build needs an NVIDIA card that nvidia-smi can see".to_owned())
        }
        Backend::Cuda if hardware.cuda_version.is_none() => Err(
            "a CUDA build needs the CUDA version of the NVIDIA driver, and nvidia-smi did not report one"
                .to_owned(),
        ),
        Backend::Rocm if hardware.amd_targets.is_empty() => Err(
            "a ROCm build needs an AMD card that ROCm's tools (rocminfo or hipinfo) can see"
                .to_owned(),
        ),
        Backend::Cpu if platform.apple_silicon() => Ok(Choice {
            backend: Backend::Metal,
            automatic: false,
        }),
        _ => Ok(Choice {
            backend,
            automatic: false,
        }),
    }
}

pub(crate) fn automatic(hardware: &Hardware, platform: Platform) -> Choice {
    let backend = if platform.macos() {
        Backend::Metal
    } else if !hardware.nvidia_generations.is_empty() {
        Backend::Cuda
    } else if hardware.amd && !hardware.amd_targets.is_empty() {
        Backend::Rocm
    } else if hardware.intel || hardware.amd {
        Backend::Vulkan
    } else {
        Backend::Cpu
    };
    Choice {
        backend,
        automatic: true,
    }
}

/// Automatic backend selection for `hardware` on `platform`.
#[must_use]
pub fn automatic_backend(hardware: &Hardware, platform: Platform) -> Backend {
    automatic(hardware, platform).backend
}

/// Backend of the asset that `"auto"` resolves to in `release`, if any.
#[must_use]
pub fn automatic_release_backend(
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
) -> Option<Backend> {
    pick(release, automatic(hardware, platform), hardware, platform)
        .ok()
        .map(|picked| picked.backend)
}

const VERSION: &str = "{v}";
const STEPS_DOWN: [Backend; 2] = [Backend::Vulkan, Backend::Cpu];

#[derive(Debug, Clone)]
pub(crate) struct Picked<'a> {
    pub(crate) backend: Backend,
    pub(crate) build: &'a Asset,
    pub(crate) runtime: Option<&'a Asset>,
    pub(crate) step_down: Option<String>,
}

pub(crate) fn system_part(platform: Platform, backend: Backend) -> Option<&'static str> {
    Some(match (platform.os, platform.arch, backend) {
        ("windows", "x86_64", Backend::Cpu) => "win-cpu-x64",
        ("windows", "x86_64", Backend::Vulkan) => "win-vulkan-x64",
        ("windows", "x86_64", Backend::Cuda) => "win-cuda-{v}-x64",
        ("windows", "x86_64", Backend::Rocm) => "win-rocm-{v}-x64",
        ("windows", "aarch64", Backend::Cpu) => "win-cpu-arm64",
        ("windows", "aarch64", Backend::Vulkan) => "win-vulkan-arm64",
        ("windows", "aarch64", Backend::Cuda) => "win-cuda-{v}-arm64",
        ("linux", "x86_64", Backend::Cpu) => "ubuntu-x64",
        ("linux", "x86_64", Backend::Vulkan) => "ubuntu-vulkan-x64",
        ("linux", "x86_64", Backend::Cuda) => "ubuntu-cuda-{v}-x64",
        ("linux", "x86_64", Backend::Rocm) => "ubuntu-rocm-{v}-x64",
        ("linux", "aarch64", Backend::Cpu) => "ubuntu-arm64",
        ("linux", "aarch64", Backend::Vulkan) => "ubuntu-vulkan-arm64",
        ("linux", "aarch64", Backend::Cuda) => "ubuntu-cuda-{v}-arm64",
        ("macos", "aarch64", Backend::Cpu | Backend::Metal) => "macos-arm64",
        ("macos", "x86_64", Backend::Cpu | Backend::Metal) => "macos-x64",
        _ => return None,
    })
}

pub(crate) fn pick<'a>(
    release: &'a Release,
    choice: Choice,
    hardware: &Hardware,
    platform: Platform,
) -> Result<Picked<'a>, String> {
    let mut order = vec![choice.backend];
    if choice.automatic {
        let below = STEPS_DOWN
            .iter()
            .position(|step| *step == choice.backend)
            .map_or(0, |at| at + 1);
        order.extend(STEPS_DOWN.iter().skip(below));
    }
    for (index, &backend) in order.iter().enumerate() {
        if let Some(mut picked) = pick_backend(release, backend, hardware, platform) {
            if let Some(missing) = order.get(..index).filter(|missing| !missing.is_empty()) {
                let names: Vec<&str> = missing.iter().map(|b| b.as_str()).collect();
                picked.step_down = Some(step_down_text(
                    &names,
                    backend.as_str(),
                    platform,
                    &release.tag_name,
                ));
            }
            return Ok(picked);
        }
    }
    Err(no_build(
        choice.backend.as_str(),
        platform,
        &release.tag_name,
    ))
}

fn step_down_text(missing: &[&str], backend: &str, platform: Platform, tag: &str) -> String {
    format!(
        "{}; using the {backend} build instead",
        no_build(&missing.join(" or "), platform, tag)
    )
}

pub(crate) fn no_build(backend: &str, platform: Platform, tag: &str) -> String {
    format!(
        "no {backend} build of llama.cpp is published for this computer ({} {}) in release {tag}",
        platform.os, platform.arch
    )
}

fn pick_backend<'a>(
    release: &'a Release,
    backend: Backend,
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
        let runtime = if backend == Backend::Cuda {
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

/// The asset name `name` without its archive ending (`.zip`, `.tar.gz`, or
/// `.tgz`, matched without regard to case).
pub(crate) fn archive_stem(name: &str) -> Option<&str> {
    let bytes = name.as_bytes();
    let strip = |suffix: &str| -> Option<&str> {
        let start = bytes.len().checked_sub(suffix.len())?;
        bytes
            .get(start..)
            .filter(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
            .and_then(|_| name.get(..start))
    };
    strip(".zip")
        .or_else(|| strip(".tar.gz"))
        .or_else(|| strip(".tgz"))
}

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

fn build_file<'a>(release: &'a Release, system: &str) -> Option<&'a Asset> {
    let stem = format!("llama-{}-bin-{system}", release.tag_name);
    release
        .assets
        .iter()
        .find(|asset| archive_stem(&asset.name) == Some(stem.as_str()))
}

fn runtime_file<'a>(release: &'a Release, system: &str, platform: Platform) -> Option<&'a Asset> {
    let name = if platform.os == "windows" {
        format!("cudart-llama-bin-{system}.zip")
    } else {
        format!("cudart-llama-{}-bin-{system}.tar.gz", release.tag_name)
    };
    release.assets.iter().find(|asset| asset.name == name)
}

fn is_normal_relative_binary(binary: &str) -> bool {
    !binary.is_empty()
        && !binary.contains(['\\', ':'])
        && Path::new(binary)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

#[derive(Deserialize)]
struct RawRecord {
    tag: String,
    backend: Backend,
    asset: String,
    sha256: String,
    size_bytes: u64,
    binary: String,
    installed_at: String,
    #[serde(default)]
    backend_choice: Option<String>,
    #[serde(default)]
    backend_choice_unavailable: bool,
    #[serde(default)]
    runtime_asset: Option<String>,
    #[serde(default)]
    runtime_sha256: Option<String>,
}

impl TryFrom<RawRecord> for Record {
    type Error = &'static str;

    fn try_from(raw: RawRecord) -> Result<Self, Self::Error> {
        Self::new_checked(RecordFields {
            tag: raw.tag,
            backend: raw.backend,
            asset: raw.asset,
            sha256: raw.sha256,
            size_bytes: raw.size_bytes,
            binary: raw.binary,
            installed_at: raw.installed_at,
            backend_choice: raw.backend_choice,
            backend_choice_unavailable: raw.backend_choice_unavailable,
            runtime_asset: raw.runtime_asset,
            runtime_sha256: raw.runtime_sha256,
        })
        .ok_or("binary must be a relative `/`-delimited path of normal components")
    }
}

/// Validated `runvil-llama.json` installation metadata, enforcing a
/// typed [`Backend`] allowlist and a safe relative `binary` path (`..`, drive,
/// and root prefixes cannot be constructed or read).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawRecord")]
pub struct Record {
    /// Release tag, such as `b12503`.
    pub tag: String,
    /// Installed build backend.
    pub backend: Backend,
    /// Archive asset filename.
    pub asset: String,
    /// Archive SHA-256 hex digest.
    pub sha256: String,
    /// Archive size in bytes.
    pub size_bytes: u64,
    binary: String,
    /// UTC installation timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
    pub installed_at: String,
    /// Remembered backend preference (`auto` or backend name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_choice: Option<String>,
    /// Set when the remembered backend choice had no build in this release.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backend_choice_unavailable: bool,
    /// Companion CUDA runtime archive filename, if installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_asset: Option<String>,
    /// Companion CUDA runtime SHA-256 hex digest, if installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_sha256: Option<String>,
}

/// Parameters for constructing a validated [`Record`].
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct RecordFields {
    pub tag: String,
    pub backend: Backend,
    pub asset: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub binary: String,
    pub installed_at: String,
    pub backend_choice: Option<String>,
    pub backend_choice_unavailable: bool,
    pub runtime_asset: Option<String>,
    pub runtime_sha256: Option<String>,
}

#[cfg(not(any(test, feature = "test-support")))]
#[derive(Debug, Clone)]
pub(crate) struct RecordFields {
    pub(crate) tag: String,
    pub(crate) backend: Backend,
    pub(crate) asset: String,
    pub(crate) sha256: String,
    pub(crate) size_bytes: u64,
    pub(crate) binary: String,
    pub(crate) installed_at: String,
    pub(crate) backend_choice: Option<String>,
    pub(crate) backend_choice_unavailable: bool,
    pub(crate) runtime_asset: Option<String>,
    pub(crate) runtime_sha256: Option<String>,
}

impl Record {
    pub(crate) fn new_checked(fields: RecordFields) -> Option<Self> {
        if !is_normal_relative_binary(&fields.binary) {
            return None;
        }
        Some(Self {
            tag: fields.tag,
            backend: fields.backend,
            asset: fields.asset,
            sha256: fields.sha256,
            size_bytes: fields.size_bytes,
            binary: fields.binary,
            installed_at: fields.installed_at,
            backend_choice: fields.backend_choice,
            backend_choice_unavailable: fields.backend_choice_unavailable,
            runtime_asset: fields.runtime_asset,
            runtime_sha256: fields.runtime_sha256,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn new(fields: RecordFields) -> Option<Self> {
        Self::new_checked(fields)
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub(crate) fn new(fields: RecordFields) -> Option<Self> {
        Self::new_checked(fields)
    }

    /// Validated relative path to `llama-server` inside the install folder.
    #[must_use]
    pub fn binary(&self) -> &str {
        &self.binary
    }

    pub(crate) fn program_in(&self, folder: &Path) -> PathBuf {
        folder.join(&self.binary)
    }
}

/// Reads and validates `<folder>/runvil-llama.json`, returning `None` if
/// missing, malformed, naming an unknown backend, or containing a non-relative
/// `binary` path (`..`, drive, or root).
#[must_use]
pub fn read(folder: &Path) -> Option<Record> {
    let bytes = fs::read(folder.join(RECORD_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Atomically writes `<folder>/runvil-llama.json`.
///
/// # Errors
/// Returns an [`io::Error`] if serialization or atomic replacement fails.
pub fn write(folder: &Path, record: &Record) -> io::Result<()> {
    let text = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    atomic_save(&folder.join(RECORD_FILE), &text).map_err(PlatformError::into_io)
}

/// Formats `when` as UTC RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`).
///
/// # Errors
/// Returns [`LlamaError::Install`] if `when` precedes the Unix epoch or lies
/// outside RFC 3339 range.
pub fn utc_seconds(when: SystemTime) -> Result<String, LlamaError> {
    let fail = |reason: String| LlamaError::Install { message: reason };
    let seconds = when
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|error| fail(error.to_string()))?
        .as_secs();
    let seconds = i64::try_from(seconds).map_err(|error| fail(error.to_string()))?;
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .map_err(|error| fail(error.to_string()))?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|error| fail(error.to_string()))
}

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
