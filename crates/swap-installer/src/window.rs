//! Windows message boxes for the questions and the last message.
//!
//! The boxes are shown only by release builds (`ask` and `tell`), so
//! no test ever opens a window; test builds answer with a stand-in. Which
//! buttons and icon a box gets ([`style`]) and which button was clicked
//! ([`answer`]) are worked out here and tested. The one call into Windows
//! is `show`, in its own file, the only one in this crate xtask allows
//! `unsafe` code in.

use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDNO, IDRETRY, IDYES, MB_DEFBUTTON2, MB_DEFBUTTON3, MB_ICONINFORMATION, MB_ICONQUESTION,
    MB_ICONWARNING, MB_OK, MB_RETRYCANCEL, MB_SETFOREGROUND, MB_YESNO, MB_YESNOCANCEL,
};

use crate::ask::{Answer, Buttons};

#[cfg(not(debug_assertions))]
mod show;

/// Every box's title.
pub const TITLE: &str = "Swap in the new Runvil Gateway";

/// A box's icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// A question.
    Question,
    /// Something is in the way, or went wrong.
    Warning,
    /// Done.
    Information,
}

/// The box's style: `buttons` (OK alone when `None`), `icon`, and brought
/// to the front, since the person has just double-clicked the file. The
/// default button, the one Enter presses, is the one that changes nothing
/// (No, or Cancel), so Enter never swaps or switches back by accident.
#[must_use]
pub fn style(buttons: Option<Buttons>, icon: Icon) -> u32 {
    let buttons = match buttons {
        None => MB_OK,
        Some(Buttons::YesNo) => MB_YESNO | MB_DEFBUTTON2,
        Some(Buttons::YesNoCancel) => MB_YESNOCANCEL | MB_DEFBUTTON3,
        Some(Buttons::RetryCancel) => MB_RETRYCANCEL | MB_DEFBUTTON2,
    };
    let icon = match icon {
        Icon::Question => MB_ICONQUESTION,
        Icon::Warning => MB_ICONWARNING,
        Icon::Information => MB_ICONINFORMATION,
    };
    buttons | icon | MB_SETFOREGROUND
}

/// The button a box's result names; anything else (Cancel, the box closed,
/// a box that could not be shown) changes nothing.
#[must_use]
pub fn answer(code: i32) -> Answer {
    match code {
        IDYES => Answer::Yes,
        IDNO => Answer::No,
        IDRETRY => Answer::Retry,
        _ => Answer::Cancel,
    }
}

/// Asks `question` in a message box (release builds only).
#[cfg(not(debug_assertions))]
#[must_use]
pub fn ask(question: &crate::ask::Question) -> Answer {
    let icon = if question.topic == crate::ask::Topic::StillRunning {
        Icon::Warning
    } else {
        Icon::Question
    };
    answer(show::show(
        &question.text,
        style(Some(question.buttons()), icon),
    ))
}

/// Shows `text` in a message box with an OK button (release builds only);
/// `good` for "done".
#[cfg(not(debug_assertions))]
pub fn tell(text: &str, good: bool) {
    let icon = if good {
        Icon::Information
    } else {
        Icon::Warning
    };
    let _ = show::show(text, style(None, icon));
}
