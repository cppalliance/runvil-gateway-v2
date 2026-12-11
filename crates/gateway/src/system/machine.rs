//! The computer's own readings for `GET /admin/system` (S-12.10): its
//! processor, its memory and its drives, asked of Windows through
//! `windows-sys`. Other systems answer what the standard library knows
//! and `None` for the rest.

use schemars::JsonSchema;
use serde::Serialize;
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

/// The drives, as Windows tells them.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SystemDrives;

#[cfg(windows)]
mod windows {
    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;

    use super::{Cpu, Drives, Ram, SystemDrives};

    /// `text` as NUL-terminated UTF-16.
    fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    /// The processor's logical and physical cores.
    #[expect(
        unsafe_code,
        reason = "the processor's cores are read only through the Windows API (windows-sys)"
    )]
    pub(super) fn cpu() -> Cpu {
        use windows_sys::Win32::System::SystemInformation::{
            GetLogicalProcessorInformationEx, RelationProcessorCore,
        };
        use windows_sys::Win32::System::Threading::{
            ALL_PROCESSOR_GROUPS, GetActiveProcessorCount,
        };

        // SAFETY: takes a plain number and returns one; 0 means failure.
        let logical = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        let mut length = 0u32;
        // SAFETY: a null buffer of length 0 asks only for the size needed,
        // written to `length`.
        unsafe {
            GetLogicalProcessorInformationEx(
                RelationProcessorCore,
                std::ptr::null_mut(),
                &raw mut length,
            );
        }
        let mut physical = None;
        if length > 0 {
            // u64 words keep the records aligned as Windows writes them.
            let mut buffer = vec![0u64; usize::try_from(length).unwrap_or(0).div_ceil(8)];
            // SAFETY: `buffer` holds at least `length` bytes, aligned for
            // the records, and lives through the call.
            let read = unsafe {
                GetLogicalProcessorInformationEx(
                    RelationProcessorCore,
                    buffer.as_mut_ptr().cast(),
                    &raw mut length,
                )
            };
            if read != 0 {
                let bytes: Vec<u8> = buffer.iter().flat_map(|word| word.to_ne_bytes()).collect();
                physical = cores(&bytes, usize::try_from(length).unwrap_or(0));
            }
        }
        Cpu {
            logical_cores: (logical > 0).then_some(logical),
            physical_cores: physical,
        }
    }

    /// The number of records in the first `length` bytes of a
    /// `RelationProcessorCore` answer: each starts with its relationship
    /// and its size in bytes, as two 32-bit numbers.
    fn cores(bytes: &[u8], length: usize) -> Option<u32> {
        let mut at = 0usize;
        let mut count = 0u32;
        while at < length {
            let size = bytes.get(at + 4..at + 8)?;
            let size = usize::try_from(u32::from_ne_bytes(size.try_into().ok()?)).ok()?;
            if size == 0 {
                return None;
            }
            count += 1;
            at += size;
        }
        (count > 0).then_some(count)
    }

    /// The computer's memory.
    #[expect(
        unsafe_code,
        reason = "the computer's memory is read only through the Windows API (windows-sys)"
    )]
    pub(super) fn ram() -> Option<Ram> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
            ..MEMORYSTATUSEX::default()
        };
        // SAFETY: `status` is a valid MEMORYSTATUSEX with its length set.
        let read = unsafe { GlobalMemoryStatusEx(&raw mut status) };
        (read != 0).then_some(Ram {
            total_bytes: status.ullTotalPhys,
            free_bytes: status.ullAvailPhys.min(status.ullTotalPhys),
        })
    }

    impl Drives for SystemDrives {
        #[expect(
            unsafe_code,
            reason = "a folder's drive is found only through the Windows API (windows-sys)"
        )]
        fn mount_point(&self, folder: &Path) -> Option<String> {
            use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;

            let name = wide(folder.as_os_str());
            let mut mount = vec![0u16; name.len().max(261)];
            let capacity = u32::try_from(mount.len()).ok()?;
            // SAFETY: `name` is NUL-terminated; `mount` holds `capacity`
            // characters, at least the name's length as Windows asks.
            let found = unsafe { GetVolumePathNameW(name.as_ptr(), mount.as_mut_ptr(), capacity) };
            if found == 0 {
                return None;
            }
            let end = mount.iter().position(|&c| c == 0).unwrap_or(mount.len());
            Some(String::from_utf16_lossy(&mount[..end]))
        }

        #[expect(
            unsafe_code,
            reason = "a drive's space is read only through the Windows API (windows-sys)"
        )]
        fn space(&self, mount_point: &str) -> Option<(u64, u64)> {
            use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

            let name = wide(std::ffi::OsStr::new(mount_point));
            let (mut free, mut total) = (0u64, 0u64);
            // SAFETY: `name` is NUL-terminated; the two numbers are written
            // to locals and the third is not asked for.
            let read = unsafe {
                GetDiskFreeSpaceExW(
                    name.as_ptr(),
                    &raw mut free,
                    &raw mut total,
                    std::ptr::null_mut(),
                )
            };
            (read != 0).then_some((total, free))
        }
    }

    #[cfg(test)]
    #[test]
    fn s12_10_core_records_are_counted_by_their_sizes() {
        let mut bytes = Vec::new();
        for size in [48u32, 48, 80] {
            bytes.extend(0u32.to_ne_bytes());
            bytes.extend(size.to_ne_bytes());
            bytes.resize(bytes.len() + usize::try_from(size).unwrap() - 8, 0);
        }
        assert_eq!(cores(&bytes, bytes.len()), Some(3));
        assert_eq!(cores(&bytes, 0), None);
        assert_eq!(cores(&[0; 8], 8), None, "a record of size 0 is not read");
        assert_eq!(cores(&bytes[..40], 50), None, "a record cut short");
    }
}

/// The processor's cores.
pub(crate) fn cpu() -> Cpu {
    #[cfg(windows)]
    {
        windows::cpu()
    }
    #[cfg(not(windows))]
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
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(not(windows))]
impl self::Drives for SystemDrives {
    fn mount_point(&self, _: &std::path::Path) -> Option<String> {
        None
    }

    fn space(&self, _: &str) -> Option<(u64, u64)> {
        None
    }
}

use std::io;
use std::path::Path;
use std::path::PathBuf;

/// Bytes in a GB (10⁹).
const GB: f64 = 1_000_000_000.0;

/// The drive reading: all four fields, or all null when a folder on the
/// way cannot be read or no drive holds it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct Disk {
    /// The located folder; empty for key holders (S-3.9).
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

    /// The reading as a key holder sees it: the path is `""` (S-3.9).
    pub(crate) fn without_path(mut self) -> Self {
        if self.path.is_some() {
            self.path = Some(String::new());
        }
        self
    }
}

/// What the reading asks the system.
pub(crate) trait Drives {
    /// The mount point of the drive holding the existing `folder`.
    fn mount_point(&self, folder: &Path) -> Option<String>;
    /// The drive's total size and the space free to this user, in bytes.
    fn space(&self, mount_point: &str) -> Option<(u64, u64)>;
}

/// `folder` as an absolute path at itself or its nearest existing parent;
/// `None` when a folder on the way cannot be read. Nothing is created.
pub(crate) fn locate(folder: &Path) -> Option<PathBuf> {
    let mut at = std::path::absolute(folder).ok()?;
    loop {
        match std::fs::metadata(&at) {
            Ok(_) => return Some(at),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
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

#[cfg(test)]
#[path = "machine-disk-tests.rs"]
mod disk_tests;
