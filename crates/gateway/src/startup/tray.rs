//! The tray icon and its menu (C-3.9), shown once the Gateway serves (S-1.1
//! step 5) unless the launch serves headless (`--no-tray`, `--print-url`,
//! C-3.6).
//!
//! The menu, top to bottom: a disabled status line, **Workshop** (starts
//! `runvil-workshop(.exe)` from the Gateway's own folder; disabled when it
//! is not there), **Settings** (opens the Settings URL, C-8.3), a
//! separator, **Launch at Login** (a check item, ticked when the login
//! entry is there; choosing it writes or removes that entry, C-3.10,
//! [`super::registry`]), a separator and **Quit** (the same clean stop as
//! `POST /shutdown`, S-1.26, C-3.7). The status line is `Starting` while
//! the start-up work runs (S-1.1 steps 6 to 8), `Running - ready` when
//! nothing is busy, `Running - <text>` while the progress summary is busy
//! (C-7.4), and `Error - serving stopped` once serving stopped on an error,
//! with a second disabled line right below it giving the reason in one
//! short plain line, such as `Port 52011 is in use` (S-1.28, D-133); the
//! icon then stays, with Settings greyed, until Quit or until another
//! Gateway starts (D-135, [`super::stopped`]; OVERNIGHT-DECISIONS.md 113 to
//! 119, 126). Once a
//! stop has begun, the icon stays with its status line and menu as they
//! were (C-3.9 has no other line) and goes only as the process exits, so a
//! Gateway still running is never left without it (the owner's bug of
//! 2026-11-22, milestone 12.10, which replaces decision 119's "the icon
//! goes at once").
//!
//! What is here decides the menu and the actions; `icon` shows it with
//! `tray-icon` on Windows. Test builds (the test safeguard's, R-41) never
//! show an icon: they log that it is left out, and keep a stand-in tray
//! with no icon that stays as the real one does until the process exits,
//! so a stopped test build stays in it too (S-1.28; 16.23).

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
/// Workshop's program, looked for beside the Gateway (C-3.9).
pub(crate) const WORKSHOP_PROGRAM: &str = if cfg!(windows) {
    "runvil-workshop.exe"
} else {
    "runvil-workshop"
};

/// Where the Gateway stands, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Serving, with its start-up work still running (S-1.1 steps 6 to 8).
    Starting,
    /// Serving.
    Running,
    /// Serving stopped by itself.
    Stopped,
}

/// The status line's text (C-3.9): the progress text while busy (C-7.4).
pub(crate) fn status_line(phase: Phase, progress: &Summary) -> String {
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
pub(crate) enum Choice {
    /// Start Workshop.
    Workshop,
    /// Open the Settings page.
    Settings,
    /// Launch at Login (C-3.10): writes or removes the login entry.
    LaunchAtLogin,
    /// Stop the Gateway.
    Quit,
}

impl Choice {
    /// Every choice.
    const ALL: [Self; 4] = [
        Self::Workshop,
        Self::Settings,
        Self::LaunchAtLogin,
        Self::Quit,
    ];

    /// The menu item's id.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Workshop => "workshop",
            Self::Settings => "settings",
            Self::LaunchAtLogin => "launch-at-login",
            Self::Quit => "quit",
        }
    }

    /// The choice whose menu item has `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.id() == id)
    }
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Entry {
    /// The disabled status line.
    Status(String),
    /// A disabled line right under it: the reason serving stopped
    /// (S-1.28).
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

/// The menu, top to bottom (C-3.9), with `status` on its first line, the
/// `reason` serving stopped, when it did, on a disabled line right under it
/// (S-1.28), Workshop enabled when `workshop` is beside the Gateway, Settings enabled
/// while `serving` (its page is not served once serving stopped,
/// OVERNIGHT-DECISIONS.md 126) and Launch at Login ticked when `login` (the
/// login entry is there, C-3.10).
pub(crate) fn layout(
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
pub(crate) fn workshop_beside(dir: &Path) -> Option<PathBuf> {
    let program = dir.join(WORKSHOP_PROGRAM);
    program.is_file().then_some(program)
}

/// Workshop's program in the Gateway's own folder, when there (C-3.9).
pub(crate) fn workshop_beside_gateway() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    workshop_beside(exe.parent()?)
}

/// Whether `launch` shows the tray: not when it serves headless
/// (`--no-tray`, `--print-url`, C-3.6).
pub(crate) const fn shows_tray(launch: Launch) -> bool {
    !launch.no_tray && !launch.print_url
}

/// What the menu's items do.
pub(crate) trait Actions {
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
pub(crate) fn react(choice: Choice, actions: &dyn Actions) {
    match choice {
        Choice::Workshop => actions.workshop(),
        Choice::Settings => actions.settings(),
        Choice::Quit => actions.quit(),
        Choice::LaunchAtLogin => actions.launch_at_login(),
    }
}

/// The Gateway's own actions.
pub(crate) struct Gateway {
    /// The stop every way of stopping asks (S-1.24).
    pub(crate) stop: Stop,
    /// The Settings URL (C-8.3); it holds the key, so it is never logged.
    pub(crate) settings_url: String,
    /// The Gateway's places (test builds record opened URLs there).
    pub(crate) places: Places,
    /// Workshop's program beside the Gateway, if there.
    pub(crate) workshop: Option<PathBuf>,
    /// Where the login entry is kept (C-3.10; a stand-in in test builds).
    pub(crate) registry: Arc<dyn Registry>,
    /// The Gateway's own program, which the login entry starts; `None`
    /// when it cannot be found.
    pub(crate) program: Option<PathBuf>,
}

impl Gateway {
    /// Whether the login entry is there now (C-3.10): the tick.
    pub(crate) fn launches_at_login(&self) -> bool {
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
pub(crate) struct Feed {
    progress: watch::Receiver<Summary>,
    starting: Arc<AtomicBool>,
    /// Why serving stopped, once it did.
    stopped: Arc<OnceLock<String>>,
    closed: Arc<AtomicBool>,
}

impl Feed {
    /// Reads `progress`, starting up.
    pub(crate) fn new(progress: &Progress) -> Self {
        Self {
            progress: progress.watch(),
            starting: Arc::new(AtomicBool::new(true)),
            stopped: Arc::new(OnceLock::new()),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The mark the start-up work drops, or calls done on, when it ends.
    pub(crate) fn started(&self) -> StartedMark {
        StartedMark(Arc::clone(&self.starting))
    }

    /// Why serving stopped, for the line under the status line (S-1.28);
    /// `None` while it serves.
    pub(crate) fn reason(&self) -> Option<String> {
        self.stopped.get().cloned()
    }

    /// Serving stopped on an error, for `reason` (one short plain line);
    /// the first reason stays.
    pub(crate) fn serving_stopped(&self, reason: String) {
        let _ = self.stopped.set(reason);
    }

    /// Whether the Gateway still serves (it has not stopped by itself), so
    /// the Settings page can be opened.
    pub(crate) fn serving(&self) -> bool {
        self.stopped.get().is_none()
    }

    /// The status line now. A stop under way leaves it as it was (C-3.9
    /// has no line for it).
    pub(crate) fn line(&self) -> String {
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
    pub(crate) fn closing(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }
}

/// Marks the start-up work done when dropped.
#[derive(Debug)]
pub(crate) struct StartedMark(Arc<AtomicBool>);

impl StartedMark {
    /// The start-up work has ended.
    pub(crate) fn done(self) {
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
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(100);

/// The tray icon's thread, while it is shown.
#[derive(Debug)]
pub(crate) struct Tray {
    feed: Feed,
    thread: JoinHandle<()>,
    /// Hears from the thread once its icon is gone.
    gone: mpsc::Receiver<()>,
}

impl Tray {
    /// Runs `body` on a thread of its own, reading `feed`.
    pub(crate) fn spawn(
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
    pub(crate) fn feed(&self) -> &Feed {
        &self.feed
    }

    /// Whether the icon's thread has ended: it could not be shown, so no
    /// Quit can come.
    pub(crate) fn icon_gone(&self) -> bool {
        self.thread.is_finished()
    }

    /// Removes the icon as the process exits, once the async runtime has
    /// ended: the last step of every run (12.10).
    pub(crate) fn end(self) {
        self.end_now(GONE_WITHIN);
    }

    /// [`Tray::end`], waiting up to `limit` for the icon to go; whether it
    /// went. Blocks.
    pub(crate) fn end_now(self, limit: Duration) -> bool {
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
/// icon is left out instead (R-41), and keep a stand-in with no icon.
pub(crate) fn show(launch: Launch, feed: &Feed, gateway: Gateway) -> Option<Tray> {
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
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "the tray is built only for Windows")
)]
const TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// The icon's picture: 32 by 32 RGBA pixels.
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "the tray is built only for Windows")
)]
const PICTURE: &[u8; 32 * 32 * 4] = include_bytes!("runvil-icon-32.rgba");

/// The tooltip shown over the icon.
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "the tray is built only for Windows")
)]
const TOOLTIP: &str = "Runvil Gateway";

/// `text` as a Windows menu shows it as written: `&` marks a shortcut
/// letter there, so it is doubled, and a tab would start a shortcut column.
#[cfg_attr(
    not(windows),
    expect(dead_code, reason = "the tray is built only for Windows")
)]
fn menu_text(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
}

/// Shows the icon until `feed` says it should go.
#[cfg(windows)]
pub(crate) fn run(feed: &Feed, gateway: &Gateway) {
    if let Err(error) = windows::run(feed, gateway) {
        tracing::warn!("cannot show the tray icon: {error}");
    }
}

/// The tray is built only for Windows (C-3.1; other systems are stage 6).
#[cfg(not(windows))]
pub(crate) fn run(_: &Feed, _: &Gateway) {
    tracing::info!("no tray icon: the tray is built only for Windows");
}

#[cfg(windows)]
mod windows {
    use std::cell::RefCell;

    use tray_icon::menu::{
        CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
    };
    use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};
    use windows_sys::Win32::Foundation::HWND;

    use super::{
        Choice, Entry, Feed, Gateway, PICTURE, TICK, TOOLTIP, keep_open, layout, menu_text, react,
    };

    /// Builds the menu from [`layout`], shows the icon and runs its loop.
    pub(crate) fn run(feed: &Feed, gateway: &Gateway) -> Result<(), String> {
        let mut shown = feed.line();
        let entries = layout(
            shown.clone(),
            feed.reason(),
            gateway.workshop.is_some(),
            gateway.launches_at_login(),
            feed.serving(),
        );
        let menu = Menu::new();
        let mut status = None;
        let mut login = None;
        let mut settings = None;
        let mut note = None;
        for entry in entries {
            let item: Box<dyn IsMenuItem> = match entry {
                Entry::Status(text) => {
                    let line = MenuItem::new(menu_text(&text), false, None);
                    status = Some(line.clone());
                    Box::new(line)
                }
                Entry::Note(text) => {
                    let line = MenuItem::new(menu_text(&text), false, None);
                    note = Some(line.clone());
                    Box::new(line)
                }
                Entry::Item {
                    choice,
                    text,
                    enabled,
                } => {
                    let item = MenuItem::with_id(choice.id(), text, enabled, None);
                    if choice == Choice::Settings {
                        settings = Some(item.clone());
                    }
                    Box::new(item)
                }
                Entry::Check {
                    choice,
                    text,
                    enabled,
                    checked,
                } => {
                    let check = CheckMenuItem::with_id(choice.id(), text, enabled, checked, None);
                    login = Some(check.clone());
                    Box::new(check)
                }
                Entry::Separator => Box::new(PredefinedMenuItem::separator()),
            };
            menu.append(item.as_ref())
                .map_err(|error| format!("cannot make its menu: {error}"))?;
        }
        let icon = Icon::from_rgba(PICTURE.to_vec(), 32, 32)
            .map_err(|error| format!("cannot make its picture: {error}"))?;
        // The icon's own clicks are not needed: its menu opens by itself.
        TrayIconEvent::set_event_handler(Some(|_: TrayIconEvent| {}));
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(TOOLTIP)
            .with_icon(icon)
            .build()
            .map_err(|error| format!("{error}"))?;
        tracing::info!("the tray icon is shown");
        // Another program asking the window to close must not take the
        // icon away while the Gateway runs (12.10, `keep_open`).
        if let Err(error) = keep_open(tray.window_handle()) {
            tracing::warn!(
                "the tray icon's window cannot refuse being closed by another program: {error}"
            );
        }
        let closer = MenuCloser::start(feed);
        while !feed.closing() {
            pump();
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(choice) = Choice::from_id(event.id.as_ref()) {
                    react(choice, gateway);
                    // The tick shows the registry, not the click (C-3.10).
                    if let (Choice::LaunchAtLogin, Some(login)) = (choice, &login) {
                        login.set_checked(gateway.launches_at_login());
                    }
                }
            }
            let line = feed.line();
            if line != shown {
                if let Some(status) = &status {
                    status.set_text(menu_text(&line));
                }
                // Greyed once serving stopped (OVERNIGHT-DECISIONS.md 126).
                if let Some(settings) = &settings {
                    settings.set_enabled(feed.serving());
                }
                // The reason right under the status line (S-1.28, D-133).
                if let (None, Some(reason)) = (&note, feed.reason()) {
                    note = add_note(&menu, &reason);
                }
                shown = line;
            }
            wait();
        }
        drop(closer);
        drop(tray);
        Ok(())
    }

    /// Adds `reason` as a disabled line right under the status line of
    /// `menu`; the line, or `None` (logged) when it cannot be added.
    fn add_note(menu: &Menu, reason: &str) -> Option<MenuItem> {
        let line = MenuItem::new(menu_text(reason), false, None);
        match menu.insert(&line, 1) {
            Ok(()) => Some(line),
            Err(error) => {
                tracing::warn!("cannot add the reason line to the tray menu: {error}");
                None
            }
        }
    }

    std::thread_local! {
        /// What [`close_menu`] reads: this thread's feed while the icon is
        /// shown.
        static CLOSER_FEED: RefCell<Option<Feed>> = const { RefCell::new(None) };
    }

    /// A timer of this thread that closes the open menu once the icon
    /// should go; stopped when dropped.
    struct MenuCloser(usize);

    impl MenuCloser {
        /// Starts it, reading `feed` every [`TICK`].
        #[expect(
            unsafe_code,
            reason = "thread timers are made only through the Windows API (windows-sys)"
        )]
        fn start(feed: &Feed) -> Self {
            use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;
            CLOSER_FEED.set(Some(feed.clone()));
            let millis = u32::try_from(TICK.as_millis()).unwrap_or(100);
            // SAFETY: a timer of this thread (no window, a new id) that
            // calls `close_menu`, which reads nothing through its arguments.
            let id = unsafe { SetTimer(std::ptr::null_mut(), 0, millis, Some(close_menu)) };
            if id == 0 {
                tracing::warn!(
                    "cannot start the tray menu's timer: an open menu may delay a stop until it is closed"
                );
            }
            Self(id)
        }
    }

    impl Drop for MenuCloser {
        #[expect(
            unsafe_code,
            reason = "thread timers are stopped only through the Windows API (windows-sys)"
        )]
        fn drop(&mut self) {
            use windows_sys::Win32::UI::WindowsAndMessaging::KillTimer;
            if self.0 != 0 {
                // SAFETY: the id is this thread's own timer, made in `start`.
                unsafe {
                    KillTimer(std::ptr::null_mut(), self.0);
                }
            }
            CLOSER_FEED.set(None);
        }
    }

    /// Closes this thread's open menu, if any, once the icon should go.
    /// Windows' menu loop hands timer messages on while the menu is open,
    /// so this runs there.
    #[expect(
        unsafe_code,
        reason = "a menu is closed from its own thread only through the Windows API (windows-sys)"
    )]
    extern "system" fn close_menu(_: HWND, _: u32, _: usize, _: u32) {
        use windows_sys::Win32::UI::WindowsAndMessaging::EndMenu;
        let closing = CLOSER_FEED.with_borrow(|feed| feed.as_ref().is_some_and(Feed::closing));
        if closing {
            // SAFETY: takes nothing; ends this thread's open menu, and does
            // nothing when none is open.
            unsafe {
                EndMenu();
            }
        }
    }

    /// Hands every waiting window message of this thread to its window.
    #[expect(
        unsafe_code,
        reason = "the tray icon's window messages are read only through the Windows API (windows-sys)"
    )]
    fn pump() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
        };
        let mut message = MSG::default();
        // SAFETY: `message` is a valid MSG the call writes; a null window
        // asks for every message of this thread.
        while unsafe { PeekMessageW(&raw mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
        {
            // SAFETY: `message` was just filled in by PeekMessageW.
            unsafe {
                TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }

    /// Waits up to [`TICK`] for a window message of this thread.
    #[expect(
        unsafe_code,
        reason = "waiting for window messages is done only through the Windows API (windows-sys)"
    )]
    fn wait() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT,
        };
        let millis = u32::try_from(TICK.as_millis()).unwrap_or(100);
        // SAFETY: no handles are given (count 0, null pointer); the call
        // only waits.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                0,
                std::ptr::null(),
                millis,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
}

#[cfg(windows)]
use std::cell::RefCell;
#[cfg(windows)]
use std::time::Instant;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::Foundation::LPARAM;
#[cfg(windows)]
use windows_sys::Win32::Foundation::LRESULT;
#[cfg(windows)]
use windows_sys::Win32::Foundation::WPARAM;
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::DefSubclassProc;
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::RemoveWindowSubclass;
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::SetWindowSubclass;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCDESTROY;
/// The guard's id among the window's message handlers ("RGWK").
#[cfg(windows)]
const GUARD: usize = 0x5247_574B;

/// How often refused close requests are noted in the log at most.
#[cfg(windows)]
const NOTE_EVERY: Duration = Duration::from_secs(60);

/// Counts refused close requests and says when to note them in the log:
/// the first at once, then at most once every [`NOTE_EVERY`], so a program
/// asking again and again cannot fill the log.
#[cfg(windows)]
#[derive(Debug, Default)]
struct Notes {
    /// Refusals not noted yet.
    since_noted: u64,
    /// When the last note was made.
    noted_at: Option<Instant>,
}

#[cfg(windows)]
impl Notes {
    /// A close request was refused at `now`: the number of refusals to
    /// note (this one and those not noted yet), or `None` to stay quiet.
    fn refused(&mut self, now: Instant) -> Option<u64> {
        self.since_noted = self.since_noted.saturating_add(1);
        if self
            .noted_at
            .is_some_and(|at| now.saturating_duration_since(at) < NOTE_EVERY)
        {
            return None;
        }
        self.noted_at = Some(now);
        Some(std::mem::take(&mut self.since_noted))
    }
}

#[cfg(windows)]
std::thread_local! {
    /// The notes of this thread's guarded window (the tray's one thread).
    static NOTES: RefCell<Notes> = RefCell::new(Notes::default());
}

/// Notes a refused close request in the log, as [`Notes`] allows.
#[cfg(windows)]
fn note_refused() {
    let Some(count) = NOTES.with_borrow_mut(|notes| notes.refused(Instant::now())) else {
        return;
    };
    let what = if count == 1 {
        "another program asked the tray icon's window to close".to_owned()
    } else {
        format!("{count} requests from other programs to close the tray icon's window")
    };
    tracing::info!(
        "{what}; it stays open, with the Gateway (only Quit, POST /shutdown, Ctrl+C or closing its console stop it; such requests are noted at most once a minute)"
    );
}

/// Makes `window`, of this thread, refuse requests to close it. Its own
/// ending (the Gateway exiting) still destroys it.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "a window's messages are watched only through the Windows API (windows-sys)"
)]
pub(crate) fn keep_open(window: HWND) -> Result<(), String> {
    // SAFETY: `window` is a window of this thread (Windows refuses one of
    // another thread), and `refuse_close` reads nothing through its
    // reference data, which is 0.
    if unsafe { SetWindowSubclass(window, Some(refuse_close), GUARD, 0) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

/// The guard: refuses `WM_CLOSE` and logs it; hands every other message
/// on, and takes itself off as the window is destroyed.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "a window's messages are handed on only through the Windows API (windows-sys)"
)]
extern "system" fn refuse_close(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_CLOSE {
        note_refused();
        return 0;
    }
    if message == WM_NCDESTROY {
        // SAFETY: takes this guard, added by `keep_open`, off `window`,
        // which is being destroyed on this thread.
        unsafe { RemoveWindowSubclass(window, Some(refuse_close), GUARD) };
    }
    // SAFETY: hands the message on, unchanged, to the window's next
    // handler, from within the window's own handling of it.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod icon_tests {
    use super::{PICTURE, menu_text};

    #[test]
    fn c3_9_progress_text_shows_in_the_menu_as_written() {
        assert_eq!(menu_text("Running - ready"), "Running - ready");
        assert_eq!(
            menu_text("Running - Downloading a&b\tc 5%"),
            "Running - Downloading a&&b c 5%"
        );
    }

    #[test]
    fn c3_9_the_picture_is_32_by_32_and_not_blank() {
        assert_eq!(PICTURE.len(), 32 * 32 * 4);
        assert!(PICTURE.chunks(4).any(|pixel| pixel[3] == 255));
    }
}

#[cfg(test)]
#[path = "tray-tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "tray-keep_open-tests.rs"]
mod keep_open_tests;
