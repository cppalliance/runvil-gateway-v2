//! Drive roots come from a made-up table of drives ([`Fake`]); no real
//! drive is listed, asked about or looked at (PLAN-22.md question 2).

use super::FIXED;
use super::Fake;
use super::Folders;
use super::REMOTE;
use super::REMOVABLE;
use super::Setup;
use super::Table;
use super::drive_roots;
use super::inside;
use super::places;
use crate::library::disk::others::OtherApps;
use crate::library::disk::plain;
use crate::llama::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// `path` as the disk names it.
pub(crate) fn real(path: &Path) -> PathBuf {
    plain(&fs::canonicalize(path).unwrap()).unwrap()
}

/// A made-up drive whose root is `root`.
fn drive(
    letter: char,
    target: &str,
    kind: u32,
    root: &Path,
) -> (char, Option<String>, u32, PathBuf) {
    (letter, Some(target.to_owned()), kind, root.to_path_buf())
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
    let fake = Arc::new(Fake {
        drives: vec![
            drive('C', r"\Device\HarddiskVolume3", FIXED, &c),
            drive('D', r"\Device\HarddiskVolume4", FIXED, &gone),
            drive('E', r"\Device\HarddiskVolume8", REMOVABLE, &e),
            drive('Y', r"\Device\HarddiskVolume9", REMOTE, &y),
            drive(
                'Z',
                r"\Device\LanmanRedirector\;Z:01\server\share",
                FIXED,
                &z,
            ),
        ],
        ..Fake::default()
    });
    let table: Arc<dyn Table> = fake.clone();
    assert_eq!(drive_roots(&table), std::slice::from_ref(&c));
    // Only the fixed drives were probed; the network drive's type was never
    // asked, the removable one never looked at.
    let probed = fake.probed.lock().unwrap().clone();
    assert_eq!(sorted(probed), sorted(vec![c, gone]));
    assert!(!fake.asked.lock().unwrap().contains(&'Z'));
}

#[test]
fn s19_21_a_drive_root_not_answering_within_2_seconds_is_left_out() {
    let scratch = Scratch::new("browse-slow-root");
    let (c, d) = (scratch.join("c"), scratch.join("d"));
    fs::create_dir(&c).unwrap();
    fs::create_dir(&d).unwrap();
    let fake = Fake {
        drives: vec![
            drive('C', r"\Device\HarddiskVolume3", FIXED, &c),
            drive('D', r"\Device\HarddiskVolume4", FIXED, &d),
        ],
        slow: vec![d.clone()],
        ..Fake::default()
    };
    let fake = Arc::new(fake);
    let table: Arc<dyn Table> = fake.clone();
    let started = Instant::now();
    assert_eq!(drive_roots(&table), std::slice::from_ref(&c));
    assert!(started.elapsed() < Duration::from_millis(2_900));
    // While its first probe still runs, a slow drive is not probed again:
    // it is left out at once.
    let again = Instant::now();
    assert_eq!(drive_roots(&table), std::slice::from_ref(&c));
    assert!(again.elapsed() < Duration::from_millis(1_500));
    let probed = fake.probed.lock().unwrap().clone();
    assert_eq!(sorted(probed), sorted(vec![c.clone(), c, d]));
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
    // Named as text only, never made (PLAN-22.md question 3).
    let private = scratch.join(".unsloth").join("models");
    let setup = Setup {
        folders: Folders {
            home: home.clone(),
            drives: Arc::new(Fake::here()),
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
    let expected: Vec<PathBuf> = [&home, &hub, &scan, &lm, &ollama, &models]
        .into_iter()
        .map(|path| real(path))
        .collect();
    // Each once, as the disk names it; a system folder is not suggested.
    assert_eq!(found.suggestions, expected);
    let mut allowed = expected;
    allowed.insert(3, real(&system));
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
