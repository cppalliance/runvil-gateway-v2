//! These tests make hidden windows of Windows' own `STATIC` kind on the
//! test's thread, never a tray icon, and destroy them before they end, so
//! nothing is shown and nothing is left behind.

#![expect(
    unsafe_code,
    reason = "test windows are made, sent messages and destroyed only through the Windows API (windows-sys)"
)]

use super::NOTE_EVERY;
use super::Notes;
use super::keep_open;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::Foundation::LRESULT;
use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::UI::Shell::DefSubclassProc;
use windows_sys::Win32::UI::Shell::SetWindowSubclass;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;
use windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
use windows_sys::Win32::UI::WindowsAndMessaging::WS_OVERLAPPED;
/// `text` as a Windows wide string ending in a NUL.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A hidden top-level window of this thread, like the icon's own: never
/// shown, and closed by Windows' default handling when asked to close.
fn hidden_window() -> HWND {
    let class = wide("STATIC");
    // SAFETY: `class` names a system window class and outlives the call;
    // no name, parent, menu, instance or creation data is given.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    assert!(!window.is_null(), "{}", std::io::Error::last_os_error());
    window
}

/// Whether `window` still exists.
fn exists(window: HWND) -> bool {
    // SAFETY: only asks about the handle.
    unsafe { IsWindow(window) != 0 }
}

/// Sends `message` to `window`, as another program would.
fn send(window: HWND, message: u32) {
    // SAFETY: `window` is this thread's own window; the message carries
    // no pointers.
    unsafe { SendMessageW(window, message, 0, 0) };
}

/// Destroys `window`, this thread's own.
fn destroy(window: HWND) {
    // SAFETY: `window` is this thread's own window.
    unsafe { DestroyWindow(window) };
    assert!(!exists(window));
}

#[test]
fn c3_9_the_icons_window_stays_open_when_another_program_asks_it_to_close() {
    // The cause of the owner's bug of 2026-11-22 (12.10): asked to close,
    // a window left to Windows' default handling is destroyed, and the
    // icon with it, while the Gateway runs on.
    let unguarded = hidden_window();
    send(unguarded, WM_CLOSE);
    assert!(!exists(unguarded), "the stand-in window should close");
    // The icon's window refuses, and stays.
    let window = hidden_window();
    keep_open(window).unwrap();
    send(window, WM_CLOSE);
    send(window, WM_CLOSE);
    assert!(exists(window), "the icon's window was closed");
    // The Gateway's own ending still removes it.
    destroy(window);
}

/// Whether the window below the guard heard `TaskbarCreated`.
static HEARD_TASKBAR_CREATED: AtomicBool = AtomicBool::new(false);

/// Stands in for `tray-icon`'s own handling: records `TaskbarCreated`.
extern "system" fn record(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == taskbar_created() {
        HEARD_TASKBAR_CREATED.store(true, Ordering::Relaxed);
    }
    // SAFETY: hands the message on, unchanged, to the window's next
    // procedure.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// The message Explorer sends every top-level window when it starts again.
fn taskbar_created() -> u32 {
    let name = wide("TaskbarCreated");
    // SAFETY: `name` ends in a NUL and outlives the call.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

#[test]
fn c3_9_explorer_starting_again_still_reaches_the_icons_window() {
    // `tray-icon` adds the icon back on `TaskbarCreated`; the guard must
    // hand that message on.
    let window = hidden_window();
    // SAFETY: `window` is this thread's own; `record` handles every
    // message by handing it on.
    assert_ne!(unsafe { SetWindowSubclass(window, Some(record), 1, 0) }, 0);
    keep_open(window).unwrap();
    assert_ne!(taskbar_created(), 0);
    send(window, taskbar_created());
    assert!(HEARD_TASKBAR_CREATED.load(Ordering::Relaxed));
    destroy(window);
}

#[test]
fn c3_9_refused_closes_are_noted_at_most_once_a_minute_with_a_count() {
    // A program asking again and again must not fill the log.
    let mut notes = Notes::default();
    let start = std::time::Instant::now();
    let at = |seconds| start + std::time::Duration::from_secs(seconds);
    assert_eq!(notes.refused(at(0)), Some(1));
    assert_eq!(notes.refused(at(1)), None);
    assert_eq!(notes.refused(at(30)), None);
    // A minute on, the note counts every refusal since the last one.
    assert_eq!(notes.refused(start + NOTE_EVERY), Some(3));
    assert_eq!(notes.refused(at(61)), None);
    // After a quiet spell the next refusal is noted at once.
    assert_eq!(notes.refused(at(600)), Some(2));
    assert_eq!(NOTE_EVERY, std::time::Duration::from_secs(60));
}
