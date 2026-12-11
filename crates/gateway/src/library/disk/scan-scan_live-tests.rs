//! Scan folders changed by an apply (S-19.15, S-19.2). Every folder is made
//! inside the test's own temporary folder ([`Scratch`]); no real folder is
//! ever named, and no file in a scan folder is ever changed.

use super::FolderSource;
use super::ScanDir;
use crate::library::Library;
use crate::library::disk::others::OtherApps;
use crate::llama::models::Fields;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::scratch::Scratch;
use crate::llama::template_check::Thinking;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// Writes `bytes` at `name` in `folder`; the file.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let file = folder.join(name);
    fs::write(&file, bytes).unwrap();
    file
}

/// A library of no entries, its models folder in `scratch`, with the scan
/// folders `dirs`; and its models' states.
fn library(scratch: &Scratch, dirs: Vec<ScanDir>) -> (Arc<Library>, Models) {
    let models = Models::new(Vec::<String>::new(), 0);
    let library = Library::new(scratch.join("models"), Vec::new(), models.clone())
        .unwrap()
        .with_other_apps(OtherApps {
            links: scratch.join("links"),
            ..OtherApps::default()
        })
        .with_scan_dirs(dirs);
    (Arc::new(library), models)
}

/// The name the library gives the model whose file name ends with `end`.
fn named(library: &Library, end: &str) -> Option<String> {
    library
        .last_names()
        .into_iter()
        .find(|name| name.ends_with(end))
}

fn command_line(path: &Path) -> ScanDir {
    ScanDir {
        path: path.to_path_buf(),
        subfolders: false,
        written: path.to_string_lossy().into_owned(),
        source: FolderSource::CommandLine,
    }
}

fn listing() -> Listing {
    Listing {
        context: Some(4096),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: crate::llama::models::FileFacts::default(),
    }
}

fn upstream() -> Upstream {
    Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

#[test]
fn s19_15_apply_adds_and_drops_scan_folder_models() {
    let scratch = Scratch::new("scan-live-apply");
    let old = scratch.join("old");
    let old_file = write(&old, "Old-Q4_K_M.gguf", b"old");
    let new = scratch.join("new");
    let new_file = write(&new, "New-Q4_K_M.gguf", b"new");
    let run = scratch.join("run");
    write(&run, "Run-Q4_K_M.gguf", b"run");
    let (library, _models) = library(
        &scratch,
        vec![ScanDir::in_file(&old, false), command_line(&run)],
    );
    library.update_now();
    assert!(named(&library, "Old-Q4_K_M.gguf").is_some());
    assert!(named(&library, "New-Q4_K_M.gguf").is_none());
    // The apply: `old` removed, `new` added; `--scan-dir` kept after it.
    assert!(library.set_file_scan_dirs(vec![ScanDir::in_file(&new, false)]));
    let dirs = library.scan_dirs();
    let paths: Vec<&Path> = dirs.iter().map(|dir| dir.path.as_path()).collect();
    assert_eq!(paths, [new.as_path(), run.as_path()]);
    library.update_now();
    assert!(named(&library, "Old-Q4_K_M.gguf").is_none());
    assert!(named(&library, "New-Q4_K_M.gguf").is_some());
    assert!(named(&library, "Run-Q4_K_M.gguf").is_some());
    // The same list again changes nothing.
    assert!(!library.set_file_scan_dirs(vec![ScanDir::in_file(&new, false)]));
    // No file in any folder is touched.
    assert_eq!(fs::read(&old_file).unwrap(), b"old");
    assert_eq!(fs::read(&new_file).unwrap(), b"new");
}

#[test]
fn s19_15_s1_5_a_scan_dir_folder_also_in_the_file_stays_when_the_file_drops_it() {
    let scratch = Scratch::new("scan-live-both");
    let both = scratch.join("both");
    write(&both, "Both-Q4_K_M.gguf", b"both");
    // Named in the file and with `--scan-dir`: listed once, the file's.
    let (library, _models) = library(
        &scratch,
        vec![ScanDir::in_file(&both, false), command_line(&both)],
    );
    let dirs = library.scan_dirs();
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].source, FolderSource::File);
    // The file drops it: the `--scan-dir` one stays for this run.
    assert!(library.set_file_scan_dirs(Vec::new()));
    let dirs = library.scan_dirs();
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].source, FolderSource::CommandLine);
    library.update_now();
    assert!(named(&library, "Both-Q4_K_M.gguf").is_some());
}

#[tokio::test]
async fn s19_15_removed_folder_model_unloaded_once_idle() {
    let scratch = Scratch::new("scan-live-unload");
    let old = scratch.join("old");
    write(&old, "Busy-Q4_K_M.gguf", b"busy");
    write(&old, "Idle-Q4_K_M.gguf", b"idle");
    let (library, models) = library(&scratch, vec![ScanDir::in_file(&old, false)]);
    library.update_now();
    let busy = named(&library, "Busy-Q4_K_M.gguf").unwrap();
    let idle = named(&library, "Idle-Q4_K_M.gguf").unwrap();
    for name in [&busy, &idle] {
        assert!(models.ready(name, listing(), upstream()));
    }
    let request = models.request(&busy);
    assert!(library.set_file_scan_dirs(Vec::new()));
    let following = tokio::spawn(Arc::clone(&library).follow_scan_change());
    // The idle one is unloaded and gone at once; the busy one stays, ready.
    let started = Instant::now();
    while named(&library, "Idle-Q4_K_M.gguf").is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "idle still listed"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        models.state(&idle).map(|(state, _)| state),
        Some(State::Unloaded)
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        models.state(&busy).map(|(state, _)| state),
        Some(State::Ready)
    );
    assert!(named(&library, "Busy-Q4_K_M.gguf").is_some());
    assert!(!following.is_finished());
    // Once it answers nothing, it is unloaded and gone, with no other call.
    drop(request);
    tokio::time::timeout(Duration::from_secs(10), following)
        .await
        .expect("the follow-up did not end once the model was idle")
        .unwrap();
    assert_eq!(
        models.state(&busy).map(|(state, _)| state),
        Some(State::Unloaded)
    );
    assert!(named(&library, "Busy-Q4_K_M.gguf").is_none());
    assert!(old.join("Busy-Q4_K_M.gguf").exists());
}

#[tokio::test]
async fn s19_15_a_model_still_reached_through_another_scan_folder_stays_loaded() {
    let scratch = Scratch::new("scan-live-two-ways");
    let parent = scratch.join("parent");
    let child = parent.join("child");
    write(&child, "Kept-Q4_K_M.gguf", b"kept");
    let (library, models) = library(
        &scratch,
        vec![
            ScanDir::in_file(&parent, true),
            ScanDir::in_file(&child, false),
        ],
    );
    library.update_now();
    let kept = named(&library, "Kept-Q4_K_M.gguf").unwrap();
    assert!(models.ready(&kept, listing(), upstream()));
    // The child folder is removed at apply; the parent still reaches the file.
    assert!(library.set_file_scan_dirs(vec![ScanDir::in_file(&parent, true)]));
    tokio::time::timeout(
        Duration::from_secs(10),
        Arc::clone(&library).follow_scan_change(),
    )
    .await
    .expect("the follow-up did not end");
    assert_eq!(
        models.state(&kept).map(|(state, _)| state),
        Some(State::Ready)
    );
    assert_eq!(named(&library, "Kept-Q4_K_M.gguf"), Some(kept));
    assert!(child.join("Kept-Q4_K_M.gguf").exists());
}
