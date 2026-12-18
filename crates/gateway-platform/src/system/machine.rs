//! The computer's own readings for `GET /admin/system`: its
//! processor, its memory and its drives, asked of Windows through
//! `windows-sys` and of Linux through `/proc`, `/sys` and `statvfs`. Other
//! systems answer what the standard library knows and `None` for the rest.

use schemars::JsonSchema;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Bytes in a GB (10⁹).
const GB: f64 = 1_000_000_000.0;

/// The processor: `{"logical_cores", "physical_cores"}`, each null when
/// the system does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Cpu {
    /// Logical processors, in every processor group.
    pub(crate) logical_cores: Option<u32>,
    /// Physical cores.
    pub(crate) physical_cores: Option<u32>,
}

/// The computer's memory: total, and available ("free").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Ram {
    /// Its size, in bytes.
    pub(crate) total_bytes: u64,
    /// Its available memory, in bytes.
    pub(crate) free_bytes: u64,
}

/// The drive reading: all four fields, or all null when a folder on the
/// way cannot be read or no drive holds it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct Disk {
    /// The located folder; empty for key holders.
    pub(crate) path: Option<String>,
    /// The drive's size, in GB with 2 decimals.
    pub(crate) total_gb: Option<f64>,
    /// Its space free to this user, in GB with 2 decimals.
    pub(crate) free_gb: Option<f64>,
    /// `(total − free) ÷ total × 100`, with 1 decimal (0 for a total of 0).
    pub(crate) percent_used: Option<f64>,
}

impl Disk {
    /// The reading with every field `None`.
    pub(crate) const UNKNOWN: Self = Self {
        path: None,
        total_gb: None,
        free_gb: None,
        percent_used: None,
    };

    /// The reading as a key holder sees it: the path is `""`.
    pub(crate) fn without_path(mut self) -> Self {
        if self.path.is_some() {
            self.path = Some(String::new());
        }
        self
    }
}

/// The drives, as Windows (`windows-sys` UNC/mapped drives) or Linux
/// (`/proc/self/mountinfo` and `statvfs`) tell them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemDrives;

/// What the reading asks the system.
pub(crate) trait Drives {
    /// The mount point of the drive holding the existing `folder`.
    fn mount_point(&self, folder: &Path) -> Option<String>;
    /// The drive's total size and the space free to this user, in bytes.
    fn space(&self, mount_point: &str) -> Option<(u64, u64)>;
}

/// The processor's cores.
pub(crate) fn cpu() -> Cpu {
    #[cfg(windows)]
    {
        windows::cpu()
    }
    #[cfg(target_os = "linux")]
    {
        linux::cpu()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Cpu {
            logical_cores: std::thread::available_parallelism()
                .ok()
                .and_then(|n| u32::try_from(n.get()).ok()),
            physical_cores: None,
        }
    }
}

/// The computer's memory; `None` when it cannot be read.
pub(crate) fn ram() -> Option<Ram> {
    #[cfg(windows)]
    {
        windows::ram()
    }
    #[cfg(target_os = "linux")]
    {
        linux::ram()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Drives for SystemDrives {
    fn mount_point(&self, _: &Path) -> Option<String> {
        None
    }

    fn space(&self, _: &str) -> Option<(u64, u64)> {
        None
    }
}

/// `folder` as an absolute path at itself or its nearest existing parent;
/// `None` when a folder on the way cannot be read. Nothing is created.
pub(crate) fn locate(folder: &Path) -> Option<PathBuf> {
    let mut at = std::path::absolute(folder).ok()?;
    loop {
        match std::fs::metadata(&at) {
            Ok(_) => return Some(at),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                at = at.parent()?.to_path_buf();
            }
            Err(_) => return None,
        }
    }
}

/// The reading over `folders`, in order: each located, matched to its
/// drive, one reading per drive; the drive with the least free space
/// (compared in GB rounded to 2 places, the first on a tie), shown with its
/// first located folder.
pub(crate) fn reading(folders: &[PathBuf], drives: &dyn Drives) -> Disk {
    let mut read: Vec<(String, PathBuf, u64, u64)> = Vec::new();
    for folder in folders {
        let Some(located) = locate(folder) else {
            return Disk::UNKNOWN;
        };
        let Some(mount) = drives.mount_point(&located) else {
            return Disk::UNKNOWN;
        };
        if read.iter().any(|(known, ..)| *known == mount) {
            continue;
        }
        let Some((total, free)) = drives.space(&mount) else {
            return Disk::UNKNOWN;
        };
        read.push((mount, located, total, free.min(total)));
    }
    let mut least: Option<&(String, PathBuf, u64, u64)> = None;
    for drive in &read {
        if least.is_none_or(|known| gb(drive.3) < gb(known.3)) {
            least = Some(drive);
        }
    }
    let Some((_, located, total, free)) = least else {
        return Disk::UNKNOWN;
    };
    let used = if *total == 0 {
        0.0
    } else {
        round(
            to_f64(total.saturating_sub(*free)) / to_f64(*total) * 100.0,
            10.0,
        )
    };
    Disk {
        path: Some(located.to_string_lossy().into_owned()),
        total_gb: Some(gb(*total)),
        free_gb: Some(gb(*free)),
        percent_used: Some(used),
    }
}

/// `bytes` in GB, rounded to 2 places.
fn gb(bytes: u64) -> f64 {
    round(to_f64(bytes) / GB, 100.0)
}

/// `value` rounded to `1 / scale`.
fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

/// `bytes` as a float; exact up to 2⁵³ bytes, which no drive reaches.
#[expect(
    clippy::cast_precision_loss,
    reason = "drive sizes are far below 2^53 bytes, where the conversion is exact"
)]
fn to_f64(bytes: u64) -> f64 {
    bytes as f64
}

/// Whether `path` is on a remote filesystem, read from `/proc/self/mountinfo`
/// on Linux (S-2.18); `false` on macOS. `path` is never statted or resolved.
#[cfg(not(windows))]
pub(crate) fn is_remote_mount(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::is_remote_mount(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

/// Active local external-drive mount roots under `/media` or `/mnt` on Linux
/// (S-19.45); empty on macOS.
#[cfg(not(windows))]
pub(crate) fn external_mount_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        linux::external_mount_roots()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod procfs;
#[cfg(windows)]
mod windows;

#[cfg(test)]
#[path = "machine-disk-tests.rs"]
mod disk_tests;
