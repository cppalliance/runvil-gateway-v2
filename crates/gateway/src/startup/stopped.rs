//! Serving stopped on an error (S-1.28; S-1.1's errors; D-133, D-135).
//!
//! When the listener cannot be bound at start-up (S-1.1 step 5) or stops
//! later, a Gateway showing a tray stays in it: the status line reads
//! `Error - serving stopped`, a second disabled line right below it gives
//! the reason in one short plain line ([`reason`], such as `Port 52011 is
//! in use`, never a path or a key), Settings is greyed, and the full reason
//! with its causes goes to the log. It stays until Quit, or Ctrl+C or the
//! console closing, and then exits with a non-zero status ([`hold`]). A
//! Gateway without a tray (`--no-tray`, `--print-url`) logs the reason and
//! exits at once, non-zero.
//!
//! While it stays it holds nothing a fresh Gateway needs (D-135): the
//! stop's work stops its model servers and downloads, then [`let_go`]
//! removes its `gateway.json` (C-1.2) and lets go of the instance lock
//! (C-3.3), so Workshop's relaunch (C-3.8) or the owner starting it again
//! brings up a fresh Gateway. Before letting go of the lock it waits for a
//! llama.cpp install, update or switch still running to end, for at most
//! [`LLAMA_JOB_WAIT`], so a fresh Gateway's start-up repair never works on
//! the llama.cpp folder while this one still writes into it (16.24's
//! proposed decision; easy to drop). Then it looks at the lock every
//! [`LOOK_EVERY`] ([`taken_elsewhere`]), letting go again at once, and as
//! soon as another process holds it, it leaves the tray and exits by
//! itself, non-zero, so at most one Gateway icon shows. Quit, Ctrl+C or the
//! console closing end the stay at any point, the wait for the llama.cpp
//! job included. The stay itself has no time limit (D-135); every wait in
//! it has one.

use crate::discovery;
use crate::discovery::InstanceLock;
use crate::llama::manage::Job;
use crate::llama::manage::JobState;
use crate::llama::manage::Operation;
use crate::progress::Progress;
use crate::startup::StartError;
use crate::startup::causes;
use crate::startup::cli::Launch;
use crate::startup::places::Places;
use crate::startup::registry::Registry;
use crate::startup::stop::Stop;
use crate::startup::tray;
use crate::startup::tray::LOOK_EVERY;
use crate::startup::tray::Tray;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
/// The tray's reason line for `error` (S-1.28): one short plain line,
/// naming no file path or key; the log has the full reason.
pub(crate) fn reason(error: &StartError) -> String {
    match error {
        StartError::Bind { address, source } => match source.kind() {
            io::ErrorKind::AddrInUse => format!("Port {} is in use", address.port()),
            io::ErrorKind::AddrNotAvailable => {
                format!("The address {} is not on this computer", address.ip())
            }
            io::ErrorKind::PermissionDenied => {
                format!("Port {} cannot be used: access denied", address.port())
            }
            _ => format!("Cannot listen on {address}"),
        },
        StartError::ServerEnded(_) => "The listener stopped unexpectedly".to_owned(),
        _ => "Serving stopped on an error".to_owned(),
    }
}

/// How the stay in the tray ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Quit, Ctrl+C or the console closing.
    Asked,
    /// Another Gateway took the instance lock (D-135).
    AnotherGateway,
    /// The icon's thread ended: it could not be shown, so no Quit can come.
    IconGone,
}

/// The longest wait for a llama.cpp install, update or switch still
/// running before the instance lock is let go (16.24's proposed decision):
/// 10 minutes, half the longest wait the spec gives a request (the
/// 20-minute first word, S-8.5). A job that has not ended by then is left
/// running and the lock goes anyway, so the stay never waits on it longer.
pub(crate) const LLAMA_JOB_WAIT: Duration = Duration::from_mins(10);

/// Serving stopped on `error` with `tray` shown: logs the full reason,
/// shows the status line and the reason line (and greys Settings), runs
/// the stop's `work`, then `let_go` (D-135, [`let_go`]), then stays until
/// `asked` ends, which is the owner choosing Quit, or Ctrl+C or the console
/// closing, or until `taken` ends, which is another Gateway taking the
/// instance lock ([`taken_elsewhere`]). `asked` also ends the wait for
/// `let_go`. No time limit ends the stay, but an icon whose thread has
/// ended (it could not be shown, so no Quit can come) ends it at once.
pub(crate) async fn hold(
    tray: &Tray,
    error: &StartError,
    (work, let_go): (impl Future<Output = ()>, impl Future<Output = ()>),
    (asked, taken): (impl Future<Output = ()>, impl Future<Output = ()>),
) -> Ended {
    let reason = reason(error);
    tracing::error!(
        "{}; serving stopped, the tray shows it until Quit ({reason})",
        causes(error)
    );
    tray.feed().serving_stopped(reason);
    work.await;
    tokio::pin!(asked);
    let early = tokio::select! {
        () = &mut asked => Some(Ended::Asked),
        () = icon_gone(tray) => Some(Ended::IconGone),
        () = let_go => None,
    };
    let ended = if let Some(ended) = early {
        ended
    } else {
        tokio::select! {
            () = &mut asked => Ended::Asked,
            () = icon_gone(tray) => Ended::IconGone,
            () = taken => Ended::AnotherGateway,
        }
    };
    match ended {
        Ended::Asked => {}
        Ended::IconGone => {
            tracing::warn!("the tray icon is gone, so no Quit can come: stopping");
        }
        Ended::AnotherGateway => tracing::info!(
            "another Gateway took the instance lock: this stopped one leaves the tray and exits"
        ),
    }
    ended
}

/// Ends once `tray`'s icon thread has ended, looking every [`LOOK_EVERY`].
async fn icon_gone(tray: &Tray) {
    while !tray.icon_gone() {
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Lets go of what a fresh Gateway needs (D-135): this process's
/// `gateway.json` is removed (another process's is left alone, C-1.3),
/// then, once `job`, the llama.cpp job, is not running
/// ([`llama_job_ended`], at most [`LLAMA_JOB_WAIT`]), the instance lock
/// in `lock` is let go.
pub(crate) async fn let_go(places: &Places, lock: &mut Option<File>, job: Option<&Job>) {
    crate::startup::finish(places);
    if let Some(job) = job {
        llama_job_ended(job, LLAMA_JOB_WAIT).await;
    }
    drop(lock.take());
    tracing::info!(
        "let go of gateway.json and the instance lock, so a fresh Gateway can start; this stopped one leaves when one does"
    );
}

/// Ends once `job` is not running, or after `limit` (logged), whichever
/// comes first; at once when it is not running.
pub(crate) async fn llama_job_ended(job: &Job, limit: Duration) {
    let mut changes = job.changes();
    let operation = {
        let view = changes.borrow_and_update();
        if view.state != JobState::Running {
            return;
        }
        match view.operation {
            Some(Operation::Install) => "install",
            Some(Operation::Update) => "update",
            Some(Operation::Switch) => "switch",
            None => "job",
        }
    };
    tracing::info!(
        "waiting up to {} seconds for the llama.cpp {operation} to end before letting go of the instance lock",
        limit.as_secs()
    );
    let ended = changes.wait_for(|view| view.state != JobState::Running);
    if tokio::time::timeout(limit, ended).await.is_err() {
        tracing::warn!(
            "the llama.cpp {operation} did not end within {} seconds; letting go of the instance lock anyway",
            limit.as_secs()
        );
    }
}

/// Ends once another process holds the instance lock at `path` (C-3.3):
/// looks every `every`, taking the lock when it is free and letting go of
/// it again at once, so a launch that finds it held for that moment waits
/// and takes it (C-3.5). A lock that cannot be looked at is logged once and
/// looked at again.
pub(crate) async fn taken_elsewhere(path: &Path, every: Duration) {
    let mut warned = false;
    loop {
        match discovery::take_instance_lock(path) {
            Ok(InstanceLock::Held(file)) => drop(file),
            Ok(InstanceLock::HeldElsewhere) => return,
            Err(error) if !warned => {
                warned = true;
                tracing::warn!(
                    "cannot look at the instance lock {}: {error}",
                    path.display()
                );
            }
            Err(_) => {}
        }
        tokio::time::sleep(every).await;
    }
}

/// S-1.1 step 5's listener could not be bound (`error`): with the tray, as
/// `launch` asks, it is shown with the error and the Gateway stays in it
/// ([`hold`]); the tray, once shown, is put in `shown`, for the exit to
/// remove; the instance lock in `lock` is let go meanwhile ([`let_go`]).
/// Without one, nothing waits. Either way `error` is given back, so the
/// process exits with a non-zero status. Nothing was served, so there is
/// no Settings page, model server or `gateway.json`.
pub(super) async fn bind_failed(
    error: StartError,
    launch: Launch,
    places: &Places,
    registry: Arc<dyn Registry>,
    (shown, lock): (&mut Option<Tray>, &mut Option<File>),
) -> Result<(), StartError> {
    if !tray::shows_tray(launch) {
        return Err(error);
    }
    let stop = Stop::new();
    let feed = tray::Feed::new(&Progress::new());
    let gateway = crate::startup::tray_gateway(&stop, String::new(), places, registry);
    if let Some(tray) = tray::show(launch, &feed, gateway) {
        let gone = let_go(places, lock, None);
        let another = taken_elsewhere(&places.instance_lock, LOOK_EVERY);
        let asked = crate::startup::stop_asked(&stop);
        hold(&tray, &error, (async {}, gone), (asked, another)).await;
        *shown = Some(tray);
    }
    Err(error)
}

#[cfg(test)]
#[path = "stopped-tests.rs"]
mod tests;
