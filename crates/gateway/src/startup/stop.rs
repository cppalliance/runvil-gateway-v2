//! Asking the Gateway to stop. Ctrl+C, closing the console window
//! ([`from_console`]), `POST /shutdown` (C-3.7) and the tray's Quit (C-3.9,
//! S-1.26) all ask here, so
//! all run the same stop sequence (S-1.24); open event streams watch it to
//! end when the stop begins (C-7.4).

mod routes;

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
/// Whether the stop has been asked for; clones share it.
#[derive(Debug, Clone)]
pub(crate) struct Stop(Arc<watch::Sender<bool>>);

impl Default for Stop {
    fn default() -> Self {
        Self::new()
    }
}

impl Stop {
    /// Not asked for yet.
    pub(crate) fn new() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }

    /// Asks for the stop. Asking again changes nothing.
    pub(crate) fn request(&self) {
        self.0
            .send_if_modified(|stopping| !std::mem::replace(stopping, true));
    }

    /// A receiver whose value turns `true` when the stop is asked for.
    pub(crate) fn watch(&self) -> watch::Receiver<bool> {
        self.0.subscribe()
    }

    /// Waits until the stop is asked for.
    pub(crate) async fn requested(&self) {
        let mut stopping = self.watch();
        // The sender lives in `self`, so this ends only when asked.
        let _ = stopping.wait_for(|stopping| *stopping).await;
    }
}

/// Waits until the console asks the Gateway to stop: Ctrl+C (S-1.24,
/// C-3.6) or, on Windows, its console window being closed (ROADMAP-MENU.md
/// feature 6; OVERNIGHT-DECISIONS.md 107). Windows ends a process a few
/// seconds after its window closes, so the stop sequence may be cut short
/// there. A signal that cannot be listened for is logged and never comes.
pub(crate) async fn from_console() {
    tokio::select! {
        () = ctrl_c() => tracing::info!("Ctrl+C asked the Gateway to stop"),
        () = window_closed() => tracing::info!("closing the console window asked the Gateway to stop"),
    }
}

/// Waits for Ctrl+C.
async fn ctrl_c() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::warn!("cannot listen for Ctrl+C: {error}");
        std::future::pending::<()>().await;
    }
}

/// Waits for the console window to be closed (Windows only).
async fn window_closed() {
    #[cfg(windows)]
    match tokio::signal::windows::ctrl_close() {
        Ok(mut closed) => {
            closed.recv().await;
            return;
        }
        Err(error) => tracing::warn!("cannot listen for the console window closing: {error}"),
    }
    std::future::pending::<()>().await;
}

/// The stop sequence's work before `gateway.json` goes (S-1.24): no new
/// download starts, no new connections (open ones get up to `grace`, 10
/// seconds, when the server still runs, and are then dropped; live
/// transcription sessions end at once), running
/// downloads are cancelled and get up to 5 seconds to write their marks
/// (S-1.25), the speech load is cancelled and the speech engine ends
/// within `grace` (S-23.5), and every model server is stopped, ones still loading
/// included, each waited for up to 5 seconds (S-1.20), which also ends the
/// start-up loads, and the saves of when named keys were last used get up
/// to `grace` (E-1.17). Every wait has its limit, so the stop always goes
/// on.
pub(super) async fn stop_work(
    gate: &crate::http::Gate,
    close: watch::Sender<bool>,
    server: Option<&mut tokio::task::JoinHandle<()>>,
    grace: Duration,
) {
    let (downloads, models) = (&gate.downloads, &gate.models);
    downloads.refuse_new();
    let _ = close.send(true);
    // Live sessions are upgraded connections the drain below does not wait
    // for: they end now, after the step in hand (S-23.5).
    gate.speech.end_sessions();
    // The public address stops with the listeners (S-3.21).
    gate.tunnel.stop();
    if let Some(server) = server
        && tokio::time::timeout(grace, &mut *server).await.is_err()
    {
        tracing::warn!(
            "open connections did not finish within {} seconds; dropping them",
            grace.as_secs()
        );
        server.abort();
    }
    downloads.stop_all().await;
    // The speech load's downloads and the speech engine (S-23.5), at the
    // same time as the model servers.
    let servers = async {
        drop(
            tokio::task::spawn_blocking({
                let models = models.clone();
                move || models.stop_all()
            })
            .await,
        );
    };
    tokio::join!(gate.speech.stop(grace), servers);
    // The saves of when keys were last used get to end (E-1.17).
    let keys = Arc::clone(&gate.named_keys);
    drop(tokio::task::spawn_blocking(move || keys.wait_for_saves(grace)).await);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Stop;

    #[tokio::test]
    async fn every_clone_hears_the_stop_once_asked() {
        let stop = Stop::new();
        let other = stop.clone();
        let waiting = tokio::time::timeout(Duration::from_millis(50), other.requested()).await;
        assert!(waiting.is_err(), "the stop was heard before it was asked");
        stop.request();
        stop.request();
        tokio::time::timeout(Duration::from_secs(5), other.requested())
            .await
            .unwrap();
        assert!(*other.watch().borrow());
    }
}
