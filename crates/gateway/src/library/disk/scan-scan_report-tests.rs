//! Scan folders here are made inside each test's own temporary folder
//! ([`Scratch`]); no real folder is ever named. The walks that must hang are
//! stand-ins held by the test, never a real drive.

use super::FolderSource;
use super::ScanDir;
use super::Status;
use super::Walk;
use crate::library::Library;
use crate::library::disk::ollama::tests::pulled;
use crate::library::disk::others::OtherApps;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A library of no entries, its models folder in `scratch`, with the scan
/// folders `dirs`.
fn library(scratch: &Scratch, dirs: Vec<ScanDir>) -> Arc<Library> {
    let models = Models::new(Vec::<String>::new(), 0);
    let library = Library::new(scratch.join("models"), Vec::new(), models)
        .unwrap()
        .with_other_apps(OtherApps {
            links: scratch.join("links"),
            ..OtherApps::default()
        })
        .with_scan_dirs(dirs);
    Arc::new(library)
}

/// The report as JSON.
async fn report(library: &Arc<Library>, paths: bool, limit: Duration, walk: Walk) -> Vec<Value> {
    Arc::clone(library)
        .scan_folders_with(paths, limit, walk)
        .await
        .iter()
        .map(|folder| serde_json::to_value(folder).unwrap())
        .collect()
}

/// A stand-in walk that blocks on folders named `held` until released.
#[derive(Clone, Default)]
struct Hold {
    released: Arc<(Mutex<bool>, Condvar)>,
    /// How many walks each folder name had.
    walks: Arc<Mutex<HashMap<String, usize>>>,
    /// How many walks still run.
    running: Arc<AtomicUsize>,
}

impl Hold {
    fn walk(&self, held: &'static str) -> Walk {
        let stand_in = self.clone();
        Arc::new(move |folder: &Path, _| {
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            *stand_in
                .walks
                .lock()
                .unwrap()
                .entry(name.clone())
                .or_default() += 1;
            if name == held {
                stand_in.running.fetch_add(1, Ordering::SeqCst);
                let (lock, wake) = &*stand_in.released;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = wake.wait(released).unwrap();
                }
                stand_in.running.fetch_sub(1, Ordering::SeqCst);
            }
            Status::Ok
        })
    }

    fn walks(&self, name: &str) -> usize {
        self.walks.lock().unwrap().get(name).copied().unwrap_or(0)
    }

    fn release(&self) {
        let (lock, wake) = &*self.released;
        *lock.lock().unwrap() = true;
        wake.notify_all();
    }

    /// Releases the held walks when dropped, also when an assertion fails,
    /// so no blocked thread holds the test's end up.
    fn released_at_end(&self) -> Release {
        Release(self.clone())
    }
}

/// Releases its [`Hold`] when dropped.
struct Release(Hold);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[tokio::test]
async fn s19_18_each_status_in_the_report() {
    let scratch = Scratch::new("scan-report-statuses");
    let names = [
        "ok",
        "missing",
        "permission_denied",
        "unreadable",
        "partial",
    ];
    let dirs: Vec<ScanDir> = names
        .iter()
        .map(|name| ScanDir::in_file(&scratch.join(name), false))
        .collect();
    for name in names {
        fs::create_dir_all(scratch.join(name)).unwrap();
    }
    write(&scratch.join("partial"), "Has.gguf", b"m");
    let library = library(&scratch, dirs);
    // Each folder's status as a stand-in walk gives it, the models found
    // told to it.
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&told);
    let walk: Walk = Arc::new(move |folder: &Path, has_models| {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        heard.lock().unwrap().push((name.clone(), has_models));
        match name.as_str() {
            "ok" => Status::Ok,
            "missing" => Status::Missing,
            "permission_denied" => Status::PermissionDenied,
            "unreadable" => Status::Unreadable,
            _ => Status::Partial,
        }
    });
    let rows = report(&library, true, Duration::from_secs(10), walk).await;
    let statuses: Vec<&Value> = rows.iter().map(|row| &row["status"]).collect();
    assert_eq!(statuses, names.iter().collect::<Vec<_>>(), "{rows:?}");
    let mut told = told.lock().unwrap().clone();
    told.sort();
    assert!(told.contains(&("partial".to_owned(), true)), "{told:?}");
    assert!(told.contains(&("ok".to_owned(), false)), "{told:?}");
    // The real walk: a folder there is `ok`, one that is not `missing`.
    let real = self::library(
        &scratch,
        vec![
            ScanDir::in_file(&scratch.join("ok"), false),
            ScanDir::in_file(&scratch.join("gone"), false),
        ],
    );
    let rows: Vec<Value> = Arc::clone(&real)
        .scan_folders(true)
        .await
        .iter()
        .map(|folder| serde_json::to_value(folder).unwrap())
        .collect();
    assert_eq!(rows[0]["status"], "ok", "{rows:?}");
    assert_eq!(rows[1]["status"], "missing", "{rows:?}");
}

#[tokio::test]
async fn s19_18_models_matched_to_their_folder() {
    let scratch = Scratch::new("scan-report-models");
    let deep = scratch.join("deep");
    let top = write(&deep, "Top.gguf", b"top");
    let below = write(&deep, "x/y/Below.gguf", b"below");
    let ollama = scratch.join("ollama");
    pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tag");
    let empty = scratch.join("empty");
    fs::create_dir_all(&empty).unwrap();
    // A model in the models folder is no scan folder's.
    write(&scratch.join("models"), "Own.gguf", b"own");
    let command_line = ScanDir {
        path: empty.clone(),
        subfolders: false,
        written: "  written as given  ".trim().to_owned(),
        source: FolderSource::CommandLine,
    };
    let library = library(
        &scratch,
        vec![
            ScanDir::in_file(&deep, true),
            ScanDir::in_file(&ollama, false),
            command_line,
        ],
    );
    let rows = report(
        &library,
        true,
        Duration::from_secs(10),
        Arc::new(|_: &Path, _| Status::Ok),
    )
    .await;
    assert_eq!(
        rows,
        [
            json!({"path": text(&deep), "subfolders": true, "source": "file", "status": "ok",
                "models": [text(&top), text(&below)]}),
            json!({"path": text(&ollama), "subfolders": false, "source": "file", "status": "ok",
                "models": ["ollama/tiny:latest"]}),
            json!({"path": "written as given", "subfolders": false, "source": "command_line",
                "status": "ok", "models": []}),
        ]
    );
}

#[tokio::test]
async fn s19_18_key_callers_get_location_codes() {
    let scratch = Scratch::new("scan-report-codes");
    let folder = scratch.join("mine");
    let file = write(&folder, "Mine.gguf", b"m");
    let library = library(&scratch, vec![ScanDir::in_file(&folder, false)]);
    let ok: Walk = Arc::new(|_: &Path, _| Status::Ok);
    let cookie = report(&library, true, Duration::from_secs(10), Arc::clone(&ok)).await;
    assert_eq!(cookie[0]["models"], json!([text(&file)]));
    let key = report(&library, false, Duration::from_secs(10), ok).await;
    let code = key[0]["models"][0].as_str().unwrap();
    assert!(code.starts_with("loc:"), "{key:?}");
    assert_eq!(code, library.shown(&text(&file), false));
    assert!(!key[0]["models"].to_string().contains("Mine"), "{key:?}");
    // The folder as written, which `config` shows every caller anyway.
    assert_eq!(key[0]["path"], text(&folder));
}

#[tokio::test]
async fn s19_18_folders_not_checked_in_time_are_slow() {
    let scratch = Scratch::new("scan-report-slow");
    let first = scratch.join("first");
    fs::create_dir_all(&first).unwrap();
    let held = scratch.join("held");
    let model = write(&held, "Held.gguf", b"h");
    let library = library(
        &scratch,
        vec![
            ScanDir::in_file(&first, false),
            ScanDir::in_file(&held, false),
        ],
    );
    let stand_in = Hold::default();
    let _release = stand_in.released_at_end();
    // A limit the trivial first walk always meets, even on a loaded
    // computer; only the second walk is held.
    let began = Instant::now();
    let rows = report(
        &library,
        true,
        Duration::from_secs(2),
        stand_in.walk("held"),
    )
    .await;
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(rows[0]["status"], "ok", "{rows:?}");
    assert_eq!(rows[1]["status"], "slow", "{rows:?}");
    // Its models are the library's, listed all the same.
    assert_eq!(rows[1]["models"], json!([text(&model)]));
}

#[tokio::test]
async fn s19_18_one_walk_per_folder_at_a_time() {
    let scratch = Scratch::new("scan-report-one-walk");
    let other = scratch.join("other");
    let held = scratch.join("held");
    fs::create_dir_all(&other).unwrap();
    fs::create_dir_all(&held).unwrap();
    let library = library(
        &scratch,
        vec![
            ScanDir::in_file(&other, false),
            ScanDir::in_file(&held, false),
        ],
    );
    let stand_in = Hold::default();
    let _release = stand_in.released_at_end();
    let first = report(
        &library,
        true,
        Duration::from_secs(2),
        stand_in.walk("held"),
    )
    .await;
    assert_eq!(first[1]["status"], "slow", "{first:?}");
    // The held walk still runs: the second report starts no other walk of
    // that folder, which reads `slow` at once.
    let began = Instant::now();
    let second = report(
        &library,
        true,
        Duration::from_secs(5),
        stand_in.walk("held"),
    )
    .await;
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    assert_eq!(second[0]["status"], "ok", "{second:?}");
    assert_eq!(second[1]["status"], "slow", "{second:?}");
    assert_eq!(stand_in.walks("held"), 1);
    assert_eq!(stand_in.walks("other"), 2);
    // Once the walk ends, the folder is walked again.
    stand_in.release();
    let freed = Instant::now() + Duration::from_secs(10);
    while (stand_in.running.load(Ordering::SeqCst) > 0
        || !library.walks.running.lock().unwrap().is_empty())
        && Instant::now() < freed
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let third = report(
        &library,
        true,
        Duration::from_secs(5),
        stand_in.walk("held"),
    )
    .await;
    assert_eq!(third[1]["status"], "ok", "{third:?}");
    assert_eq!(stand_in.walks("held"), 2);
}

#[tokio::test]
async fn s19_18_the_same_folder_twice_shares_one_walk() {
    let scratch = Scratch::new("scan-report-twice");
    let folder = scratch.join("Twice");
    let file = write(&folder, "Twice.gguf", b"t");
    // The same folder again, written the same way, and (on Windows, where
    // letter case is ignored) in other letters.
    let mut dirs = vec![
        ScanDir::in_file(&folder, false),
        ScanDir::in_file(&folder, false),
    ];
    if cfg!(windows) {
        dirs.push(ScanDir::in_file(&scratch.join("TWICE"), false));
    }
    let count = dirs.len();
    let library = library(&scratch, dirs);
    let stand_in = Hold::default();
    let _release = stand_in.released_at_end();
    let rows = report(
        &library,
        true,
        Duration::from_secs(5),
        stand_in.walk("not-held"),
    )
    .await;
    assert_eq!(rows.len(), count);
    for row in &rows {
        assert_eq!(row["status"], "ok", "{rows:?}");
        assert_eq!(row["models"], json!([text(&file)]), "{rows:?}");
    }
    let walks: usize = stand_in.walks.lock().unwrap().values().sum();
    assert_eq!(walks, 1);
}

#[tokio::test]
async fn s19_18_s19_17_subfolders_off_lists_no_model_below() {
    let scratch = Scratch::new("scan-report-switch");
    let flat = scratch.join("flat");
    let top = write(&flat, "Top.gguf", b"top");
    // A scan folder of its own deep inside the first (below the two levels
    // the first's own look reaches for LM Studio's layout, S-19.17), whose
    // model the first, without subfolders, does not hold.
    let inner = flat.join("a").join("b").join("inner");
    let below = write(&inner, "Below.gguf", b"below");
    // With subfolders, the folder holds every model below it.
    let deep = scratch.join("deep");
    let deep_top = write(&deep, "DeepTop.gguf", b"dt");
    let nested = deep.join("nested");
    let deep_below = write(&nested, "DeepBelow.gguf", b"db");
    let library = library(
        &scratch,
        vec![
            ScanDir::in_file(&flat, false),
            ScanDir::in_file(&inner, false),
            ScanDir::in_file(&deep, true),
            ScanDir::in_file(&nested, false),
        ],
    );
    let rows = report(
        &library,
        true,
        Duration::from_secs(10),
        Arc::new(|_: &Path, _| Status::Ok),
    )
    .await;
    let models: Vec<&Value> = rows.iter().map(|row| &row["models"]).collect();
    assert_eq!(
        models,
        [
            &json!([text(&top)]),
            &json!([text(&below)]),
            &json!([text(&deep_top), text(&deep_below)]),
            &json!([text(&deep_below)]),
        ]
    );
}
