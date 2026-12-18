//! System tray menu state and actions on Windows and Linux, with a headless
//! stand-in in debug/test builds and on other platforms.
//!
//! Once a stop begins or serving halts on an error, the tray icon stays alive
//! with its status/error line until Quit or process exit so a running Gateway
//! is never left without a visible control surface.

use crate::progress::Progress;
use crate::startup::cli::Launch;
use crate::startup::places::Places;
use crate::startup::registry;
use crate::startup::registry::Registry;
use crate::startup::stop::Stop;
use gateway_platform::Summary;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::watch;
/// Workshop's program, looked for beside the Gateway.
pub(in crate::startup) const WORKSHOP_PROGRAM: &str = if cfg!(windows) {
    "runvil-workshop.exe"
} else {
    "runvil-workshop"
};

/// Where the Gateway stands, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) enum Phase {
    /// Serving, with its start-up work still running (S-1.1 steps 6 to 8).
    Starting,
    /// Serving.
    Running,
    /// Serving stopped by itself.
    Stopped,
}

/// The status line's text: the progress text while busy.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) fn status_line(phase: Phase, progress: &Summary) -> String {
    let busy = progress.busy && !progress.text.is_empty();
    match phase {
        Phase::Stopped => "Error - serving stopped".to_owned(),
        _ if busy => format!("Running - {}", progress.text),
        Phase::Starting => "Starting".to_owned(),
        Phase::Running => "Running - ready".to_owned(),
    }
}

/// A menu item the owner can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) enum Choice {
    /// Start Workshop.
    Workshop,
    /// Open the Settings page.
    Settings,
    /// Launch at Login: writes or removes the login entry.
    LaunchAtLogin,
    /// Stop the Gateway.
    Quit,
}

#[cfg(any(windows, test))]
impl Choice {
    /// Every choice.
    const ALL: [Self; 4] = [
        Self::Workshop,
        Self::Settings,
        Self::LaunchAtLogin,
        Self::Quit,
    ];

    /// The menu item's id.
    pub(in crate::startup) const fn id(self) -> &'static str {
        match self {
            Self::Workshop => "workshop",
            Self::Settings => "settings",
            Self::LaunchAtLogin => "launch-at-login",
            Self::Quit => "quit",
        }
    }

    /// The choice whose menu item has `id`.
    pub(in crate::startup) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) enum Entry {
    /// The disabled status line.
    Status(String),
    /// A disabled line right under it: the reason serving stopped.
    Note(String),
    /// A plain item.
    Item {
        /// What it does.
        choice: Choice,
        /// Its words.
        text: &'static str,
        /// Whether it can be chosen.
        enabled: bool,
    },
    /// A check item.
    Check {
        /// What it does.
        choice: Choice,
        /// Its words.
        text: &'static str,
        /// Whether it can be chosen.
        enabled: bool,
        /// Whether it is ticked.
        checked: bool,
    },
    /// A separator.
    Separator,
}

/// The menu, top to bottom, with `status` on its first line, the
/// `reason` serving stopped, when it did, on a disabled line right under it,
/// Workshop enabled when `workshop` is beside the Gateway, Settings enabled
/// while `serving` (its page is not served once serving stopped,
/// OVERNIGHT-DECISIONS.md 126) and Launch at Login ticked when `login` (the
/// login entry is there, C-3.10).
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) fn layout(
    status: String,
    reason: Option<String>,
    workshop: bool,
    login: bool,
    serving: bool,
) -> Vec<Entry> {
    let item = |choice, text, enabled| Entry::Item {
        choice,
        text,
        enabled,
    };
    let mut entries = vec![Entry::Status(status)];
    entries.extend(reason.map(Entry::Note));
    entries.extend([
        item(Choice::Workshop, "Workshop", workshop),
        item(Choice::Settings, "Settings", serving),
        Entry::Separator,
        Entry::Check {
            choice: Choice::LaunchAtLogin,
            text: "Launch at Login",
            enabled: true,
            checked: login,
        },
        Entry::Separator,
        item(Choice::Quit, "Quit", true),
    ]);
    entries
}

/// Workshop's program in `dir`, when that is a file there.
pub(in crate::startup) fn workshop_beside(dir: &Path) -> Option<PathBuf> {
    let program = dir.join(WORKSHOP_PROGRAM);
    program.is_file().then_some(program)
}

/// Workshop's program in the Gateway's own folder, when there.
pub(in crate::startup) fn workshop_beside_gateway() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    workshop_beside(exe.parent()?)
}

/// Whether `launch` shows the tray: not when it serves headless
/// (`--no-tray`, `--print-url`, C-3.6).
pub(in crate::startup) const fn shows_tray(launch: Launch) -> bool {
    !launch.no_tray && !launch.print_url
}

/// What the menu's items do.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) trait Actions {
    /// Starts Workshop.
    fn workshop(&self);
    /// Opens the Settings page.
    fn settings(&self);
    /// Stops the Gateway.
    fn quit(&self);
    /// Writes the login entry when it is not there, else removes it.
    fn launch_at_login(&self);
}

/// Does what `choice` asks with `actions`.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) fn react(choice: Choice, actions: &dyn Actions) {
    match choice {
        Choice::Workshop => actions.workshop(),
        Choice::Settings => actions.settings(),
        Choice::Quit => actions.quit(),
        Choice::LaunchAtLogin => actions.launch_at_login(),
    }
}

/// The Gateway's own actions.
#[cfg_attr(
    all(not(any(windows, target_os = "linux")), not(test)),
    expect(dead_code, reason = "the tray is built for Windows and Linux")
)]
pub(in crate::startup) struct Gateway {
    /// The stop every way of stopping asks.
    pub(in crate::startup) stop: Stop,
    /// The Settings URL; it holds the key, so it is never logged.
    pub(in crate::startup) settings_url: String,
    /// The Gateway's places (test builds record opened URLs there).
    pub(in crate::startup) places: Places,
    /// Workshop's program beside the Gateway, if there.
    pub(in crate::startup) workshop: Option<PathBuf>,
    /// Where the login entry is kept.
    pub(in crate::startup) registry: Arc<dyn Registry>,
    /// The Gateway's own program, which the login entry starts; `None`
    /// when it cannot be found.
    pub(in crate::startup) program: Option<PathBuf>,
}

impl Gateway {
    /// Whether the login entry is there now: the tick.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(dead_code, reason = "the tray is built for Windows and Linux")
    )]
    pub(in crate::startup) fn launches_at_login(&self) -> bool {
        registry::launches_at_login(self.registry.as_ref())
    }
}

impl Actions for Gateway {
    fn workshop(&self) {
        let Some(program) = &self.workshop else {
            tracing::warn!("Workshop is not beside the Gateway: {WORKSHOP_PROGRAM} was not found");
            return;
        };
        match gateway_platform::start_detached(program) {
            Ok(()) => tracing::info!("the tray started Workshop ({})", program.display()),
            Err(error) => tracing::warn!("cannot start Workshop ({}): {error}", program.display()),
        }
    }

    fn settings(&self) {
        match crate::startup::hand_off::open(&self.settings_url, &self.places) {
            Ok(()) => tracing::info!("the tray opened the Settings page in the default browser"),
            Err(error) => tracing::warn!("cannot open the Settings page from the tray: {error}"),
        }
    }

    fn quit(&self) {
        tracing::info!("the tray's Quit asked the Gateway to stop");
        self.stop.request();
    }

    fn launch_at_login(&self) {
        let Some(program) = &self.program else {
            tracing::warn!(
                "cannot change Launch at Login: the Gateway's own program was not found"
            );
            return;
        };
        let on = !self.launches_at_login();
        match registry::set_launch_at_login(self.registry.as_ref(), program, on) {
            Ok(()) if on => tracing::info!("Launch at Login is on: wrote the login entry"),
            Ok(()) => tracing::info!("Launch at Login is off: removed the login entry"),
            Err(error) => tracing::warn!("cannot change Launch at Login: {error}"),
        }
    }
}

/// What the status line reads, shared with the tray's thread.
#[derive(Debug, Clone)]
pub(in crate::startup) struct Feed {
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(dead_code, reason = "the tray is built for Windows and Linux")
    )]
    progress: watch::Receiver<Summary>,
    starting: Arc<AtomicBool>,
    /// Why serving stopped, once it did.
    stopped: Arc<OnceLock<String>>,
    closed: Arc<AtomicBool>,
}

impl Feed {
    /// Reads `progress`, starting up.
    pub(in crate::startup) fn new(progress: &Progress) -> Self {
        Self {
            progress: progress.watch(),
            starting: Arc::new(AtomicBool::new(true)),
            stopped: Arc::new(OnceLock::new()),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The mark the start-up work drops, or calls done on, when it ends.
    pub(in crate::startup) fn started(&self) -> StartedMark {
        StartedMark(Arc::clone(&self.starting))
    }

    /// Why serving stopped, for the line under the status line;
    /// `None` while it serves.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(dead_code, reason = "the tray is built for Windows and Linux")
    )]
    pub(in crate::startup) fn reason(&self) -> Option<String> {
        self.stopped.get().cloned()
    }

    /// Serving stopped on an error, for `reason` (one short plain line);
    /// the first reason stays.
    pub(in crate::startup) fn serving_stopped(&self, reason: String) {
        let _ = self.stopped.set(reason);
    }

    /// Whether the Gateway still serves (it has not stopped by itself), so
    /// the Settings page can be opened.
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(dead_code, reason = "the tray is built for Windows and Linux")
    )]
    pub(in crate::startup) fn serving(&self) -> bool {
        self.stopped.get().is_none()
    }

    /// The status line now. A stop under way leaves it as it was (C-3.9
    /// has no line for it).
    #[cfg_attr(
        all(not(any(windows, target_os = "linux")), not(test)),
        expect(dead_code, reason = "the tray is built for Windows and Linux")
    )]
    pub(in crate::startup) fn line(&self) -> String {
        let phase = if self.stopped.get().is_some() {
            Phase::Stopped
        } else if self.starting.load(Ordering::Relaxed) {
            Phase::Starting
        } else {
            Phase::Running
        };
        status_line(phase, &self.progress.borrow())
    }

    /// Whether the icon should go: the process is exiting. A stop that has
    /// begun keeps it, unchanged, so a Gateway still running is never left
    /// without its icon (the owner's bug of 2026-11-22, 12.10).
    pub(in crate::startup) fn closing(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

/// Marks the start-up work done when dropped.
#[derive(Debug)]
pub(in crate::startup) struct StartedMark(Arc<AtomicBool>);

impl StartedMark {
    /// The start-up work has ended.
    pub(in crate::startup) fn done(self) {
        drop(self);
    }
}

impl Drop for StartedMark {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// How long the exit waits for the icon to go before going on without it.
/// The icon's loop looks every tenth of a second and closes an open menu
/// itself (`icon`), so this is only a backstop.
const GONE_WITHIN: Duration = Duration::from_secs(2);

/// How often a held error looks whether the icon's thread has ended, and
/// the test builds' stand-in whether the process is exiting.
pub(in crate::startup) const LOOK_EVERY: Duration = Duration::from_millis(100);

/// The tray icon's thread, while it is shown.
#[derive(Debug)]
pub(in crate::startup) struct Tray {
    feed: Feed,
    thread: JoinHandle<()>,
    /// Hears from the thread once its icon is gone.
    gone: mpsc::Receiver<()>,
}

impl Tray {
    /// Runs `body` on a thread of its own, reading `feed`.
    pub(in crate::startup) fn spawn(
        feed: &Feed,
        body: impl FnOnce(&Feed) + Send + 'static,
    ) -> std::io::Result<Self> {
        let thread_feed = feed.clone();
        let (tell, gone) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("tray".to_owned())
            .spawn(move || {
                body(&thread_feed);
                let _ = tell.send(());
            })?;
        Ok(Self {
            feed: feed.clone(),
            thread,
            gone,
        })
    }

    /// The status line's feed.
    pub(in crate::startup) fn feed(&self) -> &Feed {
        &self.feed
    }

    /// Whether the icon's thread has ended: it could not be shown, so no
    /// Quit can come.
    pub(in crate::startup) fn icon_gone(&self) -> bool {
        self.thread.is_finished()
    }

    /// Removes the icon as the process exits, once the async runtime has
    /// ended: the last step of every run (12.10).
    pub(in crate::startup) fn end(self) {
        self.end_now(GONE_WITHIN);
    }

    /// [`Tray::end`], waiting up to `limit` for the icon to go; whether it
    /// went. Blocks.
    pub(in crate::startup) fn end_now(self, limit: Duration) -> bool {
        self.feed.closed.store(true, Ordering::Relaxed);
        if let Err(mpsc::RecvTimeoutError::Timeout) = self.gone.recv_timeout(limit) {
            tracing::warn!(
                "the tray icon did not go within {} seconds; stopping without it",
                limit.as_secs_f32()
            );
            return false;
        }
        if self.thread.join().is_err() {
            tracing::warn!("the tray icon's thread failed");
        }
        true
    }
}

/// Shows the tray for `launch`, reading `feed` and acting through
/// `gateway`, unless the launch serves headless. Test builds log that the
/// icon is left out instead, and keep a stand-in with no icon.
pub(in crate::startup) fn show(launch: Launch, feed: &Feed, gateway: Gateway) -> Option<Tray> {
    if !shows_tray(launch) {
        let why = if launch.no_tray {
            "--no-tray"
        } else {
            "--print-url serves headless"
        };
        tracing::info!("no tray icon ({why})");
        return None;
    }
    if cfg!(debug_assertions) {
        tracing::info!("the tray icon is left out in test builds (R-41)");
        drop(gateway);
        return shown(Tray::spawn(feed, stand_in));
    }
    shown(Tray::spawn(feed, move |feed| self::run(feed, &gateway)))
}

/// The tray, when its thread started.
fn shown(spawned: std::io::Result<Tray>) -> Option<Tray> {
    spawned
        .inspect_err(|error| tracing::warn!("cannot show the tray icon: {error}"))
        .ok()
}

/// Test builds' tray: no icon, no menu; it stays until the process exits,
/// as the real one does.
fn stand_in(feed: &Feed) {
    while !feed.closing() {
        std::thread::sleep(LOOK_EVERY);
    }
}

/// How often the loop looks at the menu, the status line and the stop.
#[cfg(any(windows, target_os = "linux"))]
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// The icon's picture: 32 by 32 RGBA pixels.
#[cfg(any(windows, target_os = "linux", test))]
const PICTURE: &[u8; 32 * 32 * 4] = include_bytes!("runvil-icon-32.rgba");

/// The tooltip shown over the icon.
#[cfg(any(windows, target_os = "linux"))]
const TOOLTIP: &str = "Runvil Gateway";

/// Shows the icon until `feed` says it should go.
#[cfg(windows)]
pub(in crate::startup) fn run(feed: &Feed, gateway: &Gateway) {
    if let Err(error) = windows::run(feed, gateway) {
        tracing::warn!("cannot show the tray icon: {error}");
    }
}

#[cfg(target_os = "linux")]
pub(in crate::startup) fn run(feed: &Feed, gateway: &Gateway) {
    if let Err(error) = linux::run(feed, gateway) {
        tracing::warn!("no tray icon: {error}");
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(in crate::startup) fn run(_: &Feed, _: &Gateway) {
    tracing::info!("no tray icon: the tray is built only for Windows and Linux");
}

#[cfg(test)]
mod icon_tests {
    use super::PICTURE;

    #[test]
    fn c3_9_the_picture_is_32_by_32_and_not_blank() {
        assert_eq!(PICTURE.len(), 32 * 32 * 4);
        assert!(PICTURE.chunks(4).any(|pixel| pixel[3] == 255));
    }
}

#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
mod windows;

#[cfg(test)]
#[path = "tray-tests.rs"]
mod tests;
