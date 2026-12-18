//! The StatusNotifierWatcher the tray registers its item with, and the
//! registration retry/re-register state machine.

use std::time::{Duration, Instant};

/// The watcher's bus name.
pub(in crate::startup::tray) const DESTINATION: &str = "org.kde.StatusNotifierWatcher";
/// The watcher's object path.
pub(in crate::startup::tray) const PATH: &str = "/StatusNotifierWatcher";
/// The watcher's interface and bus name.
pub(in crate::startup::tray) const INTERFACE: &str = "org.kde.StatusNotifierWatcher";
/// The method that registers a StatusNotifierItem.
pub(in crate::startup::tray) const REGISTER: &str = "RegisterStatusNotifierItem";

/// How long the first retry waits after the watcher is missing.
pub(in crate::startup::tray) const INITIAL_RETRY: Duration = Duration::from_millis(500);
/// The longest wait between registration retries while unregistered.
pub(in crate::startup::tray) const MAX_RETRY: Duration = Duration::from_secs(4);
/// How long the tray waits for a `StatusNotifierWatcher` at start-up before
/// serving without an icon; long enough for a `--login` panel to come up.
pub(in crate::startup::tray) const STARTUP_BUDGET: Duration = Duration::from_secs(15);

/// Why the tray's watcher loop must end instead of retrying forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::startup::tray) enum GiveUp {
    /// Serving stopped while no watcher registration exists, so no icon is
    /// visible to offer Quit.
    UnregisteredWhileNotServing,
    /// No watcher appeared within [`STARTUP_BUDGET`] while serving.
    NoWatcher,
}

/// A log-worthy registration transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::startup::tray) enum Notice {
    /// No log line: the state did not change in a way worth logging.
    None,
    /// The watcher is not there yet: log once while waiting.
    Waiting,
    /// The tray registered with the watcher (first time or again).
    Registered,
}

/// Registration state with `org.kde.StatusNotifierWatcher`: retries while
/// unregistered with bounded exponential backoff, and attempts at once when
/// the watcher appears or its owner changes.
#[derive(Debug)]
pub(in crate::startup::tray) struct Registration {
    registered: bool,
    ever_registered: bool,
    failures: u32,
    attempts: u32,
    next_attempt: Instant,
    waiting_logged: bool,
}

impl Registration {
    /// Starts unregistered, due for an attempt at `now`.
    pub(in crate::startup::tray) fn new(now: Instant) -> Self {
        Self {
            registered: false,
            ever_registered: false,
            failures: 0,
            attempts: 0,
            next_attempt: now,
            waiting_logged: false,
        }
    }

    /// Whether the tray loop should end at `now` instead of waiting or
    /// retrying: either serving stopped while the item is unregistered (no
    /// visible icon means no Quit can come), or no watcher registered within
    /// [`STARTUP_BUDGET`] from `started` while serving. Once registered at
    /// least once, a serving Gateway keeps following watcher restarts.
    ///
    /// Before the first registration attempt has run while never registered,
    /// `!serving` alone does not give up: on a `bind_failed` launch serving
    /// has already stopped, but the error tray must still try to register (and
    /// stay alive when a watcher answers). Once an attempt has run, or the
    /// item was registered before, an unregistered stopped Gateway exits.
    pub(in crate::startup::tray) fn give_up(
        &self,
        now: Instant,
        serving: bool,
        started: Instant,
    ) -> Option<GiveUp> {
        if !serving && !self.registered && (self.ever_registered || self.attempts >= 1) {
            Some(GiveUp::UnregisteredWhileNotServing)
        } else if serving
            && !self.ever_registered
            && now.saturating_duration_since(started) >= STARTUP_BUDGET
        {
            Some(GiveUp::NoWatcher)
        } else {
            None
        }
    }

    /// Whether a registration attempt is due at `now`.
    pub(in crate::startup::tray) fn due(&self, now: Instant) -> bool {
        !self.registered && now >= self.next_attempt
    }

    /// When the next attempt is due, meaningful while unregistered.
    #[cfg(test)]
    pub(in crate::startup::tray) fn next_attempt(&self) -> Instant {
        self.next_attempt
    }

    /// Records a failed attempt at `now`, scheduling the next attempt with
    /// bounded backoff; `Notice::Waiting` only on the first failure in a wait.
    pub(in crate::startup::tray) fn failed(&mut self, now: Instant) -> Notice {
        self.registered = false;
        self.attempts = self.attempts.saturating_add(1);
        let delay = INITIAL_RETRY
            .saturating_mul(1_u32 << self.failures.min(4))
            .min(MAX_RETRY);
        self.failures = self.failures.saturating_add(1);
        self.next_attempt = now + delay;
        if self.waiting_logged {
            Notice::None
        } else {
            self.waiting_logged = true;
            Notice::Waiting
        }
    }

    /// Records a successful registration; `Notice::Registered` only on a
    /// transition from unregistered to registered.
    pub(in crate::startup::tray) fn succeeded(&mut self) -> Notice {
        let was_registered = self.registered;
        self.attempts = self.attempts.saturating_add(1);
        self.registered = true;
        self.ever_registered = true;
        self.failures = 0;
        self.waiting_logged = false;
        if was_registered {
            Notice::None
        } else {
            Notice::Registered
        }
    }

    /// The watcher's bus name appeared, changed owner, or vanished at `now`:
    /// re-register at once when it has an owner, otherwise wait one retry step.
    pub(in crate::startup::tray) fn watcher_changed(&mut self, now: Instant, has_owner: bool) {
        self.registered = false;
        self.failures = 0;
        self.waiting_logged = false;
        self.next_attempt = if has_owner { now } else { now + INITIAL_RETRY };
    }
}

#[cfg(test)]
mod tests {
    use super::{GiveUp, Notice, Registration, STARTUP_BUDGET};
    use std::time::{Duration, Instant};

    #[test]
    fn c3_9_bind_failed_attempts_registration_before_giving_up() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        // On a bind_failed launch serving is already stopped, but no
        // registration attempt has run yet: do not give up before trying.
        assert_eq!(registration.give_up(start, false, start), None);
        assert!(registration.due(start));

        // The first attempt succeeds: the error tray stays alive until Quit,
        // however long serving has been stopped.
        assert_eq!(registration.succeeded(), Notice::Registered);
        assert_eq!(
            registration.give_up(start + Duration::from_secs(3600), false, start),
            None
        );
    }

    #[test]
    fn c3_9_bind_failed_exits_when_the_first_registration_fails() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        assert_eq!(registration.give_up(start, false, start), None);
        assert!(registration.due(start));
        // No watcher answered the first attempt: no icon can show the error
        // menu or offer Quit, so the stopped Gateway exits at once.
        assert_eq!(registration.failed(start), Notice::Waiting);
        assert_eq!(
            registration.give_up(start, false, start),
            Some(GiveUp::UnregisteredWhileNotServing)
        );
        // A serving Gateway keeps waiting for the watcher while unregistered.
        assert_eq!(registration.give_up(start, true, start), None);
    }

    #[test]
    fn c3_9_unregistered_tray_exits_at_once_when_serving_stops() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        // Starting while already not serving tries registration once first.
        assert_eq!(registration.give_up(start, false, start), None);
        assert!(registration.due(start));
        assert_eq!(registration.failed(start), Notice::Waiting);
        assert_eq!(
            registration.give_up(start, false, start),
            Some(GiveUp::UnregisteredWhileNotServing)
        );

        let mut registered = Registration::new(start);
        assert_eq!(registered.succeeded(), Notice::Registered);
        // With a visible icon a stopped Gateway stays, so Quit is reachable.
        assert_eq!(
            registered.give_up(start + Duration::from_secs(60), false, start),
            None
        );
        // The watcher vanishing leaves no icon, so a stopped Gateway exits.
        registered.watcher_changed(start + Duration::from_secs(61), false);
        assert_eq!(
            registered.give_up(start + Duration::from_secs(61), false, start),
            Some(GiveUp::UnregisteredWhileNotServing)
        );
    }

    #[test]
    fn c3_9_initial_watcher_wait_has_a_fixed_startup_budget() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        let before = start
            + STARTUP_BUDGET
                .checked_sub(Duration::from_millis(1))
                .unwrap();
        assert_eq!(registration.give_up(before, true, start), None);
        let deadline = start + STARTUP_BUDGET;
        assert_eq!(
            registration.give_up(deadline, true, start),
            Some(GiveUp::NoWatcher)
        );
        // Once registered, panel restarts are followed while serving with no
        // startup budget.
        assert_eq!(registration.succeeded(), Notice::Registered);
        let long_after = deadline + Duration::from_secs(3600);
        assert_eq!(registration.give_up(long_after, true, start), None);
        registration.watcher_changed(long_after, true);
        assert_eq!(registration.give_up(long_after, true, start), None);
        // A stopped Gateway whose watcher is gone still exits.
        assert_eq!(
            registration.give_up(long_after, false, start),
            Some(GiveUp::UnregisteredWhileNotServing)
        );
    }
}
