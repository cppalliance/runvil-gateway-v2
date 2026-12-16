//! The public address through Cloudflare (S-3.21, S-3.22; feature 27,
//! milestones 18.5 and 18.6).
//!
//! `[server] public_tunnel` is off by default and nothing here turns it
//! on: only the owner does, by a hand edit or from the Settings page with
//! the sign-in cookie (the settings routes check that). When it is on,
//! [`Tunnel::start`] gets the program ([`download`] the first time),
//! listens on a loopback port of its own (`listener`), runs `cloudflared`
//! as a quick tunnel to it ([`run`]) and takes the
//! `https://<name>.trycloudflare.com` address it reports (`address`).
//! Requests through that listener count as from another computer and
//! always need the key (`http::Listener::Public`), and a caller that sends
//! too many wrong keys is refused for a while ([`tries`], the owner's
//! decision 620). The tunnel stops when it
//! is turned off at apply, and when the Gateway stops; if
//! `cloudflared` ends by itself, the state is `failed` with the reason and
//! a log line says so, until the next apply or start.

pub(crate) mod download;
pub(crate) mod run;
pub(crate) mod tries;

use crate::http::{PublicCaller, PublicTunnelGuard};
use schemars::JsonSchema;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Factory producing a fresh Axum [`axum::Router`] for the public tunnel listener
/// without coupling `tunnel` to `AppState` or `http::router`.
pub(crate) type RouterFactory = Arc<dyn Fn() -> Result<axum::Router, String> + Send + Sync>;
/// How often a running tunnel's program is looked at, to notice it ended.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// The tunnel's state, as `GET /admin/config` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    /// Not running.
    Off,
    /// Being downloaded or started.
    Starting,
    /// Running, at `address`.
    Running,
    /// It could not start at start-up, or ended by itself; see `error`.
    Failed,
}

/// `server.public_tunnel`'s report in `GET /admin/config`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Report {
    /// `off`, `starting`, `running` or `failed`.
    pub(crate) state: State,
    /// The public address while running, else null.
    pub(crate) address: Option<String>,
    /// Why it failed, while failed, else null.
    pub(crate) error: Option<String>,
}

/// What runs while the tunnel is up.
#[derive(Debug)]
struct Up {
    /// `cloudflared`.
    process: Arc<self::run::Process>,
    /// Ends the public address's listener.
    close: watch::Sender<bool>,
}

/// The state, and what runs.
#[derive(Debug)]
struct Inner {
    report: Report,
    up: Option<Up>,
    /// `cloudflared` while it starts, so a stop ends it at once.
    starting: Option<Arc<self::run::Process>>,
    /// Counts the starts, so a late watcher never touches a newer one.
    generation: u64,
}

/// The public address; one per Gateway.
#[derive(Debug)]
pub(crate) struct Tunnel {
    inner: Mutex<Inner>,
    /// `<home>/.runvil/cloudflared`, where the program is kept.
    folder: PathBuf,
    /// GitHub's API address (`RUNVIL_GITHUB_API_URL`), for the download.
    github_api: Option<String>,
    /// How long the program gets to report its address.
    limit: Duration,
    /// The wrong-key tries through it, emptied whenever it
    /// stops or fails.
    tries: self::tries::Tries,
}

impl Tunnel {
    /// Off, keeping the program in `folder`, downloading it from GitHub at
    /// `github_api` (GitHub itself when `None`).
    pub(crate) fn new(folder: PathBuf, github_api: Option<String>) -> Self {
        Self::with_limit(folder, github_api, self::run::ADDRESS_LIMIT)
    }

    /// The same, giving the program `limit` to report its address.
    pub(crate) fn with_limit(folder: PathBuf, github_api: Option<String>, limit: Duration) -> Self {
        Self {
            inner: Mutex::new(Inner {
                report: Report {
                    state: State::Off,
                    address: None,
                    error: None,
                },
                up: None,
                starting: None,
                generation: 0,
            }),
            folder,
            github_api,
            limit,
            tries: self::tries::Tries::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The report now.
    pub(crate) fn report(&self) -> Report {
        self.lock().report.clone()
    }

    /// Whether it is running or starting.
    pub(crate) fn is_up(&self) -> bool {
        matches!(self.lock().report.state, State::Running | State::Starting)
    }

    /// Whether `authority` (a `Host` value) is the public address's own
    /// name while it runs: the name, letter case ignored, with no port or
    /// `:443`.
    pub(crate) fn admits_host(&self, authority: &[u8]) -> bool {
        let inner = self.lock();
        let (State::Running, Some(address)) = (inner.report.state, &inner.report.address) else {
            return false;
        };
        let name = self::host(address).as_bytes();
        let authority = authority.trim_ascii();
        let authority = authority.strip_suffix(b":443").unwrap_or(authority);
        authority.eq_ignore_ascii_case(name)
    }

    /// Whether `origin` (an `Origin` value) is the public address while it
    /// runs.
    pub(crate) fn is_origin(&self, origin: &[u8]) -> bool {
        let inner = self.lock();
        matches!(
            (inner.report.state, &inner.report.address),
            (State::Running, Some(address)) if origin.trim_ascii().eq_ignore_ascii_case(address.as_bytes())
        )
    }

    /// Starts the tunnel, serving routes produced by `router_factory`: the
    /// program (downloaded the first time), its listener and `cloudflared`,
    /// waiting for the address.
    pub(crate) async fn start(
        self: &Arc<Self>,
        router_factory: &RouterFactory,
    ) -> Result<String, String> {
        self.start_counted(router_factory).await.0
    }

    /// [`Tunnel::start`], with the start's generation.
    async fn start_counted(
        self: &Arc<Self>,
        router_factory: &RouterFactory,
    ) -> (Result<String, String>, u64) {
        let generation = match self.begin() {
            Ok(generation) => generation,
            Err(address) => return (Ok(address), 0),
        };
        let started = self.bring_up(router_factory, generation).await;
        (self.started(started, generation), generation)
    }

    /// Marks a start begun: its generation, or the address when it runs
    /// already.
    fn begin(&self) -> Result<u64, String> {
        let mut inner = self.lock();
        if let (State::Running, Some(address)) = (inner.report.state, &inner.report.address) {
            return Err(address.clone());
        }
        inner.generation += 1;
        inner.report = Report {
            state: State::Starting,
            address: None,
            error: None,
        };
        Ok(inner.generation)
    }

    /// Keeps `process`, of the start `generation`, where [`Tunnel::stop`]
    /// ends it at once; false (and nothing kept) when that start is no
    /// longer the current one.
    fn register(&self, generation: u64, process: &Arc<self::run::Process>) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        inner.starting = Some(Arc::clone(process));
        true
    }

    /// Ends the start `generation`: whether it is still the current one;
    /// only then is the process it kept let go, so a start a stop overtook
    /// never touches a newer start's.
    #[cfg(test)]
    fn finish(&self, generation: u64) -> bool {
        finish(&mut self.lock(), generation)
    }

    /// Takes the outcome of the start `generation` into the state.
    fn started(
        self: &Arc<Self>,
        started: Result<(Up, String), String>,
        generation: u64,
    ) -> Result<String, String> {
        // One lock from the check to the new state, so no stop comes between.
        let mut inner = self.lock();
        if !finish(&mut inner, generation) {
            // Stopped meanwhile: what started is ended as it drops.
            return Err("the public address was turned off while it started".to_owned());
        }
        match started {
            Ok((up, address)) => {
                let process = Arc::clone(&up.process);
                inner.up = Some(up);
                inner.report = Report {
                    state: State::Running,
                    address: Some(address.clone()),
                    error: None,
                };
                drop(inner);
                tracing::info!("the public address is running: {address}");
                self.watch(process, generation);
                Ok(address)
            }
            Err(why) => {
                inner.report.state = State::Off;
                Err(why)
            }
        }
    }

    /// The program, its listener and `cloudflared` running, with the
    /// address. The program is checked against its record first, and
    /// downloaded when it is missing or does not match ([`download::ensure`]).
    /// While it waits for the address, `cloudflared` is kept where
    /// [`Tunnel::stop`] ends it at once, if the start `generation` is still
    /// the current one.
    async fn bring_up(
        &self,
        router_factory: &RouterFactory,
        generation: u64,
    ) -> Result<(Up, String), String> {
        let program = self::download::ensure(self.github_api.as_deref(), &self.folder).await?;
        let bound = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| format!("cannot listen on this computer: {error}"))?;
        let port = bound
            .local_addr()
            .map_err(|error| format!("cannot read the listener's port: {error}"))?
            .port();
        let (process, lines) = self::run::spawn(&program, port)?;
        let process = Arc::new(process);
        if !self.register(generation, &process) {
            process.end();
            return Err("the public address was turned off while it started".to_owned());
        }
        let address = match self::run::address(lines, self.limit).await {
            Ok(address) => address,
            Err(why) => {
                process.end();
                return Err(why);
            }
        };
        let close = self::serve(router_factory, bound)?;
        Ok((Up { process, close }, address))
    }

    /// Notices `process` ending by itself: the state is then `failed`.
    fn watch(self: &Arc<Self>, process: Arc<self::run::Process>, generation: u64) {
        let tunnel = Arc::downgrade(self);
        drop(tokio::spawn(async move {
            loop {
                tokio::time::sleep(WATCH_EVERY).await;
                let Some(tunnel) = tunnel.upgrade() else {
                    return;
                };
                if tunnel.lock().generation != generation {
                    return;
                }
                if let Some(why) = process.ended() {
                    tunnel.failed(generation, why);
                    return;
                }
            }
        }));
    }

    /// At start-up: when `on` in the file, starts it off the
    /// runtime's thread (the download writes to disk); a failure leaves it
    /// `failed` with the reason and a log line, and the Gateway serves on.
    pub(crate) fn launch(self: &Arc<Self>, router_factory: RouterFactory, on: bool) {
        if !on {
            return;
        }
        let tunnel = Arc::clone(self);
        let runtime = tokio::runtime::Handle::current();
        drop(tokio::task::spawn_blocking(move || {
            if let (Err(why), generation) = runtime.block_on(tunnel.start_counted(&router_factory))
            {
                tunnel.failed_at_launch(generation, why);
            }
        }));
    }

    /// The start `generation` at start-up failed for `why`: `failed`, with
    /// a log line, unless a stop came since (turned off at apply, or the
    /// Gateway stopping): then it stays `off`, with no error.
    fn failed_at_launch(&self, generation: u64, why: String) {
        let mut inner = self.lock();
        if inner.generation != generation || inner.report.state != State::Off {
            return;
        }
        tracing::error!("the public address could not start: {why}; serving this computer only");
        inner.report.state = State::Failed;
        inner.report.error = Some(why);
    }

    /// Shows it running at `address`, with nothing running (tests of the
    /// requests through it).
    #[cfg(test)]
    pub(crate) fn running_for_tests(&self, address: &str) {
        self.lock().report = Report {
            state: State::Running,
            address: Some(address.to_owned()),
            error: None,
        };
    }

    /// Marks the start `generation` failed for `why`, if it is still the
    /// current one, ending what runs.
    fn failed(&self, generation: u64, why: String) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        tracing::error!("the public address stopped: {why}; serving this computer only");
        if let Some(up) = inner.up.take() {
            let _ = up.close.send(true);
        }
        self.tries.clear();
        inner.report = Report {
            state: State::Failed,
            address: None,
            error: Some(why),
        };
    }

    /// Stops the tunnel: `cloudflared` is ended, also while it starts, and
    /// its listener closed, never waiting; the wrong-key tries are
    /// forgotten. Nothing else when it is off.
    pub(crate) fn stop(&self) {
        let mut inner = self.lock();
        inner.generation += 1;
        let up = inner.up.take();
        let starting = inner.starting.take();
        inner.report = Report {
            state: State::Off,
            address: None,
            error: None,
        };
        drop(inner);
        self.tries.clear();
        // One still starting is ended now, not after its wait for the address.
        if let Some(process) = starting {
            process.end();
        }
        if let Some(up) = up {
            up.process.end();
            let _ = up.close.send(true);
            tracing::info!("the public address is stopped");
        }
    }
}

/// The method `finish`, for a caller that already holds the lock.
fn finish(inner: &mut Inner, generation: u64) -> bool {
    let current = inner.generation == generation;
    if current {
        inner.starting = None;
    }
    current
}

/// The domain every quick tunnel's address is under.
const DOMAIN: &str = ".trycloudflare.com";

/// Names that are Cloudflare's own service, never a quick tunnel.
const SERVICE_NAMES: [&str; 2] = ["api", "www"];

/// The quick-tunnel address `line` reports, in lower case: `https://<name>.
/// trycloudflare.com`, ending there, on a line that is no error line.
pub(crate) fn find(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") || line.contains("ERR") {
        return None;
    }
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("https://") {
        let before = &rest[..at];
        let after = &rest[at + "https://".len()..];
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
            .unwrap_or(after.len());
        let host = after[..end].trim_end_matches('.');
        if !before.contains(['"', '\''])
            && host.strip_suffix(DOMAIN).is_some_and(quick_tunnel_name)
            && !after[end..].starts_with(['@', ':'])
        {
            return Some(format!("https://{host}"));
        }
        rest = after;
    }
    None
}

/// Whether `name` (lower case) is a quick tunnel's: one label of letters,
/// digits and dashes, with a dash inside it, not a service name.
fn quick_tunnel_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name.contains('-')
        && !SERVICE_NAMES.contains(&name)
}

/// The host name of `address` (`https://<host>`).
pub(crate) fn host(address: &str) -> &str {
    address.strip_prefix("https://").unwrap_or(address)
}

impl PublicTunnelGuard for Tunnel {
    fn is_origin(&self, origin: &[u8]) -> bool {
        Tunnel::is_origin(self, origin)
    }

    fn admits_host(&self, authority: &[u8]) -> bool {
        Tunnel::admits_host(self, authority)
    }

    fn admit_caller(
        &self,
        headers: &axum::http::HeaderMap,
        now: Instant,
    ) -> Result<PublicCaller, Duration> {
        self.tries.admit(headers, now).map(|caller| match caller {
            self::tries::Caller::Address(ip) => PublicCaller::Address(ip),
            self::tries::Caller::Unknown => PublicCaller::Unknown,
        })
    }

    fn note_success(&self, caller: PublicCaller, now: Instant) {
        let caller = match caller {
            PublicCaller::Address(ip) => self::tries::Caller::Address(ip),
            PublicCaller::Unknown => self::tries::Caller::Unknown,
        };
        self.tries.succeeded(caller, now);
    }

    fn note_failure(&self, caller: PublicCaller, now: Instant) -> Option<Duration> {
        let caller = match caller {
            PublicCaller::Address(ip) => self::tries::Caller::Address(ip),
            PublicCaller::Unknown => self::tries::Caller::Unknown,
        };
        self.tries.failed(caller, now)
    }
}

use tokio::net::TcpListener;

/// Serves the public address's listener on `bound` using `router_factory`, on
/// a task of its own, until the switch it gives is turned on or dropped; open
/// connections then finish as the main listener's do.
pub(crate) fn serve(
    router_factory: &RouterFactory,
    bound: TcpListener,
) -> Result<watch::Sender<bool>, String> {
    let app = router_factory()?;
    let (close, mut closing) = watch::channel(false);
    let closed = async move {
        let _ = closing.wait_for(|closed| *closed).await;
    };
    drop(tokio::spawn(crate::startup::connections::serve(
        bound, app, closed,
    )));
    Ok(close)
}

#[cfg(test)]
#[path = "tunnel-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tunnel-address-tests.rs"]
mod address_tests;
