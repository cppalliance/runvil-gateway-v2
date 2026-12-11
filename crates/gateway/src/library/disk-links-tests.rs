//! Links here are judged from their text; the only links made are
//! junctions (no rights needed) inside each test's own folder.

use super::followable;
use super::target_allowed;
use crate::library::remove::tests::link_folder;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
#[test]
fn s2_18_s19_6_a_link_naming_another_computer_is_never_followed() {
    if !cfg!(windows) {
        return;
    }
    let link = Path::new(r"C:\cache\models--a--b\snapshots\1\x.gguf");
    for target in [
        r"\\server\share\x.gguf",
        r"\\?\UNC\server\share\x.gguf",
        r"\??\UNC\server\share\x.gguf",
        "//server/share/x.gguf",
        r"\\?\Volume{0b1e}\x.gguf",
        r"\\.\pipe\x",
    ] {
        assert_eq!(target_allowed(link, Path::new(target)), None, "{target}");
    }
    assert_eq!(
        target_allowed(link, Path::new(r"\\?\C:\blobs\x")),
        Some(PathBuf::from(r"C:\blobs\x"))
    );
    assert_eq!(
        target_allowed(link, Path::new(r"\??\D:\blobs\x")),
        Some(PathBuf::from(r"D:\blobs\x"))
    );
    assert_eq!(
        target_allowed(link, Path::new(r"..\..\blobs\abc")),
        Some(PathBuf::from(r"C:\cache\models--a--b\blobs\abc"))
    );
}

#[test]
fn s2_19_s19_6_a_link_into_a_private_folder_is_never_followed() {
    let scratch = Scratch::new("links-private");
    let link = scratch.join("a").join("b").join("x.gguf");
    // Named only: no such folder is made.
    for target in [
        PathBuf::from("../.unsloth/m.gguf"),
        scratch.join(".UNSLOTH").join("m.gguf"),
        PathBuf::from("../../../.unsloth/m.gguf"),
    ] {
        assert_eq!(target_allowed(&link, &target), None, "{}", target.display());
    }
    assert_eq!(
        target_allowed(&link, Path::new("../blobs/m")),
        Some(scratch.join("a").join("blobs").join("m"))
    );
}

#[test]
fn s19_6_every_link_on_the_way_is_judged_before_it_is_followed() {
    let scratch = Scratch::new("links-on-the-way");
    let real = scratch.join("real");
    fs::create_dir_all(&real).unwrap();
    fs::write(real.join("m.gguf"), b"m").unwrap();
    link_folder(&real, &scratch.join("j"));
    assert!(followable(&scratch.join("j").join("m.gguf")));
    assert!(followable(&real.join("m.gguf")));
    assert!(followable(&scratch.join("missing").join("x.gguf")));
    // A path climbing into a private folder is refused from its text.
    assert!(!followable(
        &scratch.join("j").join("..").join(".unsloth").join("x")
    ));
}

#[test]
#[cfg(windows)]
fn s2_18_a_link_to_another_computer_s_drive_is_never_followed() {
    use std::sync::Arc;

    use crate::library::browse::{Fake, StandIn};
    let scratch = Scratch::new("links-mapped-drive");
    let far = scratch.join("far");
    fs::create_dir_all(&far).unwrap();
    link_folder(&far, &scratch.join("link"));
    assert!(followable(&scratch.join("link").join("x")));
    // Windows makes no junction to a drive that is not there: the stand-in
    // table puts the real local folder `far` on another computer's drive.
    let mut fake = Fake::here();
    fake.remote_folders.push(far.clone());
    let _stand_in = StandIn::put(Arc::new(fake));
    assert!(!followable(&scratch.join("link").join("x")));
    assert!(!followable(&far.join("x")));
    assert!(followable(&scratch.join("near")));
}

#[test]
#[cfg(windows)]
fn s2_18_a_letter_with_no_device_is_never_followed() {
    use std::sync::Arc;

    use crate::library::browse::{Fake, StandIn};
    // A remembered network drive that is not connected now can have no
    // device: touching its letter would make Windows reconnect it.
    let fake = Fake::here();
    let letter = fake.no_device_letter();
    let _stand_in = StandIn::put(Arc::new(fake));
    for path in [format!(r"{letter}:\x"), format!(r"{letter}:\")] {
        assert!(!followable(Path::new(&path)), "{path}");
    }
    let link = Path::new(r"C:\models\link");
    let target = format!(r"\??\{letter}:\share");
    assert_eq!(target_allowed(link, Path::new(&target)), None);
}

#[test]
#[cfg(windows)]
fn s2_18_only_nothing_there_counts_as_nothing_to_follow() {
    let scratch = Scratch::new("links-errors");
    assert!(followable(&scratch.join("missing").join("x")));
    // Any other answer from the disk refuses: nothing is guessed.
    assert!(!followable(&scratch.join("bad*name").join("x")));
}
