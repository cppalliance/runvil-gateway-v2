use super::active_mount;
use super::cpuinfo_physical_cores;
use super::external_mounts;
use super::fold;
use super::is_pseudo_fstype;
use super::is_remote_fstype;
use super::parse_meminfo;
use super::parse_mountinfo;
use super::sysfs_physical_cores;
use crate::scratch::Scratch;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[test]
fn s12_10_cpuinfo_counts_unique_physical_core_pairs() {
    let mut text = String::new();
    for socket in 0..2 {
        for core in 0..2 {
            for thread in 0..2 {
                let processor = socket * 4 + core * 2 + thread;
                write!(
                    text,
                    "processor\t: {processor}\nphysical id\t: {socket}\ncore id\t\t: {core}\n\n"
                )
                .unwrap();
            }
        }
    }
    assert_eq!(cpuinfo_physical_cores(&text), Some(4));
    let arm = "processor\t: 0\nBogoMIPS\t: 48.00\n\nprocessor\t: 1\nBogoMIPS\t: 48.00\n";
    assert_eq!(cpuinfo_physical_cores(arm), None);
    assert_eq!(cpuinfo_physical_cores(""), None);
}

#[test]
fn s12_10_sysfs_topology_counts_online_cores_and_skips_offline() {
    let scratch = Scratch::new("procfs-sysfs");
    let root = scratch.join("cpu");
    for cpu in ["cpu0", "cpu1", "cpu2", "cpu3"] {
        fs::create_dir_all(root.join(cpu).join("topology")).unwrap();
    }
    // cpu0 and cpu1 are two threads of one core, cpu2 is another; cpu3 is
    // offline and never counted.
    for cpu in ["cpu0", "cpu1"] {
        fs::write(
            root.join(cpu).join("topology").join("core_cpus_list"),
            "0-1\n",
        )
        .unwrap();
    }
    fs::write(
        root.join("cpu2").join("topology").join("core_cpus_list"),
        "2\n",
    )
    .unwrap();
    fs::write(root.join("cpu3").join("online"), "0\n").unwrap();
    fs::write(
        root.join("cpu3").join("topology").join("core_cpus_list"),
        "3\n",
    )
    .unwrap();
    assert_eq!(sysfs_physical_cores(&root), Some(2));

    // Without `core_cpus_list` (older kernels), package and core ids count.
    let pair_root = scratch.join("cpu-pairs");
    for (cpu, package, core, online) in [
        ("cpu0", "0", "0", None),
        ("cpu1", "0", "0", Some("1")),
        ("cpu2", "0", "1", None),
        ("cpu3", "1", "0", Some("0")),
    ] {
        let topology = pair_root.join(cpu).join("topology");
        fs::create_dir_all(&topology).unwrap();
        fs::write(topology.join("physical_package_id"), format!("{package}\n")).unwrap();
        fs::write(topology.join("core_id"), format!("{core}\n")).unwrap();
        if let Some(online) = online {
            fs::write(pair_root.join(cpu).join("online"), format!("{online}\n")).unwrap();
        }
    }
    assert_eq!(sysfs_physical_cores(&pair_root), Some(2));
    assert_eq!(sysfs_physical_cores(&scratch.join("missing")), None);

    // Some ARM64/VM nodes report -1: not a valid topology id, so no core.
    let negative_root = scratch.join("cpu-negative");
    for cpu in ["cpu0", "cpu1"] {
        let topology = negative_root.join(cpu).join("topology");
        fs::create_dir_all(&topology).unwrap();
        fs::write(topology.join("physical_package_id"), "-1\n").unwrap();
        fs::write(topology.join("core_id"), "-1\n").unwrap();
    }
    assert_eq!(sysfs_physical_cores(&negative_root), None);
}

#[test]
fn s12_10_meminfo_reads_total_and_available_with_fallback() {
    let text = "MemTotal:       16384 kB\nMemFree:         1024 kB\nMemAvailable:    4096 kB\nBuffers:          256 kB\nCached:          2048 kB\n";
    let memory = parse_meminfo(text).unwrap();
    assert_eq!(memory.total, 16_384 * 1024);
    assert_eq!(memory.available, 4096 * 1024);

    let old = "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 200 kB\n";
    let memory = parse_meminfo(old).unwrap();
    assert_eq!(memory.available, 350 * 1024);

    let clamped = "MemTotal: 100 kB\nMemAvailable: 500 kB\n";
    assert_eq!(parse_meminfo(clamped).unwrap().available, 100 * 1024);
    assert_eq!(parse_meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
    assert_eq!(parse_meminfo("MemAvailable: 1 kB\n"), None);
}

#[test]
fn s2_18_mountinfo_decodes_escapes_and_finds_separator_after_any_optional_fields() {
    let text = "\
36 35 98:0 / / rw,relatime shared:1 - ext4 /dev/root rw
40 35 0:40 / /mnt/my\\040drive rw,relatime shared:2 master:3 - fuseblk /dev/sdb\\1341 rw
41 35 0:41 / /mnt/nfs\\011share rw,relatime - nfs4 server:/export\\012x rw
43 35 0:43 / /mnt/raw\\377\\040dir rw - ext4 /dev/sdc\\400 rw
not a mount line
42 35 0:42 / /mnt/bad rw
";
    let mounts = parse_mountinfo(text);
    assert_eq!(mounts.len(), 4);
    assert_eq!(mounts[1].mount_point, Path::new("/mnt/my drive"));
    assert_eq!(mounts[1].source, "/dev/sdb\\1");
    assert_eq!(mounts[2].mount_point, Path::new("/mnt/nfs\tshare"));
    assert_eq!(mounts[2].source, "server:/export\nx");
    assert_eq!(mounts[2].fstype, "nfs4");
    assert_eq!(mounts[3].mount_point, Path::new("/mnt/raw\u{fffd} dir"));
    assert_eq!(mounts[3].source, "/dev/sdc\\400");
}

#[test]
fn s2_18_mountinfo_longest_component_prefix_overmount_and_remote_fstypes() {
    let text = "\
36 35 98:0 / / rw - ext4 /dev/root rw
40 35 0:40 / /var rw - ext4 /dev/root rw
41 35 0:41 / /mnt/nfs rw - nfs4 server:/export rw
42 35 0:42 / /mnt/nfs/local rw - ext4 /dev/sda1 rw
43 35 0:43 / /var/log rw - tmpfs tmpfs rw
44 35 0:44 / /var/log rw - ext4 /dev/sdb rw
";
    let mounts = parse_mountinfo(text);
    let mount_at = |path: &str| active_mount(&mounts, &fold(Path::new(path)));
    // Component prefix: `/var` does not match `/var2`.
    assert_eq!(mount_at("/var2/x").unwrap().mount_point, Path::new("/"));
    assert_eq!(mount_at("/var/x").unwrap().mount_point, Path::new("/var"));
    // An overmount at the same mount point is decided by the last entry.
    assert_eq!(mount_at("/var/log/x").unwrap().fstype, "ext4");
    // A local mount inside a remote one is local; the remote path is not.
    assert_eq!(mount_at("/mnt/nfs/local/x").unwrap().fstype, "ext4");
    assert_eq!(mount_at("/mnt/nfs/share").unwrap().fstype, "nfs4");
    assert!(is_remote_fstype("fuse.sshfs"));
    assert!(is_remote_fstype("CIFS"));
    assert!(!is_remote_fstype("ext4"));
    assert!(is_pseudo_fstype("cgroup2"));
    assert!(is_pseudo_fstype("fuse.gvfsd-fuse"));
    assert!(!is_pseudo_fstype("ext4"));
    // Folding from the text alone reaches the remote mount point.
    let folded = fold(Path::new("/tmp/../mnt/nfs/share"));
    assert_eq!(folded, Path::new("/mnt/nfs/share"));
    assert!(is_remote_fstype(
        &mount_at("/tmp/../mnt/nfs/share").unwrap().fstype
    ));
}

#[test]
fn s19_21_s19_45_mountinfo_external_candidates_under_media_and_mnt() {
    let text = "\
36 35 98:0 / / rw - ext4 /dev/root rw
40 35 0:40 / /media/usb rw - ext4 /dev/sdb1 rw
41 35 0:41 / /mnt/data rw - btrfs /dev/sdc1 rw
42 35 0:42 / /mnt/data rw - tmpfs tmpfs rw
43 35 0:43 / /mnt/nfs rw - nfs4 server:/export rw
44 35 0:44 / /mnt/snap rw - squashfs /dev/loop0 ro
45 35 0:45 / /mnt2/other rw - ext4 /dev/sdd1 rw
46 35 0:46 / /mnt/disk rw - fuseblk /dev/sde1 rw
";
    let mounts = parse_mountinfo(text);
    assert_eq!(
        external_mounts(&mounts),
        [Path::new("/media/usb"), Path::new("/mnt/disk")]
    );
}
