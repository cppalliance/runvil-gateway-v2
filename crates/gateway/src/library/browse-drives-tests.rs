use super::CDROM;
use super::FIXED;
use super::Fake;
use super::Kind;
use super::NO_ROOT_DIR;
use super::REMOTE;
use super::REMOVABLE;
use super::classify;
use super::local_device;
#[cfg(windows)]
use super::{
    Place, StandIn, has_no_device, names_another_computer, on_another_computer, place_of,
    without_device,
};
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
/// A made-up drive: its letter, device text and type.
fn drive(letter: char, target: Option<&str>, kind: u32) -> (char, Option<String>, u32, PathBuf) {
    (
        letter,
        target.map(str::to_owned),
        kind,
        PathBuf::from(format!("{letter}:\\")),
    )
}

/// Drives of every kind; no real drive is asked about.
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

#[test]
#[cfg(windows)]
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

#[test]
#[cfg(windows)]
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

#[test]
#[cfg(windows)]
fn s2_18_a_settings_model_on_a_letter_with_no_device_is_listed_unread() {
    use crate::library::disk::Sources;
    use crate::library::scan;
    use crate::llama::scratch::Scratch;
    use crate::settings::LocalModel;
    let scratch = Scratch::new("drives-no-device-model");
    let fake = Fake::here();
    let source = format!(r"{}:\models\m.gguf", fake.no_device_letter());
    let _stand_in = StandIn::put(std::sync::Arc::new(fake));
    let entry = LocalModel {
        name: "m".to_owned(),
        source,
        ..LocalModel::default()
    };
    let listed = scan(&scratch.join("models"), &Sources::default(), &[entry]);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].files, None, "not downloaded, never looked at");
}

#[test]
#[cfg(windows)]
fn s2_18_the_stand_in_table_is_used_while_put_in_place() {
    let mut fake = mixed();
    fake.remote_folders.push(PathBuf::from(r"V:\far"));
    assert!(!on_another_computer(Path::new(r"Z:\models")));
    {
        let _stand_in = StandIn::put(std::sync::Arc::new(fake));
        assert!(on_another_computer(Path::new(r"Z:\models")));
        assert!(on_another_computer(Path::new(r"V:\far")));
        assert!(!on_another_computer(Path::new(r"V:\near")));
        assert!(crate::settings::is_network_path(r"Z:\models"));
    }
    assert!(!on_another_computer(Path::new(r"Z:\models")));
}

#[test]
fn s19_21_a_drive_s_type_is_asked_only_once_its_device_is_known_local() {
    let fake = mixed();
    let kinds: Vec<(char, Kind)> = ['V', 'W', 'X', 'Y', 'Z', 'M', 'S', 'T', 'U', 'N', 'Q']
        .into_iter()
        .map(|letter| (letter, classify(&fake, letter)))
        .collect();
    assert_eq!(
        kinds,
        [
            ('V', Kind::Fixed),
            ('W', Kind::OtherLocal),
            ('X', Kind::OtherLocal),
            ('Y', Kind::Remote),
            ('Z', Kind::Remote),
            ('M', Kind::Remote),
            // `subst S: V:\work`: V's kind.
            ('S', Kind::Fixed),
            ('T', Kind::Remote),
            ('U', Kind::Remote),
            ('N', Kind::Absent),
            ('Q', Kind::Absent),
        ]
    );
    // Never asked for the network drives, a device not known, nor a letter
    // not in use.
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(asked, ['V', 'W', 'X', 'Y', 'V', 'N']);
}

#[test]
#[cfg(windows)]
fn s19_21_s2_18_a_path_is_looked_at_only_on_this_computer_s_drives() {
    let fake = mixed();
    for (path, place) in [
        (r"V:\models", Place::Local),
        (r"w:\models", Place::Local),
        (r"\\?\V:\models", Place::Local),
        (r"S:\models", Place::Local),
        (r"Z:\models", Place::Remote),
        (r"M:\", Place::Remote),
        (r"T:\x", Place::Remote),
        (r"Q:\x", Place::Absent),
        (r"\\server\share\x", Place::Remote),
        (r"\models", Place::Remote),
    ] {
        assert_eq!(place_of(&fake, Path::new(path)), place, "{path}");
    }
}
