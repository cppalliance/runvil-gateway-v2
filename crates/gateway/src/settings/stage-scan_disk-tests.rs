//! S-19.16's steps on disk in a staged edit: only for a folder the edit
//! adds or changes against `gateway.toml` on disk, bounded in time. Every
//! folder is made inside the test's own temporary folder; the folder that
//! must hang is a stand-in held by the test, never a real drive.

use super::Check;
use super::Place;
use super::Refusal;
use super::problems_with;
use super::tests::BASE;
use super::tests::Home;
use super::tests::base;
use serde_json::json;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The messages of a refusal's problems.
fn messages(refusal: Result<Vec<PathBuf>, Refusal>) -> Vec<String> {
    match refusal {
        Err(Refusal::Rejected(refused)) => refused
            .errors
            .into_iter()
            .map(|item| item.message)
            .collect(),
        other => panic!("not refused with a list: {other:?}"),
    }
}

/// [`BASE`] with `[local] scan_dirs` listing `folders`.
fn written(folders: &[&Path]) -> String {
    let list: Vec<String> = folders
        .iter()
        .map(|folder| format!("\"{}\"", text(folder).replace('\\', "/")))
        .collect();
    format!("{BASE}scan_dirs = [{}]\n", list.join(", "))
}

#[test]
fn s19_16_staged_disk_steps_only_for_added_or_changed() {
    let home = Home::new("s19_16_disk_steps", BASE);
    let root = home.scratch.path().to_path_buf();
    // Saved in the settings file, never made: kept, never looked at again.
    let saved_missing = root.join("saved-missing");
    fs::write(&home.settings_file, written(&[saved_missing.as_path()])).unwrap();
    let new_missing = root.join("new-missing");
    let file = root.join("a-file.gguf");
    fs::write(&file, b"x").unwrap();
    let new_ok = root.join("new-ok");
    fs::create_dir(&new_ok).unwrap();
    let mut config = base(1);
    let twice = if cfg!(windows) {
        text(&new_missing).to_uppercase()
    } else {
        text(&new_missing)
    };
    config["local"]["scan_dirs"] = json!([
        text(&saved_missing),
        text(&new_missing),
        text(&file),
        {"path": text(&new_ok), "subfolders": true},
        twice,
    ]);
    let found = messages(home.stage(&config));
    let missing = format!(
        "local.scan_dirs ({}): Path does not exist",
        text(&new_missing)
    );
    let not_folder = format!(
        "local.scan_dirs ({}): Path must be a directory, not a file",
        text(&file)
    );
    assert!(found.contains(&missing), "{found:?}");
    assert!(found.contains(&not_folder), "{found:?}");
    // The same folder twice is said once; the saved one and the good one
    // are not refused.
    let about_scan: Vec<&String> = found
        .iter()
        .filter(|message| message.starts_with("local.scan_dirs"))
        .collect();
    assert_eq!(about_scan.len(), 2, "{found:?}");
    assert!(!home.next().exists());
    // Without the bad ones, it is staged, the saved missing folder kept.
    config["local"]["scan_dirs"] = json!([text(&saved_missing), text(&new_ok)]);
    home.stage(&config).unwrap();
    let staged = fs::read_to_string(home.next()).unwrap();
    assert!(staged.contains("saved-missing"), "{staged}");
    assert!(!saved_missing.exists());
    drop(home.scratch);
}

#[test]
fn s19_16_saved_missing_folder_is_kept_when_staging_others() {
    let home = Home::new("s19_16_saved_missing", BASE);
    let saved_missing = home.scratch.join("unplugged");
    fs::write(&home.settings_file, written(&[saved_missing.as_path()])).unwrap();
    let mut config = base(2);
    config["local"]["scan_dirs"] = json!([text(&saved_missing).replace('\\', "/")]);
    home.stage(&config).unwrap();
    assert!(home.next().exists());
    assert!(!saved_missing.exists());
    drop(home.scratch);
}

/// A check that blocks until the test lets it go, counting its calls.
struct Held {
    released: Mutex<bool>,
    wake: Condvar,
    calls: Mutex<usize>,
}

impl Held {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            released: Mutex::new(false),
            wake: Condvar::new(),
            calls: Mutex::new(0),
        })
    }

    fn check(self: &Arc<Self>) -> Check {
        let held = Arc::clone(self);
        Arc::new(move |_: &str, placed: &Path| {
            *held.calls.lock().unwrap() += 1;
            let mut released = held.released.lock().unwrap();
            while !*released {
                released = held.wake.wait(released).unwrap();
            }
            Ok(placed.to_path_buf())
        })
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.wake.notify_all();
    }
}

/// Lets the held check go when dropped, also when an assertion fails.
struct Release(Arc<Held>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn s19_16_staged_disk_steps_are_bounded_on_a_slow_drive() {
    let home = Home::new("s19_16_slow_drive", BASE);
    let sleeping = home.scratch.join("sleeping-drive");
    let disk: toml::Table = BASE.parse().unwrap();
    let staged: toml::Table = written(&[sleeping.as_path()]).parse().unwrap();
    let none = |_: &str| None::<String>;
    let none_os = |_: &str| None::<OsString>;
    let place = Place {
        settings_file: &home.settings_file,
        store: &home.store,
        places: &home.places,
        var: &none,
        var_os: &none_os,
        deadline: None,
    };
    let held = Held::new();
    let _release = Release(Arc::clone(&held));
    let started = Instant::now();
    let found = problems_with(
        &place,
        &staged,
        &disk,
        Duration::from_secs(1),
        &held.check(),
    );
    let waited = started.elapsed();
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    let messages: Vec<&str> = found
        .iter()
        .map(|problem| problem.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [format!(
            "local.scan_dirs ({}): Path is not readable",
            text(&sleeping).replace('\\', "/")
        )]
    );
    // While the first check still hangs, a second staging answers at once
    // and starts no second check of the folder.
    let started = Instant::now();
    let again = problems_with(
        &place,
        &staged,
        &disk,
        Duration::from_secs(3),
        &held.check(),
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(again.len(), 1);
    assert_eq!(*held.calls.lock().unwrap(), 1);
    drop(home.scratch);
}
