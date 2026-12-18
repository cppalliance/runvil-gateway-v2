//! Linux CPU, RAM, and filesystem-space readings from `/proc`, `/sys` and
//! `statvfs` (S-12.10).

use super::procfs;
use super::{Cpu, Drives, Ram, SystemDrives};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};

/// Reads `/proc/self/mountinfo` only; `path` is never statted or resolved on
/// disk (S-2.18).
pub(super) fn is_remote_mount(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let mounts = mount_entries();
    let folded = procfs::fold(path);
    procfs::active_mount(&mounts, &folded)
        .is_some_and(|mount| procfs::is_remote_fstype(&mount.fstype))
}

/// Active local external-drive mount points under `/media` or `/mnt`
/// (S-19.45).
pub(super) fn external_mount_roots() -> Vec<PathBuf> {
    procfs::external_mounts(&mount_entries())
}

/// `/proc/self/mountinfo` entries, empty when the file cannot be read.
fn mount_entries() -> Vec<procfs::MountEntry> {
    fs::read_to_string("/proc/self/mountinfo").map_or_default(|text| procfs::parse_mountinfo(&text))
}

/// The processor's logical cores and, when it can be told, its physical
/// cores from `/proc/cpuinfo` or the sysfs topology.
pub(super) fn cpu() -> Cpu {
    let logical_cores = std::thread::available_parallelism()
        .ok()
        .and_then(|count| u32::try_from(count.get()).ok());
    let physical_cores = physical_cores(logical_cores);
    Cpu {
        logical_cores,
        physical_cores,
    }
}

/// Physical cores from `/proc/cpuinfo`, else sysfs, clamped to the logical
/// count so `1 <= physical <= logical` when known.
fn physical_cores(logical: Option<u32>) -> Option<u32> {
    let cores = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| procfs::cpuinfo_physical_cores(&text))
        .or_else(|| procfs::sysfs_physical_cores(Path::new("/sys/devices/system/cpu")))?;
    let cores = match logical {
        Some(logical) if logical > 0 => cores.min(logical),
        _ => cores,
    };
    (cores >= 1).then_some(cores)
}

/// The computer's memory from `/proc/meminfo`.
pub(super) fn ram() -> Option<Ram> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let memory = procfs::parse_meminfo(&text)?;
    Some(Ram {
        total_bytes: memory.total,
        free_bytes: memory.available,
    })
}

impl Drives for SystemDrives {
    fn mount_point(&self, folder: &Path) -> Option<String> {
        let text = fs::read_to_string("/proc/self/mountinfo").ok()?;
        let mounts = procfs::parse_mountinfo(&text);
        let judged = procfs::fold(folder);
        let mount = procfs::active_mount(&mounts, &judged)?;
        Some(mount.mount_point.to_string_lossy().into_owned())
    }

    #[expect(
        unsafe_code,
        reason = "a filesystem's block counts are read only through libc's statvfs"
    )]
    fn space(&self, mount_point: &str) -> Option<(u64, u64)> {
        let path = CString::new(mount_point).ok()?;
        // SAFETY: all-zero is a valid starting value for a `statvfs`
        // structure that `statvfs` fills in on success.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `path` is a NUL-terminated C string and `stat` is a
        // valid writable `statvfs` structure.
        if unsafe { libc::statvfs(path.as_ptr(), &raw mut stat) } != 0 {
            return None;
        }
        let frsize = to_u64(stat.f_frsize)?;
        let bsize = to_u64(stat.f_bsize)?;
        let unit = if frsize > 0 { frsize } else { bsize };
        let total = to_u64(stat.f_blocks)?.checked_mul(unit)?;
        let free = to_u64(stat.f_bavail)?.checked_mul(unit)?;
        Some((total, free.min(total)))
    }
}

/// Converts a `statvfs` block count or block size without a narrowing or
/// lossy cast.
fn to_u64<T>(value: T) -> Option<u64>
where
    T: TryInto<u64>,
{
    value.try_into().ok()
}
