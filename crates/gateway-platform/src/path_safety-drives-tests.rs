#[cfg(windows)]
use super::CDROM;
#[cfg(windows)]
use super::DriveKind;
#[cfg(windows)]
use super::FIXED;
#[cfg(windows)]
use super::Fake;
#[cfg(windows)]
use super::NO_ROOT_DIR;
#[cfg(windows)]
use super::REMOTE;
#[cfg(windows)]
use super::REMOVABLE;
#[cfg(windows)]
use super::classify;
use super::local_device;
#[cfg(windows)]
use super::{
    DrivePlace, StandIn, has_no_device, names_another_computer, on_another_computer, place_of,
    without_device,
};
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
/// A made-up drive: its letter, device text and type.
#[cfg(windows)]
fn drive(letter: char, target: Option<&str>, kind: u32) -> (char, Option<String>, u32, PathBuf) {
    (
        letter,
        target.map(str::to_owned),
        kind,
        PathBuf::from(format!("{letter}:\\")),
    )
}

/// Drives of every kind; no real drive is asked about.
#[cfg(windows)]
fn mixed() -> Fake {
    Fake {
        drives: vec![
            drive('V', Some(r"\Device\HarddiskVolume3"), FIXED),
            drive('W', Some(r"\Device\HarddiskVolume7"), REMOVABLE),
            drive('X', Some(r"\Device\CdRom0"), CDROM),
            drive('Y', Some(r"\Device\HarddiskVolume9"), REMOTE),
            drive(
                'Z',
                Some(r"\Device\LanmanRedirector\;Z:000000000001a2b3\server\share"),
                REMOTE,
            ),
            drive('M', Some(r"\Device\Mup\;M:000\server\share"), FIXED),
            drive('S', Some(r"\??\V:\work"), FIXED),
            drive('T', Some(r"\??\UNC\server\share"), FIXED),
            drive('U', Some(r"\Device\Unknown0"), 0),
            drive('N', Some(r"\Device\HarddiskVolume2"), NO_ROOT_DIR),
        ],
        ..Fake::default()
    }
}

#[test]
fn s19_21_s2_18_only_known_local_devices_count_as_this_computer_s() {
    for target in [
        r"\Device\HarddiskVolume3",
        r"\device\harddiskvolume12",
        r"\Device\CdRom0",
        r"\Device\Floppy0",
    ] {
        assert!(local_device(target), "{target}");
    }
    // Everything else counts as another computer's: known network
    // devices, and any device not known.
    for target in [
        r"\Device\LanmanRedirector\;Z:000000000001a2b3\server\share",
        r"\Device\Mup\;Z:0000\server\share",
        r"\Device\WebDavRedirector\;Q:0\host@SSL\DavWWWRoot",
        r"\Device\RdpDr\;:1\tsclient\C",
        r"\Device\SomeNewRedirector\server",
        r"\Device\Unknown0",
        r"\Device\HarddiskVolume",
        r"\Device\HarddiskVolume3\..\Mup",
        r"\Device\HarddiskVolume3x",
        r"\??\UNC\server\share",
        r"\\server\share",
        r"\??\C:\Work",
        "",
    ] {
        assert!(!local_device(target), "{target}");
    }
}

#[cfg(windows)]
#[test]
fn s2_18_a_path_on_another_computer_s_drive_by_the_table() {
    let mut fake = mixed();
    fake.remote_folders.push(PathBuf::from(r"V:\far"));
    for (path, elsewhere) in [
        (r"Z:\models", true),
        (r"m:\x", true),
        (r"T:\x", true),
        (r"U:\x", true),
        (r"V:\far\x", true),
        (r"V:\models", false),
        (r"S:\models", false),
        (r"W:\models", false),
        // Nothing there: nothing to contact.
        (r"Q:\x", false),
        // No drive letter: judged by its text elsewhere.
        (r"models", false),
    ] {
        assert_eq!(
            names_another_computer(&fake, Path::new(path)),
            elsewhere,
            "{path}"
        );
    }
}

#[cfg(windows)]
#[test]
fn s2_18_a_letter_with_no_device_is_known_from_the_table_alone() {
    let fake = mixed();
    for (path, none) in [
        (r"Q:\x", true),
        (r"q:\x", true),
        (r"\\?\Q:\x", true),
        (r"V:\x", false),
        (r"Z:\x", false),
        ("models", false),
        (r"\\server\x", false),
    ] {
        assert_eq!(has_no_device(&fake, Path::new(path)), none, "{path}");
    }
    // Unit tests never ask Windows: without a stand-in, nothing counts.
    assert!(!without_device(Path::new(r"Q:\x")));
    let _stand_in = StandIn::put(std::sync::Arc::new(mixed()));
    assert!(without_device(Path::new(r"Q:\x")));
    assert!(!without_device(Path::new(r"V:\x")));
}

#[cfg(windows)]
#[test]
fn s2_18_the_stand_in_table_is_used_while_put_in_place() {
    let mut fake = mixed();
    fake.remote_folders.push(PathBuf::from(r"V:\far"));
    assert!(!on_another_computer(Path::new(r"Z:\models")));
    {
        let _stand_in = StandIn::put(std::sync::Arc::new(fake));
        assert!(on_another_computer(Path::new(r"Z:\models")));
        assert!(on_another_computer(Path::new(r"V:\far")));
        assert!(!on_another_computer(Path::new(r"V:\near")));
        assert!(super::is_network_path(r"Z:\models"));
    }
    assert!(!on_another_computer(Path::new(r"Z:\models")));
}

#[cfg(windows)]
#[test]
fn s19_21_a_drive_s_type_is_asked_only_once_its_device_is_known_local() {
    let fake = mixed();
    let kinds: Vec<(char, DriveKind)> = ['V', 'W', 'X', 'Y', 'Z', 'M', 'S', 'T', 'U', 'N', 'Q']
        .into_iter()
        .map(|letter| (letter, classify(&fake, letter)))
        .collect();
    assert_eq!(
        kinds,
        [
            ('V', DriveKind::Fixed),
            ('W', DriveKind::OtherLocal),
            ('X', DriveKind::OtherLocal),
            ('Y', DriveKind::Remote),
            ('Z', DriveKind::Remote),
            ('M', DriveKind::Remote),
            // `subst S: V:\work`: V's kind.
            ('S', DriveKind::Fixed),
            ('T', DriveKind::Remote),
            ('U', DriveKind::Remote),
            ('N', DriveKind::Absent),
            ('Q', DriveKind::Absent),
        ]
    );
    // Never asked for the network drives, a device not known, nor a letter
    // not in use.
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(asked, ['V', 'W', 'X', 'Y', 'V', 'N']);
    let mut wrapper = super::FakeDrives::new();
    wrapper.push_fixed('C', r"\Device\HarddiskVolume3", r"C:\");
    wrapper.push_removable('E', r"\Device\HarddiskVolume8", r"E:\");
    wrapper.push_remote('Z', r"\Device\Mup\;Z:0\server\share", r"Z:\");
    wrapper.push_slow(r"D:\");
    wrapper.push_remote_folder(r"C:\far");
    assert_ne!(wrapper.no_device_letter(), 'C');
    let (drives, probe) = wrapper.into_probed_drives();
    let _ = drives.fixed_roots();
    let _ = (probe.asked(), probe.probed());
    let _ = super::FakeDrives::here().into_drives();
    let _guard = super::FakeDrives::here().install();
}

#[cfg(windows)]
#[test]
fn s19_21_s2_18_a_path_is_looked_at_only_on_this_computer_s_drives() {
    let fake = mixed();
    for (path, place) in [
        (r"V:\models", DrivePlace::Local),
        (r"w:\models", DrivePlace::Local),
        (r"\\?\V:\models", DrivePlace::Local),
        (r"S:\models", DrivePlace::Local),
        (r"Z:\models", DrivePlace::Remote),
        (r"M:\", DrivePlace::Remote),
        (r"T:\x", DrivePlace::Remote),
        (r"Q:\x", DrivePlace::Absent),
        (r"\\server\share\x", DrivePlace::Remote),
        (r"\models", DrivePlace::Remote),
    ] {
        assert_eq!(place_of(&fake, Path::new(path)), place, "{path}");
    }
}

#[test]
fn s19_45_mounted_roots_are_probed_and_remote_roots_left_out() {
    use super::FakeDrives;
    use std::time::{Duration, Instant};
    let scratch = crate::scratch::Scratch::new("drives-mounted-roots");
    let (usb, disk, slow) = (
        scratch.join("media").join("usb"),
        scratch.join("mnt").join("disk"),
        scratch.join("mnt").join("slow"),
    );
    for root in [&usb, &disk, &slow] {
        std::fs::create_dir_all(root).unwrap();
    }
    let mut fake = FakeDrives::new();
    fake.push_mounted_root(&usb);
    fake.push_mounted_root(&disk);
    fake.push_mounted_root(&slow);
    fake.push_slow(&slow);
    let (drives, probe) = fake.into_probed_drives();
    let started = Instant::now();
    assert_eq!(drives.fixed_roots(), [usb.clone(), disk.clone()]);
    assert!(started.elapsed() < Duration::from_millis(2_900));
    let probed = probe.probed();
    assert!(probed.contains(&usb));
    assert!(probed.contains(&disk));
    assert!(probed.contains(&slow));
    // A mounted root marked remote is never offered or probed.
    let mut fake = FakeDrives::new();
    fake.push_mounted_root(&usb);
    fake.push_remote_folder(&usb);
    let (drives, probe) = fake.into_probed_drives();
    assert!(drives.fixed_roots().is_empty());
    assert!(probe.probed().is_empty());
}
