//! The questions the installer asks (PLAN-SWAP-INSTALLER.md, "Exactly what
//! it does"): what each is about, the buttons its message box offers, and
//! the answers. Release builds show them in Windows message boxes
//! (`crate::window`); `--yes` answers
//! them with [`put_in_answer`]; tests answer them with stand-ins and never
//! open a window.
//!
//! A plain message box has fixed buttons, so a question with three ways
//! says in its text what Yes, No and Cancel each do, and "Try again" is the
//! box's Retry button.

/// What a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    /// Put the new Gateway in (step 3). Yes / No.
    PutIn,
    /// This very build is in place: switch back to Workshop's own? Yes /
    /// No.
    SwitchBack,
    /// Another build of the new Gateway is in place: update it (Yes),
    /// switch back (No), or change nothing (Cancel).
    UpdateOrSwitchBack,
    /// There is no Gateway but Workshop's own is kept (a run stopped
    /// half-way): put the new one in (Yes), put Workshop's own back (No),
    /// or change nothing (Cancel).
    PutInOrPutBack,
    /// The Gateway or Workshop still runs from the folder: Retry once they
    /// are closed, or Cancel (step 4).
    StillRunning,
    /// A new Gateway is in place and Workshop's own was not kept: go on?
    /// Yes / No (step 5).
    NoBackup,
    /// Copy the `.runvil` folder first (Yes), go on without a copy (No), or
    /// change nothing (Cancel) (question 4).
    CopyRunvil,
}

/// The buttons a message box offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buttons {
    /// Yes and No.
    YesNo,
    /// Yes, No and Cancel.
    YesNoCancel,
    /// Retry and Cancel.
    RetryCancel,
}

/// The button clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Yes.
    Yes,
    /// No.
    No,
    /// Cancel, or the box closed.
    Cancel,
    /// Retry.
    Retry,
}

/// One question: what it is about and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// What it is about.
    pub topic: Topic,
    /// The text shown.
    pub text: String,
}

impl Topic {
    /// The buttons its box offers.
    #[must_use]
    pub fn buttons(self) -> Buttons {
        match self {
            Self::PutIn | Self::SwitchBack | Self::NoBackup => Buttons::YesNo,
            Self::UpdateOrSwitchBack | Self::PutInOrPutBack | Self::CopyRunvil => {
                Buttons::YesNoCancel
            }
            Self::StillRunning => Buttons::RetryCancel,
        }
    }
}

impl Buttons {
    /// The answer that changes nothing: No when there is no Cancel.
    #[must_use]
    pub fn declined(self) -> Answer {
        match self {
            Self::YesNo => Answer::No,
            Self::YesNoCancel | Self::RetryCancel => Answer::Cancel,
        }
    }

    /// Whether `answer` is one of these buttons.
    #[must_use]
    pub fn offers(self, answer: Answer) -> bool {
        match self {
            Self::YesNo => matches!(answer, Answer::Yes | Answer::No),
            Self::YesNoCancel => matches!(answer, Answer::Yes | Answer::No | Answer::Cancel),
            Self::RetryCancel => matches!(answer, Answer::Retry | Answer::Cancel),
        }
    }

    /// The buttons' names, as the test builds' stand-in box prints them.
    #[must_use]
    pub fn names(self) -> &'static str {
        match self {
            Self::YesNo => "Yes/No",
            Self::YesNoCancel => "Yes/No/Cancel",
            Self::RetryCancel => "Retry/Cancel",
        }
    }
}

impl Question {
    /// A question about `topic`.
    #[must_use]
    pub fn new(topic: Topic, text: String) -> Self {
        Self { topic, text }
    }

    /// The buttons its box offers.
    #[must_use]
    pub fn buttons(&self) -> Buttons {
        self.topic.buttons()
    }
}

/// `--yes`'s answer: whatever puts this new Gateway in, so it never
/// switches back and never waits for a running program. It never copies
/// the `.runvil` folder either: the copy needs its own yes, in its box.
#[must_use]
pub fn put_in_answer(topic: Topic) -> Answer {
    match topic {
        Topic::SwitchBack | Topic::CopyRunvil => Answer::No,
        Topic::StillRunning => Answer::Cancel,
        Topic::PutIn | Topic::UpdateOrSwitchBack | Topic::PutInOrPutBack | Topic::NoBackup => {
            Answer::Yes
        }
    }
}

/// An answer written as a word (`yes`, `no`, `cancel`, `retry`), as the
/// test builds' stand-in box takes them.
#[must_use]
pub fn parse_answer(word: &str) -> Option<Answer> {
    match word.trim().to_ascii_lowercase().as_str() {
        "yes" => Some(Answer::Yes),
        "no" => Some(Answer::No),
        "cancel" => Some(Answer::Cancel),
        "retry" => Some(Answer::Retry),
        _ => None,
    }
}
