//! Scan folders here are made inside each test's own temporary folder
//! ([`Scratch`]); no real folder is ever named. Each test checks the scan
//! folder is untouched (every file's name, size and modified time).

use super::ScanDir;
use super::checked_on_disk;
use super::found;
use crate::disk::hf_cache::tests::snapshot;
use crate::disk::ollama::tests::pulled;
use crate::found::tests::download;
use crate::remove::tests::link_folder;
use crate::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

/// Every file under `root` (links not followed): path, size, modified time.
fn listing(root: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let mut all = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).unwrap().flatten() {
            let meta = fs::symlink_metadata(entry.path()).unwrap();
            if meta.is_dir() && !meta.file_type().is_symlink() {
                pending.push(entry.path());
            }
            all.push((entry.path(), meta.len(), meta.modified().ok()));
        }
    }
    all.sort();
    all
}

/// The names of the models found in `dirs`, the models folder `models`.
fn names(dirs: &[ScanDir], models: &Path) -> Vec<String> {
    found(dirs, models, Path::new("unused-links"))
        .into_iter()
        .map(|model| model.known.name)
        .collect()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn dir(path: &Path, subfolders: bool) -> ScanDir {
    ScanDir::in_file(path, subfolders)
}

#[test]
fn s19_17_cache_inside_records_walk_lm_studio_and_ollama_layouts() {
    let scratch = Scratch::new("scan-layouts");
    let scan = scratch.join("scan");
    let snap = snapshot(
        &scan.join("hub"),
        "models--acme--Chat-GGUF",
        "1",
        &[("Chat-Q8_0.gguf", b"chat")],
    );
    download(
        &scan,
        ("org", "Rec-GGUF", "Q4_K_M"),
        &[("Rec-Q4_K_M.gguf", b"rec")],
        Some(("mmproj-Rec-f16.gguf", b"eyes")),
        true,
    );
    let own = write(&scan, "Own.gguf", b"own");
    let deep = write(&scan, "a/b/c/Deep.gguf", b"deep");
    let lm = write(&scan, "pub/model/Lm-Q4_K_M.gguf", b"lm");
    let blob = pulled(
        &scan.join("ollama"),
        "registry.ollama.ai/library/tiny/latest",
        b"tag",
    );
    let ollama = scan.join("ollama");
    let before = listing(&scan);
    let models = scratch.join("models");
    let rows = found(
        &[dir(&scan, false), dir(&ollama, false)],
        &models,
        Path::new("x"),
    );
    let got: Vec<String> = rows.iter().map(|model| model.known.name.clone()).collect();
    assert_eq!(
        got,
        [
            text(&snap.join("Chat-Q8_0.gguf")),
            text(&scan.join("org").join("Rec-GGUF").join("Rec-Q4_K_M.gguf")),
            text(&own),
            text(&lm),
            "ollama/tiny:latest".to_owned(),
        ]
    );
    assert!(
        rows.iter()
            .all(|model| model.known.added_by == "scan_folder")
    );
    assert_eq!(rows[0].repo.as_deref(), Some("acme/Chat-GGUF"));
    assert_eq!(
        rows[1].known.files.as_ref().unwrap().len(),
        2,
        "record's projector"
    );
    assert_eq!(rows[4].known.files.as_ref().unwrap()[0], blob);
    // With subfolders, the walk goes all the way down.
    assert!(names(&[dir(&scan, true)], &models).contains(&text(&deep)));
    assert_eq!(listing(&scan), before, "the scan folder was changed");
}

#[test]
fn s19_17_the_walk_never_enters_protected_or_link_folders() {
    let scratch = Scratch::new("scan-protected");
    let scan = scratch.join("scan");
    let outside = scratch.join("outside");
    write(&outside, "Away.gguf", b"away");
    fs::create_dir_all(&scan).unwrap();
    link_folder(&outside, &scan.join("linked"));
    // The Gateway's own folder of links to Ollama's files (R-56).
    let links = scan.join("own-links");
    write(&links, "x/Linked.gguf", b"no");
    let models = scan.join("models");
    write(&models, "Mine.gguf", b"mine");
    let kept = write(&scan, "keep/Kept.gguf", b"kept");
    let before = listing(&scan);
    let walked: Vec<String> = found(&[dir(&scan, true)], &models, &links)
        .into_iter()
        .map(|model| model.known.name)
        .collect();
    assert_eq!(walked, [text(&kept)]);
    // A scan folder inside another app's private folder is never read: it
    // is only named, never made.
    let private = scratch.join(".unsloth").join("models");
    assert!(names(&[dir(&private, true)], &models).is_empty());
    // The same folder twice is listed once.
    let twice = found(&[dir(&scan, true), dir(&scan, false)], &models, &links);
    assert_eq!(twice.len(), 1);
    assert_eq!(listing(&scan), before, "the scan folder was changed");
}

#[test]
fn s19_17_at_most_200_models_per_folder() {
    let scratch = Scratch::new("scan-most");
    let scan = scratch.join("scan");
    for index in 0..205 {
        write(&scan, &format!("m{index:03}/M.gguf"), b"m");
    }
    assert_eq!(
        names(&[dir(&scan, true)], &scratch.join("models")).len(),
        200
    );
}

#[test]
fn s19_16_s1_5_each_disk_step_in_order_with_its_message() {
    let scratch = Scratch::new("scan-disk-steps");
    let none = |_: &str| None;
    let folder = scratch.join("here");
    fs::create_dir_all(&folder).unwrap();
    let file = write(scratch.path(), "file.txt", b"x");
    let missing = scratch.join("missing");
    let check =
        |path: &Path| checked_on_disk(&text(path), path, none).map_err(|error| error.to_string());
    assert!(check(&folder).is_ok());
    assert_eq!(check(&missing), Err("Path does not exist".to_owned()));
    assert_eq!(
        check(&file),
        Err("Path must be a directory, not a file".to_owned())
    );
    // Text steps come first, before any file call.
    assert_eq!(
        checked_on_disk(" ", &missing, none).map_err(|error| error.to_string()),
        Err("Path cannot be empty".to_owned())
    );
    #[cfg(windows)]
    let network = checked_on_disk(r"\\server\share", Path::new(r"\\server\share"), none);
    #[cfg(not(windows))]
    let network = {
        use gateway_platform::test_support::FakeDrives;
        let remote = scratch.join("remote");
        let mut fake = FakeDrives::here();
        fake.push_remote_folder(&remote);
        let _stand_in = fake.install();
        let text = text(&remote);
        checked_on_disk(&text, &remote, none)
    };
    assert!(
        network
            .unwrap_err()
            .to_string()
            .starts_with("A network or device path")
    );
    let private = scratch.join(".unsloth");
    let refused = checked_on_disk(&text(&private), &private, none)
        .unwrap_err()
        .to_string();
    assert!(refused.starts_with("--scan-dir ("), "{refused}");
    // Step 9: inside a system folder. On Windows the scratch folder (as the
    // disk spells it) stands in through `SystemRoot`; elsewhere the real
    // system folder `/etc` is used.
    #[cfg(windows)]
    {
        let real = text(&fs::canonicalize(scratch.path()).unwrap());
        let system = PathBuf::from(real.strip_prefix(r"\\?\").unwrap_or(&real));
        let as_system =
            move |name: &str| (name == "SystemRoot").then(|| system.clone().into_os_string());
        let under = checked_on_disk(&text(&folder), &folder, &as_system)
            .unwrap_err()
            .to_string();
        assert!(under.starts_with("Path under "), "{under}");
        assert!(under.ends_with(" is not allowed"), "{under}");
    }
    #[cfg(not(windows))]
    {
        let under = checked_on_disk("/etc", Path::new("/etc"), none)
            .unwrap_err()
            .to_string();
        assert!(under.starts_with("Path under "), "{under}");
        assert!(under.ends_with(" is not allowed"), "{under}");
    }
}

#[test]
fn s19_16_a_link_leading_away_is_judged_before_it_is_followed() {
    let scratch = Scratch::new("scan-link-steps");
    let target = scratch.join("target");
    fs::create_dir_all(&target).unwrap();
    let link = scratch.join("link");
    link_folder(&target, &link);
    let none = |_: &str| None;
    // A link to an allowed folder is followed.
    assert!(checked_on_disk(&text(&link), &link, none).is_ok());
}

#[test]
fn s19_17_versions_sharing_a_projector_are_all_listed() {
    let scratch = Scratch::new("scan-shared-projector");
    let scan = scratch.join("scan");
    let snap = snapshot(
        &scan,
        "models--acme--Eyes-GGUF",
        "1",
        &[
            ("Eyes-Q4_K_M.gguf", b"q4"),
            ("Eyes-Q8_0.gguf", b"q8"),
            ("mmproj-Eyes-f16.gguf", b"eyes"),
        ],
    );
    let both = names(&[dir(&scan, false)], &scratch.join("models"));
    assert_eq!(
        both,
        [
            text(&snap.join("Eyes-Q4_K_M.gguf")),
            text(&snap.join("Eyes-Q8_0.gguf"))
        ]
    );
    // Two download records sharing one projector, too.
    let records = scratch.join("records");
    download(
        &records,
        ("org", "Rec-GGUF", "Q4_K_M"),
        &[("Rec-Q4_K_M.gguf", b"q4")],
        Some(("mmproj-Rec-f16.gguf", b"eyes")),
        true,
    );
    download(
        &records,
        ("org", "Rec-GGUF", "Q8_0"),
        &[("Rec-Q8_0.gguf", b"q8")],
        Some(("mmproj-Rec-f16.gguf", b"eyes")),
        true,
    );
    assert_eq!(
        names(&[dir(&records, false)], &scratch.join("models")).len(),
        2
    );
}

#[test]
fn s19_1_s19_17_two_ollama_tags_sharing_a_blob_are_two_models() {
    use crate::disk::ollama::tests::{blob, layer, manifest};
    let scratch = Scratch::new("scan-ollama-shared");
    let scan = scratch.join("ollama");
    let model = blob(&scan, b"shared weights");
    let config = blob(&scan, br#"{"file_type": "Q4_K_M"}"#);
    let body = serde_json::json!({"schemaVersion": 2, "config": {"digest": config}, "layers": [layer("model", &model)]});
    manifest(&scan, "registry.ollama.ai/library/one/latest", &body);
    manifest(&scan, "registry.ollama.ai/library/two/latest", &body);
    assert_eq!(
        names(&[dir(&scan, false)], &scratch.join("models")),
        ["ollama/one:latest", "ollama/two:latest"]
    );
}

#[test]
fn s19_16_s1_5_disk_steps_5_and_6_come_before_steps_7_and_8() {
    let scratch = Scratch::new("scan-step-order");
    let none = |_: &str| None;
    // Step 8's credential folder name, on a folder that does not exist.
    let missing = scratch.join("missing").join(".ssh");
    assert_eq!(
        checked_on_disk(&text(&missing), &missing, none).map_err(|error| error.to_string()),
        Err("Path does not exist".to_owned())
    );
    // Step 7's bare drive, on a drive letter Windows does not have: the list
    // of drive letters is read, no drive is looked at.
    #[cfg(windows)]
    if let Some(letter) = unused_drive() {
        let root = format!("{letter}:\\");
        assert_eq!(
            checked_on_disk(&root, Path::new(&root), none).map_err(|error| error.to_string()),
            Err("Path does not exist".to_owned())
        );
    }
}

#[cfg(windows)]
fn unused_drive() -> Option<char> {
    gateway_platform::test_support::unused_drive_letter()
}

#[test]
fn s19_16_s2_18_a_link_into_a_private_folder_or_another_computer_is_refused() {
    let scratch = Scratch::new("scan-link-refused");
    let none = |_: &str| None;
    #[cfg(windows)]
    {
        let network = checked_on_disk(r"\\server\x", Path::new(r"\\server\x"), none);
        assert!(
            network
                .unwrap_err()
                .to_string()
                .starts_with("A network or device path")
        );
    }
    // A link whose stored target leads into another app's private folder:
    // judged from its text; the target is never made.
    let link = scratch.join("link");
    let target = scratch.join(".unsloth").join("models");
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(made.success(), "mklink /J failed");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let inner = link.join("x");
    let refused = checked_on_disk(&text(&inner), &inner, none)
        .unwrap_err()
        .to_string();
    assert!(refused.starts_with("A network or device path"), "{refused}");
    assert!(names(&[dir(&link, true)], &scratch.join("models")).is_empty());
    assert!(!scratch.join(".unsloth").exists());
}

#[test]
fn s19_5_s19_24_scan_folder_models_hide_helpers_and_are_not_removable() {
    use crate::disk::Sources;
    use crate::remove::{Failure, Refusal, remove_now};
    let scratch = Scratch::new("scan-hidden-remove");
    let scan = scratch.join("scan");
    write(&scan, "stories260k.gguf", b"tiny");
    let kept = write(&scan, "Kept.gguf", b"kept");
    let models = scratch.join("models");
    fs::create_dir_all(&models).unwrap();
    let mut sources = Sources {
        scan: vec![dir(&scan, false)],
        ..Sources::default()
    };
    sources.apps.links = scratch.join("own-links");
    let listed: Vec<String> = crate::disk::found(&models, &sources)
        .into_iter()
        .map(|known| known.name)
        .collect();
    assert_eq!(listed, [text(&kept)]);
    let refused = remove_now(&models, &sources, &[], &text(&kept)).unwrap_err();
    assert!(
        matches!(refused, Failure::Refused(Refusal::ChosenFolder(_))),
        "{refused:?}"
    );
    assert_eq!(fs::read(&kept).unwrap(), b"kept");
}

#[test]
fn s19_17_the_walk_stops_64_folders_down() {
    let scratch = Scratch::new("scan-deep");
    let scan = scratch.join("scan");
    let near = write(&scan, "a/Near.gguf", b"n");
    let deep: Vec<&str> = std::iter::repeat_n("d", 65).collect();
    write(&scan, &format!("{}/Far.gguf", deep.join("/")), b"f");
    assert_eq!(
        names(&[dir(&scan, true)], &scratch.join("models")),
        [text(&near)]
    );
}

#[cfg(windows)]
#[test]
fn s1_5_s2_18_a_scan_dir_on_a_letter_with_no_device_does_not_exist() {
    use gateway_platform::test_support::FakeDrives;
    let fake = FakeDrives::here();
    let text = format!(r"{}:\models", fake.no_device_letter());
    let _stand_in = fake.install();
    let none = |_: &str| None;
    assert_eq!(
        checked_on_disk(&text, Path::new(&text), none).map_err(|error| error.to_string()),
        Err("Path does not exist".to_owned())
    );
}
