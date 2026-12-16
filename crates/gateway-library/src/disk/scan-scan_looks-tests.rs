//! Scan folders here are made inside each test's own temporary folder
//! ([`Scratch`]); no real folder is ever named. The looks and walks that
//! must hang are stand-ins held by the test, never a real drive; each test
//! lets them go when it ends, also when an assertion fails.

use super::Folder;
use super::LookFn;
use super::Looks;
use super::ScanDir;
use super::Status;
use super::WALK_WAIT;
use super::Walk;
use super::look;
use crate::disk::others::OtherApps;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
type Library = crate::Library<Models>;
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
/// A limit the trivial looks always meet, even on a loaded computer.
const LIMIT: Duration = Duration::from_secs(2);

/// Writes `bytes` at `name` in `folder`; the file.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let file = folder.join(name);
    fs::write(&file, bytes).unwrap();
    file
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A library of no entries, its models folder in `scratch`, with the scan
/// folders `dirs` looked at by `looks`.
fn library(scratch: &Scratch, dirs: &[&Path], looks: Looks) -> Arc<Library> {
    let models = Models::new(Vec::<String>::new(), 0);
    let library = Library::new(scratch.join("models"), Vec::new(), models)
        .unwrap()
        .with_other_apps(OtherApps {
            links: scratch.join("links"),
            ..OtherApps::default()
        })
        .with_scan_dirs(
            dirs.iter()
                .map(|dir| ScanDir::in_file(dir, false))
                .collect(),
        )
        .with_scan_looks(looks);
    Arc::new(library)
}

/// The library's model names, as `GET /admin/library` lists them.
async fn names(library: &Arc<Library>) -> Vec<String> {
    Arc::clone(library).rows(true).await.unwrap();
    library.last_names()
}

/// The scan folders' report, each status worked out by `walk`.
async fn report(library: &Arc<Library>, walk: Walk) -> Vec<Folder> {
    Arc::clone(library)
        .scan_folders_with(true, WALK_WAIT, walk)
        .await
}

/// A stand-in that holds the looks and walks of one folder while held.
#[derive(Clone, Default)]
struct Gate {
    /// Whether the folder's looks and walks are held now.
    held: Arc<(Mutex<bool>, Condvar)>,
    /// How many looks each folder name had.
    looks: Arc<Mutex<HashMap<String, usize>>>,
    /// How many walks each folder name had.
    walks: Arc<Mutex<HashMap<String, usize>>>,
    /// How many looks or walks are held now.
    waiting: Arc<AtomicUsize>,
}

/// Lets the held looks and walks go when dropped.
struct Release(Gate);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.hold(false);
    }
}

/// The folder's name.
fn name_of(folder: &Path) -> String {
    folder.file_name().unwrap().to_string_lossy().into_owned()
}

impl Gate {
    fn hold(&self, on: bool) {
        let (held, changed) = &*self.held;
        *held.lock().unwrap() = on;
        changed.notify_all();
    }

    fn released_at_end(&self) -> Release {
        Release(self.clone())
    }

    /// Waits while held, if `name` is the folder held.
    fn pass(&self, name: &str, folder: &str) {
        if name != folder {
            return;
        }
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let (held, changed) = &*self.held;
        let mut on = held.lock().unwrap();
        while *on {
            on = changed.wait(on).unwrap();
        }
        drop(on);
        self.waiting.fetch_sub(1, Ordering::SeqCst);
    }

    /// The real look, held first for the folder named `folder`.
    fn look(&self, folder: &'static str) -> LookFn {
        let gate = self.clone();
        Arc::new(move |dir: &ScanDir, models: &Path, links: &Path| {
            let name = name_of(&dir.path);
            *gate.looks.lock().unwrap().entry(name.clone()).or_default() += 1;
            gate.pass(&name, folder);
            look(dir, models, links)
        })
    }

    /// A walk that finds every folder OK, held first for `folder`.
    fn walk(&self, folder: &'static str) -> Walk {
        let gate = self.clone();
        Arc::new(move |path: &Path, _| {
            let name = name_of(path);
            *gate.walks.lock().unwrap().entry(name.clone()).or_default() += 1;
            gate.pass(&name, folder);
            Status::Ok
        })
    }

    fn looks(&self, name: &str) -> usize {
        self.looks.lock().unwrap().get(name).copied().unwrap_or(0)
    }

    fn walks(&self, name: &str) -> usize {
        self.walks.lock().unwrap().get(name).copied().unwrap_or(0)
    }
}

/// Waits (at most 10 seconds) until nothing is held and `folder` is no
/// longer given up.
fn settled(gate: &Gate, library: &Library, folder: &Path) {
    let until = Instant::now() + Duration::from_secs(10);
    while (gate.waiting.load(Ordering::SeqCst) > 0 || library.sources.looks.slow(folder))
        && Instant::now() < until
    {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn s19_41_a_slow_folder_is_given_up_and_reported_slow() {
    let scratch = Scratch::new("scan-looks-slow");
    let quick = scratch.join("quick");
    let held = scratch.join("held");
    let quick_model = write(&quick, "Quick.gguf", b"q");
    write(&held, "Held.gguf", b"h");
    let gate = Gate::default();
    let _release = gate.released_at_end();
    gate.hold(true);
    let library = library(
        &scratch,
        &[&quick, &held],
        Looks::new(LIMIT, gate.look("held")),
    );
    // The library answers once the held folder's limit has passed, well
    // within its own 10 seconds, with the other folder's models.
    let began = Instant::now();
    assert_eq!(names(&library).await, [text(&quick_model)]);
    let took = began.elapsed();
    assert!(took >= LIMIT, "{took:?}");
    assert!(took < Duration::from_secs(8), "{took:?}");
    // The report: the held folder reads `slow` without being walked, the
    // other as its walk found it.
    let rows = report(&library, gate.walk("none")).await;
    assert_eq!(rows[0].status, Status::Ok, "{rows:?}");
    assert_eq!(rows[1].status, Status::Slow, "{rows:?}");
    assert!(rows[1].models.is_empty(), "{rows:?}");
    assert_eq!(gate.walks("held"), 0);
    assert_eq!(gate.walks("quick"), 1);
    // The held look still runs: no other look of that folder starts, so
    // stuck looks never pile up; the other folder is looked at each time.
    // The folder already reads `slow`, so the listing answers at once with
    // what it had, without waiting its limit again.
    let again = Instant::now();
    assert_eq!(names(&library).await, [text(&quick_model)]);
    let took = again.elapsed();
    assert!(took < LIMIT / 2, "{took:?}");
    assert_eq!(gate.looks("held"), 1);
    assert_eq!(gate.looks("quick"), 3);
}

#[tokio::test]
async fn s19_41_last_status_kept_between_scans() {
    let scratch = Scratch::new("scan-looks-kept");
    let held = scratch.join("held");
    let model = write(&held, "Held.gguf", b"h");
    let gate = Gate::default();
    let _release = gate.released_at_end();
    let library = library(&scratch, &[&held], Looks::new(LIMIT, gate.look("held")));
    assert_eq!(names(&library).await, [text(&model)]);
    let rows = report(&library, gate.walk("none")).await;
    assert_eq!(rows[0].status, Status::Ok, "{rows:?}");
    assert_eq!(rows[0].models, [text(&model)]);
    // The drive falls asleep: its models are kept from the last look, so
    // they stay listed (and loaded), and the folder reads `slow`.
    gate.hold(true);
    assert_eq!(names(&library).await, [text(&model)]);
    let rows = report(&library, gate.walk("none")).await;
    assert_eq!(rows[0].status, Status::Slow, "{rows:?}");
    assert_eq!(rows[0].models, [text(&model)]);
    // The drive wakes up: once the look ends, the folder is as it is again.
    gate.hold(false);
    settled(&gate, &library, &held);
    let rows = report(&library, gate.walk("none")).await;
    assert_eq!(rows[0].status, Status::Ok, "{rows:?}");
    assert_eq!(rows[0].models, [text(&model)]);
}

#[tokio::test]
async fn s19_41_the_status_walk_has_the_folder_limit() {
    let scratch = Scratch::new("scan-looks-walk");
    let held = scratch.join("held");
    write(&held, "Held.gguf", b"h");
    let gate = Gate::default();
    let _release = gate.released_at_end();
    gate.hold(true);
    // Only the walk is held; the report's own bound is 10 seconds.
    let library = library(&scratch, &[&held], Looks::new(LIMIT, gate.look("none")));
    let began = Instant::now();
    let rows = report(&library, gate.walk("held")).await;
    let took = began.elapsed();
    assert!(took < Duration::from_secs(8), "{took:?}");
    assert_eq!(rows[0].status, Status::Slow, "{rows:?}");
}
