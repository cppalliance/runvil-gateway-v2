//! Pure parsers for Linux `/proc` text files (`cpuinfo`, `meminfo`, and
//! `mountinfo`) and `/sys/devices/system/cpu` topology. No OS calls or
//! `unsafe` here, so the unit tests run on every platform.

#![cfg_attr(
    not(any(target_os = "linux", test)),
    expect(
        dead_code,
        reason = "the /proc parsers are used only on Linux; their unit tests run everywhere"
    )
)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Memory readings from `/proc/meminfo`, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Memory {
    /// `MemTotal`.
    pub(crate) total: u64,
    /// `MemAvailable` (or the free/buffers/cached sum when it is absent).
    pub(crate) available: u64,
}

/// Reads `MemTotal` and `MemAvailable` from `/proc/meminfo` text; falls back
/// to `MemFree + Buffers + Cached` only when `MemAvailable` is absent.
#[must_use]
pub(crate) fn parse_meminfo(text: &str) -> Option<Memory> {
    let mut total = None;
    let mut available = None;
    let mut free = None;
    let mut buffers = None;
    let mut cached = None;
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(number) = rest.split_whitespace().next() else {
            continue;
        };
        let Ok(number) = number.parse::<u64>() else {
            continue;
        };
        let bytes = number.checked_mul(1024);
        match key.trim() {
            "MemTotal" => total = bytes,
            "MemAvailable" => available = bytes,
            "MemFree" => free = bytes,
            "Buffers" => buffers = bytes,
            "Cached" => cached = bytes,
            _ => {}
        }
    }
    let total = total?;
    if total == 0 {
        return None;
    }
    let available = if let Some(available) = available {
        available
    } else {
        let free = free?;
        free.saturating_add(buffers.unwrap_or(0))
            .saturating_add(cached.unwrap_or(0))
    };
    Some(Memory {
        total,
        available: available.min(total),
    })
}

/// Counts unique `(physical id, core id)` pairs from `/proc/cpuinfo` text.
/// Returns `None` when any processor stanza lacks either field (as ARM64 and
/// some virtual machines do), so the caller can use the sysfs topology.
#[must_use]
pub(crate) fn cpuinfo_physical_cores(text: &str) -> Option<u32> {
    let mut stanzas: Vec<Vec<(&str, &str)>> = Vec::new();
    let mut current: Vec<(&str, &str)> = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                stanzas.push(std::mem::take(&mut current));
            }
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            current.push((key.trim(), value.trim()));
        }
    }
    if !current.is_empty() {
        stanzas.push(current);
    }
    let mut pairs = BTreeSet::new();
    let mut processors = 0usize;
    for stanza in &stanzas {
        if !stanza.iter().any(|(key, _)| *key == "processor") {
            continue;
        }
        processors += 1;
        let field = |name: &str| {
            stanza
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        let physical = field("physical id")?;
        let core = field("core id")?;
        pairs.insert((physical, core));
    }
    if processors == 0 {
        return None;
    }
    u32::try_from(pairs.len()).ok().filter(|count| *count > 0)
}

/// Counts unique physical cores by `/sys/devices/system/cpu` topology under
/// `root`: every online `cpu<N>` folder contributes its canonical
/// `topology/core_cpus_list`, or failing that its
/// `(topology/physical_package_id, topology/core_id)` pair.
#[must_use]
pub(crate) fn sysfs_physical_cores(root: &Path) -> Option<u32> {
    let read = fs::read_dir(root).ok()?;
    let mut cores = BTreeSet::new();
    for entry in read.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(number) = name.strip_prefix("cpu") else {
            continue;
        };
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let folder = entry.path();
        if fs::read_to_string(folder.join("online")).is_ok_and(|text| text.trim() == "0") {
            continue;
        }
        let topology = folder.join("topology");
        if let Ok(list) = fs::read_to_string(topology.join("core_cpus_list")) {
            let list = list.trim();
            if !list.is_empty() {
                cores.insert(format!("list:{list}"));
                continue;
            }
        }
        if let (Ok(package), Ok(core)) = (
            fs::read_to_string(topology.join("physical_package_id")),
            fs::read_to_string(topology.join("core_id")),
        ) {
            let (package, core) = (package.trim(), core.trim());
            let digits =
                |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
            if digits(package) && digits(core) {
                cores.insert(format!("pair:{package}:{core}"));
            }
        }
    }
    u32::try_from(cores.len()).ok().filter(|count| *count > 0)
}

/// One line of `/proc/self/mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MountEntry {
    /// The mount point, with octal escapes decoded.
    pub(crate) mount_point: PathBuf,
    /// The filesystem type (fstype), with octal escapes decoded.
    pub(crate) fstype: String,
    /// The mount source (device or server), with octal escapes decoded.
    pub(crate) source: String,
}

/// Parses `/proc/self/mountinfo` text, decoding octal escapes in the mount
/// point, fstype and source.
#[must_use]
pub(crate) fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some(separator) = fields.iter().position(|field| *field == "-") else {
            continue;
        };
        if separator < 6 {
            continue;
        }
        let (Some(mount_point), Some(fstype), Some(source)) = (
            fields.get(4),
            fields.get(separator + 1),
            fields.get(separator + 2),
        ) else {
            continue;
        };
        entries.push(MountEntry {
            mount_point: PathBuf::from(decode_octal(mount_point)),
            fstype: decode_octal(fstype),
            source: decode_octal(source),
        });
    }
    entries
}

/// Decodes the kernel's octal path escapes (`\040`, `\011`, `\012`, `\134`).
fn decode_octal(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'\\'
            && let Some(digits) = bytes.get(at + 1..at + 4)
            && (b'0'..=b'3').contains(&digits[0])
            && digits[1..]
                .iter()
                .all(|digit| (b'0'..=b'7').contains(digit))
        {
            let value = ((digits[0] - b'0') << 6) | ((digits[1] - b'0') << 3) | (digits[2] - b'0');
            decoded.push(value);
            at += 4;
            continue;
        }
        decoded.push(bytes[at]);
        at += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|error| {
        let decoded = error.into_bytes();
        String::from_utf8_lossy(&decoded).into_owned()
    })
}

/// `path` with `.` parts left out and each `..` taking away the part before
/// it, from the text alone (a `..` with no part before it is kept).
#[must_use]
pub(crate) fn fold(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir) => {}
                _ => parts.push(part),
            },
            _ => parts.push(part),
        }
    }
    parts.iter().collect()
}

/// The mount entry that holds `path` (already [`fold`]ed): longest
/// path-component prefix, with the last entry winning an overmount tie.
#[must_use]
pub(crate) fn active_mount<'a>(mounts: &'a [MountEntry], path: &Path) -> Option<&'a MountEntry> {
    let mut best: Option<(usize, &'a MountEntry)> = None;
    for mount in mounts {
        if path.starts_with(&mount.mount_point) {
            let depth = mount.mount_point.components().count();
            if best.is_none_or(|(seen, _)| depth >= seen) {
                best = Some((depth, mount));
            }
        }
    }
    best.map(|(_, mount)| mount)
}

/// Whether `fstype` is a remote/network filesystem type (S-2.18).
#[must_use]
pub(crate) fn is_remote_fstype(fstype: &str) -> bool {
    let lower = fstype.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "nfs"
            | "nfs4"
            | "cifs"
            | "smb"
            | "smb2"
            | "smb3"
            | "smbfs"
            | "ncpfs"
            | "afs"
            | "9p"
            | "ceph"
            | "glusterfs"
            | "lustre"
            | "ocfs2"
            | "gfs2"
            | "orangefs"
            | "pvfs2"
            | "davfs"
            | "coda"
            | "vxfs"
            | "fuse.sshfs"
            | "fuse.rclone"
            | "fuse.s3fs"
            | "fuse.gcsfuse"
            | "fuse.glusterfs"
            | "fuse.ceph"
            | "fuse.davfs2"
            | "fuse.smbnetfs"
            | "fuse.curlftpfs"
            | "fuse.nfs"
    )
}

/// Whether `fstype` is a virtual or pseudo filesystem type that cannot hold
/// an external drive.
#[must_use]
pub(crate) fn is_pseudo_fstype(fstype: &str) -> bool {
    let lower = fstype.to_ascii_lowercase();
    if lower.starts_with("cgroup") {
        return true;
    }
    matches!(
        lower.as_str(),
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "tmpfs"
            | "ramfs"
            | "autofs"
            | "squashfs"
            | "overlay"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "mqueue"
            | "hugetlbfs"
            | "binfmt_misc"
            | "rpc_pipefs"
            | "nsfs"
            | "efivarfs"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
    )
}

/// Active local, non-remote, non-pseudo mount points at or inside `/media`
/// or `/mnt`, sorted and deduplicated (S-19.45).
#[must_use]
pub(crate) fn external_mounts(mounts: &[MountEntry]) -> Vec<PathBuf> {
    let media = Path::new("/media");
    let mnt = Path::new("/mnt");
    let mut seen: BTreeSet<&Path> = BTreeSet::new();
    let mut roots = Vec::new();
    for mount in mounts.iter().rev() {
        if !seen.insert(mount.mount_point.as_path()) {
            continue;
        }
        let at = &mount.mount_point;
        if !(at.starts_with(media) || at.starts_with(mnt)) {
            continue;
        }
        if is_remote_fstype(&mount.fstype) || is_pseudo_fstype(&mount.fstype) {
            continue;
        }
        roots.push(at.clone());
    }
    roots.sort();
    roots.dedup();
    roots
}

#[cfg(test)]
#[path = "procfs-tests.rs"]
mod tests;
