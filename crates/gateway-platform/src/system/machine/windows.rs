//! Windows CPU, RAM, and volume-space queries via `windows-sys`.

use super::{Cpu, Drives, Ram, SystemDrives};
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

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
    use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};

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
mod tests {
    use super::cores;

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
