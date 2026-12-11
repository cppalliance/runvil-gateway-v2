//! The computer and its cards: `GET /admin/system` (S-12.10), for the
//! page's title bar (S-20.8). Its route is in [`routes`].
//!
//! The processor, memory and drives are read through `windows-sys`
//! ([`machine`]); the free disk space is the drive with the least of it
//! among the program's own folders (`disk`); the cards come from the
//! model server program's device list ([`cards`]), detected again when the
//! last detection ended over 5 seconds ago or was of another program
//! (S-12.9).
//!
//! A detection runs by itself, apart from the requests: every request
//! while it runs shares it, a request that is dropped leaves it running,
//! and a request waits for it at most [`WAIT`], so a hung graphics driver
//! never keeps an answer past Workshop's 30-second limit (C-8.4).

pub(crate) mod cards;
pub(crate) mod hardware;
mod machine;
pub(crate) mod nvidia;
mod routes;

use self::cards::Card;
use self::cards::Listed;
use self::machine::Cpu;
use self::machine::Disk;
use self::machine::Ram;
use self::machine::SystemDrives;
use crate::startup::places::Places;
use schemars::JsonSchema;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::watch;
/// How old a card detection may be and still be used (S-12.9).
pub(crate) const FRESH: Duration = Duration::from_secs(5);

/// How long a request waits for a detection under way before it answers
/// without the cards.
pub(crate) const WAIT: Duration = Duration::from_secs(6);

/// `gpu_note` while a detection is still under way after [`WAIT`].
pub(crate) const STILL_RUNNING: &str = "llama-server --list-devices has not answered yet";

/// The download source in effect (S-18): the MVP downloads only from
/// Hugging Face.
const HUB: &str = "huggingface";

/// The cards found, and how (S-12.10's `gpu_*` fields).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    /// The model server's build (S-12.1).
    backend: &'static str,
    /// The tool that gave the list: `list-devices` or `none`.
    source: &'static str,
    /// Why the tool did not answer, if it did not.
    note: Option<String>,
    /// The cards (S-12.9).
    cards: Vec<Card>,
}

/// One finished detection: what it was of, when it ended, what it found.
#[derive(Debug)]
struct Detection {
    program: PathBuf,
    ended: Instant,
    found: Found,
}

/// The last finished detection and the one under way, if any.
#[derive(Debug, Default)]
struct Detections {
    last: Option<Detection>,
    running: Option<(PathBuf, watch::Receiver<Option<Found>>)>,
}

/// `GET /admin/system`'s body (S-12.10).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "SystemReport")]
pub(crate) struct Report {
    cpu: Cpu,
    ram: Option<Ram>,
    disk: Disk,
    gpu_backend: &'static str,
    gpu_source: &'static str,
    gpu_note: Option<String>,
    gpus: Vec<Card>,
    hub: &'static str,
}

/// The system area's state: the folders it measures, the model server
/// program in use, and the card detections.
#[derive(Debug)]
pub(crate) struct System {
    folders: Vec<PathBuf>,
    program: Mutex<Option<PathBuf>>,
    detections: Arc<Mutex<Detections>>,
}

/// The program's own folders whose drives are measured (S-12.10), in
/// order: the models folder, the llama.cpp folder and the download folder
/// beside it, the runtime folder and the logs folder.
pub(crate) fn folders(places: &Places) -> Vec<PathBuf> {
    vec![
        places.models_dir.clone(),
        places.llama_dir.clone(),
        places.llama_work_dir("download"),
        places.runtime_dir.clone(),
        places.logs_dir.clone(),
    ]
}

/// The space free to this user, in bytes, on the drive of `folder` at
/// itself or its nearest existing parent (S-18.20), as `GET /admin/system`
/// reads drives; `None` when it cannot be read.
pub(crate) fn free_space(folder: &std::path::Path) -> Option<u64> {
    use self::machine::Drives as _;
    let located = self::machine::locate(folder)?;
    let mount = SystemDrives.mount_point(&located)?;
    SystemDrives
        .space(&mount)
        .map(|(total, free)| free.min(total))
}

/// The size of the drive holding the folder `folder` (at itself or its
/// nearest existing parent) and the space free to this user, in bytes, as
/// [`free_space`] reads drives (S-19.36); `None` when they cannot be read.
/// The caller judges the folder before it is touched.
pub(crate) fn drive_space(folder: &std::path::Path) -> Option<(u64, u64)> {
    use self::machine::Drives as _;
    let located = self::machine::locate(folder)?;
    let mount = SystemDrives.mount_point(&located)?;
    SystemDrives
        .space(&mount)
        .map(|(total, free)| (total, free.min(total)))
}

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl System {
    /// The state for `folders` (see [`folders`]), with no model server
    /// program known yet.
    pub(crate) fn new(folders: Vec<PathBuf>) -> Self {
        Self {
            folders,
            program: Mutex::new(None),
            detections: Arc::new(Mutex::new(Detections::default())),
        }
    }

    /// Records the model server program in use, once start-up has found
    /// it (S-13.1), or that there is none.
    pub(crate) fn use_program(&self, program: Option<PathBuf>) {
        *locked(&self.program) = program;
    }

    /// The report; `paths` says whether the caller may see folders (the
    /// sign-in cookie may, the key may not, S-3.9). The computer's own
    /// readings are made while the cards are found.
    pub(crate) async fn report(&self, paths: bool) -> Report {
        let folders = self.folders.clone();
        let reading = tokio::task::spawn_blocking(move || {
            (
                self::machine::cpu(),
                self::machine::ram(),
                self::machine::reading(&folders, &SystemDrives),
            )
        });
        let (found, read) = tokio::join!(self.cards(), reading);
        let (cpu, ram, disk) = read.unwrap_or((
            Cpu {
                logical_cores: None,
                physical_cores: None,
            },
            None,
            Disk::UNKNOWN,
        ));
        Report {
            cpu,
            ram,
            disk: if paths { disk } else { disk.without_path() },
            gpu_backend: found.backend,
            gpu_source: found.source,
            gpu_note: found.note,
            gpus: found.cards,
            hub: HUB,
        }
    }

    /// The cards the model server reports (S-12.6), for the embedding
    /// helper's `auto` device (S-15.37).
    pub(crate) async fn card_list(&self) -> Vec<Card> {
        self.cards().await.cards
    }

    /// The cards: the last detection when it is of the program in use and
    /// ended at most [`FRESH`] ago; else the detection under way, started
    /// now if there is none, waited for at most [`WAIT`].
    async fn cards(&self) -> Found {
        let Some(program) = locked(&self.program).clone() else {
            return Found {
                backend: self::cards::backend_without_program(),
                source: "none",
                note: None,
                cards: Vec::new(),
            };
        };
        let mut receiver = {
            let mut detections = locked(&self.detections);
            if let Some(last) = &detections.last
                && last.program == program
                && last.ended.elapsed() <= FRESH
            {
                return last.found.clone();
            }
            match &detections.running {
                Some((running, receiver)) if *running == program => receiver.clone(),
                _ => {
                    let receiver = start(Arc::clone(&self.detections), program.clone());
                    detections.running = Some((program.clone(), receiver.clone()));
                    receiver
                }
            }
        };
        let finished = tokio::time::timeout(WAIT, receiver.wait_for(Option::is_some)).await;
        match finished {
            Ok(Ok(found)) => found.clone(),
            _ => None,
        }
        .unwrap_or_else(|| Found {
            backend: self::cards::backend(&program),
            source: "none",
            note: Some(STILL_RUNNING.to_owned()),
            cards: Vec::new(),
        })
    }
}

/// Starts a detection for `program` on its own: when it ends, it is kept
/// as the last one in `detections` and sent to whoever waits for it.
fn start(detections: Arc<Mutex<Detections>>, program: PathBuf) -> watch::Receiver<Option<Found>> {
    let (send, receive) = watch::channel(None);
    tokio::spawn(async move {
        let path = program.clone();
        let found = tokio::task::spawn_blocking(move || detect(&path))
            .await
            .unwrap_or_else(|_| Found {
                backend: "unknown",
                source: "none",
                note: Some("the device list could not be read".to_owned()),
                cards: Vec::new(),
            });
        {
            let mut detections = locked(&detections);
            if detections
                .running
                .as_ref()
                .is_some_and(|(running, _)| *running == program)
            {
                detections.running = None;
            }
            detections.last = Some(Detection {
                program,
                ended: Instant::now(),
                found: found.clone(),
            });
        }
        // Nobody may be waiting any more; the detection is kept anyway.
        let _ = send.send(Some(found));
    });
    receive
}

/// Detects the cards of the model server program at `program`: its
/// build, then its device list (S-12.1, S-12.6).
fn detect(program: &std::path::Path) -> Found {
    let backend = self::cards::backend(program);
    match self::cards::list_devices(program) {
        Listed::Cards(cards) => Found {
            backend,
            source: "list-devices",
            note: None,
            cards,
        },
        Listed::Failed(reason) => {
            tracing::debug!("no graphics cards read: {reason}");
            Found {
                backend,
                source: "none",
                note: Some(reason),
                cards: Vec::new(),
            }
        }
    }
}

#[cfg(test)]
#[path = "system-tests.rs"]
mod tests;
