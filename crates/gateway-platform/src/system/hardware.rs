//! A look at this computer's graphics hardware before a llama.cpp build is
//! chosen (S-13.5), once per run and then kept. Feature 13 reuses it.
//!
//! - `nvidia-smi` (found as S-12.3 says, `nvidia`) gives each NVIDIA
//!   card's generation and, when there is one, the driver's CUDA version.
//! - On Windows, the names of the display adapters Windows reports
//!   (`EnumDisplayDevicesW`, read-only; OVERNIGHT-DECISIONS.md 167); on
//!   Linux, each `/sys/class/drm/*/device/vendor`. A name containing
//!   `intel` means Intel; `amd` or `radeon` AMD (letter case ignored).
//! - For AMD, `hipinfo` (on `PATH`, Windows) or `rocminfo` (on `PATH`, else
//!   `/opt/rocm/bin/rocminfo`): every `gfx...` word it prints is a target.
//!
//! Every tool runs without a window and with no input, allowed its time in
//! `LIMITS`; one that is missing, fails or runs too long adds nothing.
//! Nothing is looked at on macOS.

use crate::process::run_with_limit;
use crate::system::nvidia;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

/// How long each tool, and the adapter read, may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// `nvidia-smi`: S-12.2's 10 seconds.
    pub(crate) nvidia: Duration,
    /// The display adapters' names: S-13.5's 15 seconds.
    pub(crate) adapters: Duration,
    /// `hipinfo` and `rocminfo`, which the spec gives no time: 15 seconds.
    pub(crate) amd: Duration,
}

/// The time limits the look uses (OVERNIGHT-DECISIONS.md 177).
pub(crate) const LIMITS: Limits = Limits {
    nvidia: Duration::from_secs(10),
    adapters: Duration::from_secs(15),
    amd: Duration::from_secs(15),
};

/// How long a tool's output is waited for after it ends.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// What the look found (S-13.5).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hardware {
    /// Each NVIDIA card's generation (`compute_cap`), such as `8.6`.
    pub nvidia_generations: Vec<String>,
    /// The NVIDIA driver's CUDA version, major and minor.
    pub cuda_version: Option<(u32, u32)>,
    /// Whether Intel graphics are present.
    pub intel: bool,
    /// Whether AMD graphics are present.
    pub amd: bool,
    /// The AMD targets ROCm's tools see, such as `gfx1100`.
    pub amd_targets: Vec<String>,
}

/// Where external GPU tools (`nvidia-smi`, `hipinfo`, `rocminfo`) are found,
/// read from the environment; all fields are private.
#[derive(Debug, Clone, Default)]
pub struct HardwareTools {
    /// `nvidia-smi`'s places (S-12.3).
    pub(crate) nvidia: nvidia::Places,
    /// `PATH`, for `hipinfo` and `rocminfo`.
    pub(crate) path: Option<OsString>,
}

#[cfg(test)]
pub(crate) type Tools = HardwareTools;

impl HardwareTools {
    /// Reads the environment through `var`; empty counts as not set.
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        Self {
            nvidia: nvidia::Places {
                variable: set("RUNVIL_NVIDIA_SMI"),
                path: set("PATH"),
                program_files: set("ProgramFiles"),
                system_root: set("SystemRoot"),
            },
            path: set("PATH"),
        }
    }

    /// Overrides the `RUNVIL_NVIDIA_SMI` executable path used by this handle.
    pub fn set_nvidia_smi(&mut self, program: impl Into<OsString>) {
        let program = program.into();
        self.nvidia.variable = (!program.is_empty()).then_some(program);
    }

    /// Returns a copy with the `RUNVIL_NVIDIA_SMI` executable path overridden.
    #[must_use]
    pub fn with_nvidia_smi(mut self, program: impl Into<OsString>) -> Self {
        self.set_nvidia_smi(program);
        self
    }

    /// The look, made the first time it is asked for in this run and then
    /// kept (S-13.5).
    #[must_use]
    pub fn probe_once(&self) -> Hardware {
        static KEPT: OnceLock<Hardware> = OnceLock::new();
        KEPT.get_or_init(|| look(self)).clone()
    }

    /// Queries `nvidia-smi` (within S-12.2's 10-second limit) for each GPU's
    /// identifier, driver major version, and compute capability.
    #[must_use]
    pub fn probe_nvidia_cards(&self) -> Vec<nvidia::NvidiaCard> {
        let output = nvidia::program(&self.nvidia)
            .and_then(|program| nvidia::ask(&program, &nvidia::CARDS, LIMITS.nvidia))
            .unwrap_or_default();
        nvidia::cards(&output)
    }

    /// Queries `nvidia-smi -L` (within S-12.2's 10-second limit) for each MIG
    /// slice paired with its parent GPU identifier.
    #[must_use]
    pub fn probe_nvidia_mig_slices(&self) -> Vec<nvidia::NvidiaMigSlice> {
        let output = nvidia::program(&self.nvidia)
            .and_then(|program| nvidia::ask(&program, &nvidia::SLICES, LIMITS.nvidia))
            .unwrap_or_default();
        nvidia::slices(&output)
    }
}

/// Looks at the hardware now.
pub(crate) fn look(tools: &HardwareTools) -> Hardware {
    if cfg!(target_os = "macos") {
        return Hardware::default();
    }
    let (nvidia_generations, cuda_version) = nvidia_cards(&tools.nvidia, LIMITS.nvidia);
    let (intel, amd) = if cfg!(windows) {
        names_mean(&adapter_names(LIMITS.adapters))
    } else {
        vendors_mean(&vendor_ids(Path::new("/sys/class/drm")))
    };
    let amd_targets = if amd {
        amd_targets(tools, cfg!(windows), LIMITS.amd)
    } else {
        Vec::new()
    };
    Hardware {
        nvidia_generations,
        cuda_version,
        intel,
        amd,
        amd_targets,
    }
}

/// The NVIDIA cards' generations and, when there is one, the driver's
/// CUDA version; each question to `nvidia-smi` is allowed `limit`.
pub(crate) fn nvidia_cards(
    places: &nvidia::Places,
    limit: Duration,
) -> (Vec<String>, Option<(u32, u32)>) {
    let Some(program) = nvidia::program(places) else {
        return (Vec::new(), None);
    };
    let generations = nvidia::ask(&program, &nvidia::GENERATIONS, limit)
        .map_or_else(Vec::new, |output| nvidia::generations(&output));
    if generations.is_empty() {
        return (generations, None);
    }
    let version =
        nvidia::ask(&program, &[], limit).and_then(|output| nvidia::cuda_version(&output));
    (generations, version)
}

/// Whether adapter `names` mean Intel and AMD graphics.
pub(crate) fn names_mean(names: &[String]) -> (bool, bool) {
    let lower: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let any = |words: &[&str]| {
        lower
            .iter()
            .any(|name| words.iter().any(|word| name.contains(word)))
    };
    (any(&["intel"]), any(&["amd", "radeon"]))
}

/// The vendor ids in `<drm>/*/device/vendor`, trimmed and in lower case.
pub(crate) fn vendor_ids(drm: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(drm) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            std::fs::read_to_string(entry.path().join("device").join("vendor")).ok()
        })
        .map(|id| id.trim().to_lowercase())
        .collect()
}

/// Whether vendor `ids` mean Intel (`0x8086`) and AMD (`0x1002`) graphics;
/// NVIDIA's `0x10de` is seen through `nvidia-smi`.
pub(crate) fn vendors_mean(ids: &[String]) -> (bool, bool) {
    let has = |wanted: &str| ids.iter().any(|id| id == wanted);
    (has("0x8086"), has("0x1002"))
}

/// The AMD targets ROCm's tools see: `hipinfo` on `PATH` (Windows), or
/// `rocminfo` on `PATH`, else `/opt/rocm/bin/rocminfo`; allowed `limit`.
pub(crate) fn amd_targets(tools: &HardwareTools, windows: bool, limit: Duration) -> Vec<String> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let on_path = |name: &str| {
        tools
            .path
            .iter()
            .flat_map(std::env::split_paths)
            .filter(|folder| !folder.as_os_str().is_empty())
            .map(|folder| folder.join(format!("{name}{suffix}")))
            .find(|program| program.is_file())
    };
    let program = if windows {
        on_path("hipinfo")
    } else {
        on_path("rocminfo").or_else(|| {
            // `/opt/rocm/bin/rocminfo`, built from its parts.
            let fixed: PathBuf = ["/", "opt", "rocm", "bin", "rocminfo"].iter().collect();
            fixed.is_file().then_some(fixed)
        })
    };
    let Some(program) = program else {
        return Vec::new();
    };
    match run_with_limit(Command::new(program), limit, OUTPUT_GRACE) {
        Ok((status, output)) if status.success() => gfx_targets(&output),
        Ok(_) | Err(_) => Vec::new(),
    }
}

/// Every `gfx...` word in `output`, each once, in order.
pub(crate) fn gfx_targets(output: &str) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    for word in output.split(|c: char| !c.is_ascii_alphanumeric()) {
        let word = word.to_ascii_lowercase();
        if word.len() > 3 && word.starts_with("gfx") && !targets.contains(&word) {
            targets.push(word);
        }
    }
    targets
}

/// The display adapters' names Windows reports, read on a thread of its
/// own and waited for at most `limit`; none on other systems.
fn adapter_names(limit: Duration) -> Vec<String> {
    let (send, receive) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("display-adapters".to_owned())
        .spawn(move || {
            let _ = send.send(read_adapter_names());
        });
    if started.is_err() {
        return Vec::new();
    }
    receive.recv_timeout(limit).unwrap_or_default()
}

/// The adapters' names, through `EnumDisplayDevicesW`.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "Windows lists display adapters only through its API (windows-sys)"
)]
fn read_adapter_names() -> Vec<String> {
    use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};

    let mut names = Vec::new();
    for index in 0..64 {
        let mut device = DISPLAY_DEVICEW {
            cb: u32::try_from(size_of::<DISPLAY_DEVICEW>()).unwrap_or(0),
            ..DISPLAY_DEVICEW::default()
        };
        // SAFETY: a null device name lists the adapters; `device` is a
        // sized structure that lives through the call.
        let found = unsafe { EnumDisplayDevicesW(std::ptr::null(), index, &raw mut device, 0) };
        if found == 0 {
            break;
        }
        let text = &device.DeviceString;
        let end = text
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(text.len());
        names.push(String::from_utf16_lossy(&text[..end]));
    }
    names
}

/// Other systems have no Windows adapters.
#[cfg(not(windows))]
fn read_adapter_names() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
#[path = "hardware-tests.rs"]
mod tests;
