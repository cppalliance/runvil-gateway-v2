//! Drive roots come from a made-up table of drives ([`FakeDrives`]); no real
//! drive is listed, asked about or looked at.

use super::{FakeDrives, Folders, Setup, inside, places};
use crate::disk::others::OtherApps;
use crate::disk::plain;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// `path` as the disk names it.
pub(crate) fn real(path: &Path) -> PathBuf {
    plain(&fs::canonicalize(path).unwrap()).unwrap()
}

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths
}

#[test]
fn s19_21_drive_roots_skip_network_drives() {
    let scratch = Scratch::new("browse-drive-roots");
    let [c, e, y, z] = ["c", "e", "y", "z"].map(|name| scratch.join(name));
    for root in [&c, &e, &y, &z] {
        fs::create_dir(root).unwrap();
    }
    let gone = scratch.join("gone");
    let mut fake = FakeDrives::new();
    fake.push_fixed('C', r"\Device\HarddiskVolume3", &c);
    fake.push_fixed('D', r"\Device\HarddiskVolume4", &gone);
    fake.push_removable('E', r"\Device\HarddiskVolume8", &e);
    fake.push_remote('Y', r"\Device\HarddiskVolume9", &y);
    fake.push_fixed('Z', r"\Device\LanmanRedirector\;Z:01\server\share", &z);
    let (drives, probe) = fake.into_probed_drives();
    assert_eq!(drives.fixed_roots(), std::slice::from_ref(&c));
    // Only the fixed drives were probed; the network drive's type was never
    // asked, the removable one never looked at.
    assert_eq!(sorted(probe.probed()), sorted(vec![c, gone]));
    assert!(!probe.asked().contains(&'Z'));
}

#[test]
fn s19_21_a_drive_root_not_answering_within_2_seconds_is_left_out() {
    let scratch = Scratch::new("browse-slow-root");
    let (c, d) = (scratch.join("c"), scratch.join("d"));
    fs::create_dir(&c).unwrap();
    fs::create_dir(&d).unwrap();
    let mut fake = FakeDrives::new();
    fake.push_fixed('C', r"\Device\HarddiskVolume3", &c);
    fake.push_fixed('D', r"\Device\HarddiskVolume4", &d);
    fake.push_slow(&d);
    let (drives, probe) = fake.into_probed_drives();
    let started = Instant::now();
    assert_eq!(drives.fixed_roots(), std::slice::from_ref(&c));
    assert!(started.elapsed() < Duration::from_millis(2_900));
    // While its first probe still runs, a slow drive is not probed again:
    // it is left out at once.
    let again = Instant::now();
    assert_eq!(drives.fixed_roots(), std::slice::from_ref(&c));
    assert!(again.elapsed() < Duration::from_millis(1_500));
    assert_eq!(sorted(probe.probed()), sorted(vec![c.clone(), c, d]));
}

#[test]
fn s19_21_s19_23_allowed_places_and_suggestions() {
    let scratch = Scratch::new("browse-allowed");
    let home = scratch.join("home");
    let hub = home.join(".cache").join("huggingface").join("hub");
    let lm = home.join(".lmstudio").join("models");
    let models = home.join("Models");
    let [scan, system, cache, ollama] =
        ["scan", "sys", "cache", "ollama"].map(|name| scratch.join(name));
    for folder in [&home, &hub, &lm, &models, &scan, &system, &cache, &ollama] {
        fs::create_dir_all(folder).unwrap();
    }
    // Named as text only, never made.
    let private = scratch.join(".unsloth").join("models");
    let setup = Setup {
        folders: Folders {
            home: home.clone(),
            drives: FakeDrives::here().into_drives(),
            list_drives: false,
        },
        cache: Some(cache.clone()),
        scan: vec![scan.clone(), private, system.clone(), scan.clone()],
        apps: OtherApps {
            lm_studio_settings: None,
            lm_studio: vec![lm.clone()],
            ollama: vec![ollama.clone(), r"\\server\models".into()],
            hermes: vec![scratch.join("hermes")],
            links: scratch.join("links"),
        },
    };
    let system_real = real(&system);
    let var = |name: &str| (name == "SystemRoot").then(|| OsString::from(&system_real));
    let found = places(&setup, &var);
    let mut expected: Vec<PathBuf> = [&home, &hub, &scan, &lm, &ollama, &models]
        .into_iter()
        .map(|path| real(path))
        .collect();
    // SystemRoot identifies a system folder only on Windows.
    if !cfg!(windows) {
        expected.insert(3, real(&system));
    }
    // Each once, as the disk names it; a system folder is not suggested.
    assert_eq!(found.suggestions, expected);
    let mut allowed = expected;
    if cfg!(windows) {
        allowed.insert(3, real(&system));
    }
    allowed.push(real(&cache));
    assert_eq!(found.allowed, allowed);
    assert!(inside(&real(&home).join("a").join("b"), &found.allowed));
    assert!(inside(&real(&cache), &found.allowed));
    assert!(!inside(&real(scratch.path()), &found.allowed));
}

#[test]
fn s19_21_a_bare_root_allows_only_itself() {
    let root = vec![PathBuf::from("/")];
    assert!(inside(Path::new("/"), &root));
    assert!(!inside(Path::new("/home"), &root));
}
