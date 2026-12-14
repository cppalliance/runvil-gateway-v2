//! A launch that found the instance lock held (C-3.3, C-3.5).
//!
//! It never serves beside the holder. It waits until the holder's
//! `gateway.json` is live (its `pid` is not this process's, and `/health`
//! answers 200), then hands over its Settings page (opened in the browser,
//! or its URL printed, [`super::hand_off`]) and exits 0, even when that
//! hand-over fails. A launch that had to wait for a Gateway still starting
//! opens no browser: it is a launch that raced that Gateway's start, such
//! as Workshop's (C-3.5 hands over only "while a live one exists"). It
//! exits 0 because Workshop's launcher fails a launched
//! process that exits before a live `gateway.json` exists. Meanwhile it
//! keeps asking for the lock: if the holder was a Gateway that is still
//! dying, Windows may release its lock a little late (C-3.8), and this
//! launch then takes it and serves. It gives up after 30 s, Workshop's own
//! limit (C-2.3). It never takes `gateway.json.lock` (C-3.4). (PLAN.md, the
//! conductor's sprint-1 choice.)

use gateway_platform::{InstanceGuard, InstanceLock, Live, PlatformError};
use std::path::Path;
use std::time::Duration;
use std::time::Instant;
/// How often the lock and `gateway.json` are looked at (Workshop's poll,
/// C-3.4).
pub(crate) const POLL: Duration = Duration::from_millis(25);
/// How long the wait lasts (Workshop's launch limit, C-2.3).
pub(crate) const WAIT: Duration = Duration::from_secs(30);

/// How the wait ended.
#[derive(Debug)]
pub(crate) enum Waited {
    /// The lock came free and this launch now holds it: serve.
    Lock(InstanceGuard),
    /// Another Gateway is live: exit 0, after handing over its Settings
    /// page when it was live `at_once` (C-3.5).
    Live {
        /// The live Gateway.
        live: Live,
        /// Whether it was live at the first look, so that this launch did
        /// not have to wait for a Gateway still starting.
        at_once: bool,
    },
    /// Neither happened within the wait.
    TimedOut,
}

/// Waits, as the module says, for the lock at `instance_lock` or a live
/// `discovery_file` of another process than `own_pid`, looking every `poll`
/// for at most `wait`. `waiting` is called once, right after the first
/// look (where the launch says it is waiting): only that look counts as
/// `at_once`, so a Gateway that goes live while the launch says so was
/// waited for (KNOWN-PROBLEMS.md, 16.7's push).
pub(crate) fn wait_for_winner(
    instance_lock: &Path,
    discovery_file: &Path,
    own_pid: u32,
    (poll, wait): (Duration, Duration),
    waiting: impl FnOnce(),
) -> Result<Waited, PlatformError> {
    let deadline = Instant::now() + wait;
    let mut at_once = true;
    let mut waiting = Some(waiting);
    loop {
        let found = look(instance_lock, discovery_file, own_pid, at_once)?;
        if let Some(waiting) = waiting.take() {
            waiting();
        }
        if let Some(found) = found {
            return Ok(found);
        }
        if Instant::now() >= deadline {
            return Ok(Waited::TimedOut);
        }
        at_once = false;
        std::thread::sleep(poll);
    }
}

/// One look: the lock if it came free, else another live Gateway.
fn look(
    instance_lock: &Path,
    discovery_file: &Path,
    own_pid: u32,
    at_once: bool,
) -> Result<Option<Waited>, PlatformError> {
    if let InstanceLock::Held(file) = gateway_platform::take_instance_lock(instance_lock)? {
        return Ok(Some(Waited::Lock(file)));
    }
    Ok(gateway_platform::live_elsewhere(discovery_file, own_pid)
        .map(|live| Waited::Live { live, at_once }))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::{Waited, wait_for_winner};
    use gateway_platform::{InstanceLock, take_instance_lock};

    /// A folder for one test inside the temporary folder, removed at the end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let count = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "rgw-unit-second-{test}-{}-{count}",
                std::process::id()
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let removed = fs::remove_dir_all(&self.0);
            if !std::thread::panicking() {
                removed.unwrap();
                assert!(!self.0.exists());
            }
        }
    }

    const POLL: Duration = Duration::from_millis(5);

    #[test]
    fn a_free_lock_is_taken() {
        let scratch = Scratch::new("free");
        let lock = scratch.0.join("gateway.instance.lock");
        let waited = wait_for_winner(
            &lock,
            &scratch.0.join("gateway.json"),
            1,
            (POLL, Duration::from_secs(10)),
            || {},
        )
        .unwrap();
        assert!(matches!(waited, Waited::Lock(_)), "{waited:?}");
    }

    #[test]
    fn a_held_lock_with_no_live_file_times_out() {
        let scratch = Scratch::new("held");
        let lock = scratch.0.join("gateway.instance.lock");
        let InstanceLock::Held(held) = take_instance_lock(&lock).unwrap() else {
            panic!("the free lock was not taken");
        };
        // A file naming this very process is not another Gateway.
        let file = scratch.0.join("gateway.json");
        fs::write(
            &file,
            format!("{{\"port\":1,\"pid\":{}}}", std::process::id()),
        )
        .unwrap();
        let waited = wait_for_winner(
            &lock,
            &file,
            std::process::id(),
            (POLL, Duration::from_millis(100)),
            || {},
        )
        .unwrap();
        assert!(matches!(waited, Waited::TimedOut), "{waited:?}");
        drop(held);
    }

    /// A Gateway that answers one `/health` with 200.
    fn healthy_server() -> (u16, std::thread::JoinHandle<()>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK
Content-Length: 15

{\"status\":\"ok\"}",
                )
                .unwrap();
        });
        (port, server)
    }

    /// The race seen in 16.7's push (KNOWN-PROBLEMS.md): the Gateway goes
    /// live just as the launch says it is waiting. Whatever is seen after
    /// that message was waited for, so the launch opens no browser.
    #[test]
    fn c3_5_a_gateway_live_only_after_the_waiting_message_was_waited_for() {
        let scratch = Scratch::new("race");
        let lock = scratch.0.join("gateway.instance.lock");
        let InstanceLock::Held(held) = take_instance_lock(&lock).unwrap() else {
            panic!("the free lock was not taken");
        };
        let file = scratch.0.join("gateway.json");
        let (port, server) = healthy_server();
        let waited = wait_for_winner(
            &lock,
            &file,
            std::process::id(),
            (POLL, Duration::from_secs(10)),
            || {
                fs::write(
                    &file,
                    format!("{{\"port\":{port},\"pid\":1,\"api_key\":\"k\"}}"),
                )
                .unwrap();
            },
        )
        .unwrap();
        assert!(
            matches!(waited, Waited::Live { at_once: false, .. }),
            "{waited:?}"
        );
        server.join().unwrap();
        drop(held);
    }
}
