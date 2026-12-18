//! Windows system tray icon, menu and message loop (C-3.9).

use std::cell::RefCell;
use std::time::{Duration, Instant};

use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::UI::Shell::DefSubclassProc;
use windows_sys::Win32::UI::Shell::RemoveWindowSubclass;
use windows_sys::Win32::UI::Shell::SetWindowSubclass;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCDESTROY;

use super::{Choice, Entry, Feed, Gateway, PICTURE, TICK, TOOLTIP, layout, react};

/// Builds the menu from [`layout`], shows the icon and runs its loop.
pub(in crate::startup) fn run(feed: &Feed, gateway: &Gateway) -> Result<(), String> {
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
                // The tick shows the registry, not the click.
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
            // Greyed once serving stopped.
            if let Some(settings) = &settings {
                settings.set_enabled(feed.serving());
            }
            // The reason right under the status line.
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
    while unsafe { PeekMessageW(&raw mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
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

/// `text` as a Windows menu shows it as written: `&` marks a shortcut
/// letter there, so it is doubled, and a tab would start a shortcut column.
#[cfg_attr(
    all(not(windows), not(test)),
    expect(dead_code, reason = "the tray is built only for Windows")
)]
fn menu_text(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
}

/// The guard's id among the window's message handlers ("RGWK").
const GUARD: usize = 0x5247_574B;

/// How often refused close requests are noted in the log at most.
const NOTE_EVERY: Duration = Duration::from_secs(60);

/// Counts refused close requests and says when to note them in the log:
/// the first at once, then at most once every [`NOTE_EVERY`], so a program
/// asking again and again cannot fill the log.
#[derive(Debug, Default)]
struct Notes {
    /// Refusals not noted yet.
    since_noted: u64,
    /// When the last note was made.
    noted_at: Option<Instant>,
}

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

std::thread_local! {
    /// The notes of this thread's guarded window (the tray's one thread).
    static NOTES: RefCell<Notes> = RefCell::new(Notes::default());
}

/// Notes a refused close request in the log, as [`Notes`] allows.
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
#[expect(
    unsafe_code,
    reason = "a window's messages are watched only through the Windows API (windows-sys)"
)]
pub(in crate::startup) fn keep_open(window: HWND) -> Result<(), String> {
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
mod menu_text_tests {
    use super::menu_text;

    #[test]
    fn c3_9_progress_text_shows_in_the_menu_as_written() {
        assert_eq!(menu_text("Running - ready"), "Running - ready");
        assert_eq!(
            menu_text("Running - Downloading a&b\tc 5%"),
            "Running - Downloading a&&b c 5%"
        );
    }
}

#[cfg(test)]
#[path = "../tray-keep_open-tests.rs"]
mod keep_open_tests;
