//! Start-up, serving and the clean stop.
//!
//! The order (S-1.1, DECISIONS.md D-105): the test safeguard in test builds;
//! the command line, where `--version` and `--help` answer before any file is
//! touched; the run folder and the instance lock (C-3.3), before the log is
//! touched; the log, started and rotated only by the lock holder (C-12.5,
//! [`start_logging`]); the settings, written on first run; the profile
//! (C-12.2, S-1.2); the listener; the discovery file (C-1.2). A failure before
//! the discovery file is written goes to the log with its causes (to standard
//! error only, before logging starts), and the process exits with a non-zero
//! status; but a listener that cannot be bound keeps a Gateway showing a tray
//! in it until Quit, having let go of `gateway.json` and the instance lock,
//! until another Gateway starts ([`stopped`], S-1.28), as does serving that
//! stops by itself later. A launch that loses the lock never touches the
//! running Gateway's log. Once the discovery file is written, the Settings URL
//! is printed or opened as the command line asks ([`hand_off`], C-3.6; S-1.1
//! step 5) and the tray appears unless the launch serves headless ([`tray`],
//! C-3.9). A launch that finds the lock held waits for the holder instead of
//! serving, then hands over its Settings page ([`second`], C-3.5).
//!
//! Once serving, a background thread does the llama.cpp start-up work
//! (S-1.1 steps 6 and 7, [`crate::llama`]): it repairs an interrupted
//! install, looks for the model server program and, when none is found,
//! installs llama.cpp. Then, on the same thread, the profile's Hugging Face
//! models are downloaded and their model servers started (S-1.1 step 8,
//! [`crate::download`], [`crate::llama::load`]).
//!
//! Ctrl+C, closing the console window, `POST /shutdown` and the tray's Quit run
//! the same stop sequence (S-1.24, [`stop`]): `shutting down` is logged, event
//! streams end, no new connections are accepted, open ones get up to 10
//! seconds, every model server is stopped (S-1.20), the discovery file is
//! removed if it is still this process's (C-1.3), and the process exits with 0.
//! The public address (S-3.21), when on in the file, starts once serving, and
//! stops with the listeners.
//! The log first says which way the stop was asked for. Every wait in it has a
//! time limit, the async runtime's end included ([`RUNTIME_END_LIMIT`]), so the
//! process always exits. The tray icon stays meanwhile, as it was, and goes
//! last, as the process exits (milestone 12.10).

pub(crate) mod cli;
pub(crate) mod config_file;
pub(crate) mod connections;
pub(crate) mod diagnostics;
pub(crate) mod hand_off;
mod home_network;
pub(crate) mod places;
pub(crate) mod registry;
#[cfg(debug_assertions)]
pub(crate) mod safeguard;
pub(crate) mod second;
mod services;
pub(crate) mod stop;
mod stopped;
pub(crate) mod tray;

use self::cli::Launch;
use self::places::Places;
use self::services as svc;
use self::services::hf_area;
use self::services::start_up;
use self::stop::Stop;
use crate::http;
use crate::progress::Progress;
use crate::settings::SettingsError;
use gateway_platform::{
    InstanceGuard, InstanceLock, Level, PlatformError, Published, Secrets, Sink, causes, publish,
    sweep_orphans, take_instance_lock, withdraw,
};
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;
use tokio::net::TcpListener;
/// How long open connections get to finish after the stop begins (S-1.24).
const STOP_GRACE: Duration = Duration::from_secs(10);

/// This program's version, as the start-up line names it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long the end of a run waits for work still off the async runtime's
/// thread (a cache being cleared, say) before the process exits without it.
const RUNTIME_END_LIMIT: Duration = Duration::from_secs(5);

/// Why the Gateway could not start.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    /// The run folder could not be made.
    #[error("cannot make the run folder {}", path.display())]
    RunFolder {
        /// The folder.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The instance lock could not be opened or asked for.
    #[error("cannot take the instance lock {}", path.display())]
    Lock {
        /// The lock file.
        path: PathBuf,
        /// Why.
        #[source]
        source: PlatformError,
    },
    /// The async runtime could not start.
    #[error("cannot start the async runtime")]
    Runtime(#[source] io::Error),
    /// The settings could not be had.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// The listen address could not be bound.
    #[error("cannot listen on {address}")]
    Bind {
        /// The address from the settings.
        address: SocketAddr,
        /// Why.
        source: io::Error,
    },
    /// The bound address could not be read.
    #[error("cannot read the address the Gateway listens on")]
    LocalAddress(#[source] io::Error),
    /// The discovery file could not be written.
    #[error(transparent)]
    Discovery(#[from] PlatformError),
    /// The route table could not be built (R-25): two routes one request
    /// could reach, or a pattern that is not valid.
    #[error(transparent)]
    Routes(#[from] http::registry::TableError),
    /// The sign-in secret could not be chosen (S-3.3).
    #[error("cannot choose the sign-in secret: {0}")]
    Session(String),
    /// The secret location codes are made with could not be chosen
    /// (S-3.11).
    #[error("cannot choose the location-code secret: {0}")]
    Codes(String),
    /// The chat relay could not be made.
    #[error("cannot make the chat relay: {0}")]
    Relay(String),
    /// The HTTP client for Hugging Face could not be made.
    #[error("cannot set up the Hugging Face client: {0}")]
    Hf(String),
    /// `--profile` or `RUNVIL_PROFILE` names a profile the settings do not
    /// define (S-1.2).
    #[error("{0}")]
    Profile(String),
    /// Test builds: a folder the settings place is outside the temporary
    /// folder (R-41).
    #[cfg(debug_assertions)]
    #[error("{0}")]
    Safeguard(String),
    /// The server stopped without being asked to.
    #[error("the server stopped by itself: {0}")]
    ServerEnded(String),
}

/// Makes the run folder and takes the instance lock (S-1.1 step 2), before
/// the log is touched (D-105): logging starts ([`Sink::start`]) only once
/// the lock is held.
pub(crate) fn claim(places: &Places) -> Result<InstanceLock, StartError> {
    fs::create_dir_all(&places.run_dir)
        .map_err(|source| StartError::RunFolder {
            path: places.run_dir.clone(),
            source,
        })
        .and_then(|()| {
            take_instance_lock(&places.instance_lock).map_err(|source| StartError::Lock {
                path: places.instance_lock.clone(),
                source,
            })
        })
}

/// Starts logging into `sink` for this launch, which holds the instance
/// lock (S-1.1 step 3), sweeps orphaned temporary files in the Gateway's
/// state and run folders, and logs `notes` after any startup log problems.
pub(crate) fn start_logging(sink: &Sink, places: &Places, notes: &[String]) {
    for problem in sink
        .start(&places.logs_dir, &places.log_file)
        .iter()
        .chain(notes)
    {
        tracing::warn!("{problem}");
    }
    sweep_startup_orphans(places);
}

fn sweep_startup_orphans(places: &Places) {
    let mut swept = sweep_orphans(&places.state_dir, false)
        + sweep_orphans(&places.run_dir, true)
        + sweep_orphans(&places.cloudflared_dir(), false);
    if let Some(parent) = places.settings_file.parent()
        && parent != places.state_dir
    {
        swept += sweep_orphans(parent, false);
    }
    if swept > 0 {
        tracing::info!("removed {swept} leftover temporary file(s) from an interrupted run");
    }
}

/// Serves until stopped, holding `lock` until the end, or until serving
/// stopped on an error with the tray shown lets go of it (S-1.28). Logging
/// must be on.
pub(crate) fn serve(
    places: &Places,
    lock: InstanceGuard,
    (secrets, level): (&Secrets, &Level),
    (launch, profile): (Launch, Option<String>),
) -> ExitCode {
    // The tray icon, once shown; it goes last, as the process exits.
    let mut shown = None;
    // Let go of early when serving stopped with the tray shown (S-1.28).
    let mut lock = Some(lock);
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(StartError::Runtime)
        .and_then(|runtime| {
            run_then_end(
                runtime,
                serving(
                    places,
                    (secrets, level),
                    (launch, profile.as_deref()),
                    (&mut shown, &mut lock),
                ),
                RUNTIME_END_LIMIT,
            )
        });
    let code = match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("runvil-gateway failed: {}", causes(&error));
            ExitCode::FAILURE
        }
    };
    if let Some(tray) = shown {
        tray.end();
    }
    drop(lock);
    code
}

/// Runs `work` on `runtime` to its end, then ends the runtime, waiting up
/// to `limit` for work still running off its thread (S-1.24): what has not
/// ended by then is left to end with the process, so the exit never waits
/// on it.
fn run_then_end<T>(
    runtime: tokio::runtime::Runtime,
    work: impl Future<Output = T>,
    limit: Duration,
) -> T {
    let answer = runtime.block_on(work);
    runtime.shutdown_timeout(limit);
    answer
}

/// S-1.1 step 5 once serving on `port` with `key`: the Settings URL printed
/// or opened, as `launch` asks, off the runtime's one thread on a thread
/// left to run by itself, so opening a browser never holds up serving or
/// the stop; and the tray (C-3.9), unless the launch serves headless. Gives
/// the tray's status feed and the tray, when shown; the tray keeps the
/// login entry in `registry` (C-3.10).
fn hand_over(
    launch: Launch,
    port: u16,
    key: &str,
    places: &Places,
    (progress, stop): (&Progress, &Stop),
    registry: Arc<dyn self::registry::Registry>,
) -> (self::tray::Feed, Option<self::tray::Tray>) {
    let (hand_key, hand_places) = (key.to_owned(), places.clone());
    drop(std::thread::spawn(move || {
        self::hand_off::hand_off(
            launch,
            self::hand_off::When::Serving,
            port,
            &hand_key,
            &hand_places,
        );
    }));
    let feed = self::tray::Feed::new(progress);
    let settings_url = crate::auth::settings_url(port, key);
    let gateway = tray_gateway(stop, settings_url, places, registry);
    let tray = self::tray::show(launch, &feed, gateway);
    (feed, tray)
}

/// The tray's actions (C-3.9): `stop` for Quit, `settings_url` for
/// Settings, Workshop beside the Gateway, and the login entry in
/// `registry` (C-3.10).
fn tray_gateway(
    stop: &Stop,
    settings_url: String,
    places: &Places,
    registry: Arc<dyn self::registry::Registry>,
) -> self::tray::Gateway {
    self::tray::Gateway {
        stop: stop.clone(),
        settings_url,
        places: places.clone(),
        workshop: self::tray::workshop_beside_gateway(),
        registry,
        program: std::env::current_exe().ok(),
    }
}

/// Waits until the stop is asked for: Quit or `POST /shutdown`, Ctrl+C or
/// the console closing.
async fn stop_asked(stop: &Stop) {
    tokio::select! {
        () = stop.requested() => {}
        () = self::stop::from_console() => {}
    }
}

/// The stop's last step here (S-1.24): `gateway.json` is removed. The icon
/// goes after, as the process exits ([`serve`]; 12.10).
fn finish(places: &Places) {
    if let Err(error) = withdraw(&places.discovery_file, std::process::id()) {
        tracing::warn!("{}", causes(&error));
    }
}

/// The cloud model sheet, kept in the state folder, its address from
/// `RUNVIL_MODELS_SHEET_URL`, else the settings (E-1.23).
fn sheets(
    places: &Places,
    settings: &crate::settings::Settings,
) -> Result<Arc<crate::download::sheet::Sheets>, StartError> {
    let variable = std::env::var_os(crate::download::sheet::VARIABLE);
    crate::download::sheet::Sheets::new(
        &places.state_dir,
        variable,
        settings.cloud_models_url.clone(),
    )
    .map(Arc::new)
    .map_err(StartError::Relay)
}

/// The chat relay, keeping to the settings' limits, with their connections
/// and online models (S-16) and the web search (S-23.8).
fn relay(settings: &crate::settings::Settings) -> Result<crate::chat::Relay, String> {
    let relay = crate::chat::Relay::new(crate::chat::Limits::from_seconds(
        settings.keepalive_seconds,
        settings.first_token_seconds,
        settings.stream_stall_seconds,
    ))?;
    relay.providers.set(settings.online.clone());
    relay.search.set(settings.web_search.clone());
    Ok(relay)
}

/// Reads the settings, binds, publishes the discovery file and serves until
/// the stop is asked for (Ctrl+C or `POST /shutdown`), then runs the stop
/// sequence (S-1.24). If the listener cannot be bound, or serving stops by
/// itself, with the tray shown, the stop's work runs, then the exit waits
/// for Quit ([`stopped`], S-1.28).
/// The tray, once shown, is put in `shown`, for the exit to remove.
async fn serving(
    places: &Places,
    (secrets, level): (&Secrets, &Level),
    (launch, profile): (Launch, Option<&str>),
    (shown, lock): (&mut Option<self::tray::Tray>, &mut Option<InstanceGuard>),
) -> Result<(), StartError> {
    let (pid, registry) = (std::process::id(), self::registry::for_this_run());
    let (settings, places) =
        &self::config_file::read_settings(places, secrets, registry.as_ref(), pid)?;
    // S-1.1 step 4: the profile is chosen (C-12.2).
    let (profiles, start_up_models) = self::config_file::selection(settings, places, profile)?;
    let listener = match TcpListener::bind(settings.bind).await {
        Ok(listener) => listener,
        Err(source) => {
            let error = StartError::Bind {
                address: settings.bind,
                source,
            };
            return self::stopped::bind_failed(error, launch, places, registry, (shown, lock))
                .await;
        }
    };
    let address = listener.local_addr().map_err(StartError::LocalAddress)?;
    let key_text = settings.api_key.as_str();
    let published = Published::new(address.port(), key_text, pid, SystemTime::now(), VERSION)?;
    let (stop, progress) = (Stop::new(), Progress::new());
    let (models, system, library, loader, loads, token, downloads, manage) =
        svc::services(places, settings, secrets, &progress, &start_up_models)?;
    let view = self::config_file::view(settings, places, &library.scan_dirs(), secrets);
    let gate = Arc::new(http::Gate {
        port: address.port(),
        key: settings.api_key.clone(),
        named_keys: svc::named_keys(places),
        session: svc::session(&settings.api_key, secrets)?,
        check_host: address.ip().is_loopback(),
        trust_loopback: settings.trust_loopback,
        progress: progress.clone(),
        models: models.clone(),
        stop: stop.clone(),
        chat: relay(settings).map_err(StartError::Relay)?,
        system: Arc::clone(&system),
        library,
        hf: hf_area(places, settings, token.clone())?,
        request_limit: std::sync::atomic::AtomicUsize::new(settings.request_limit),
        allowed_sites: http::sites::AllowList::new(&settings.cors_origins),
        loads: Arc::clone(&loads),
        llama: Arc::clone(&manage),
        downloads: Arc::clone(&downloads),
        profiles: Arc::clone(&profiles),
        view: Arc::new(view),
        log_level: level.started(settings.log_level),
        sheets: sheets(places, settings)?,
        logs: svc::logs(places, secrets, &models),
        monitor: svc::monitor(settings, secrets),
        speed: svc::speed(settings, &models, &stop),
        tunnel: svc::tunnel(places),
        speech: svc::speech((settings, places), &profiles, &token),
    });
    let app = http::router(Arc::clone(&gate), http::Listener::Main)?;
    let home =
        self::home_network::listen(settings.home_network, address, self::home_network::address)
            .await;
    let (close, mut server) = self::home_network::spawn((listener, app), home, &gate)?;
    publish(&places.discovery_file, &published)?;
    svc::serving_started(&gate, settings);
    tracing::info!("runvil-gateway {VERSION} serving on http://{address}");
    let port = address.port();
    let key = settings.api_key.as_str();
    let (feed, tray) = hand_over(launch, port, key, places, (&progress, &stop), registry);
    start_up(
        places,
        settings,
        secrets,
        (loader, loads, token, manage),
        (system, start_up_models, feed.started()),
    );
    let outcome = tokio::select! {
        ended = &mut server => Err(StartError::ServerEnded(format!("{ended:?}"))),
        () = stop.requested() => Ok(()),
        () = self::stop::from_console() => Ok(()),
    };
    match (&outcome, &tray) {
        (Ok(()), _) => {
            tracing::info!("shutting down");
            // Ends the event streams, which never end by themselves (C-7.4).
            stop.request();
            self::stop::stop_work(&gate, close, Some(&mut server), STOP_GRACE).await;
        }
        // The stop's work is done with the error and its reason shown,
        // `gateway.json` and the lock are let go, and the tray keeps them
        // until Quit or another Gateway starts (S-1.28, D-135); then event
        // streams end and the icon goes as the process exits. Without a
        // tray the Gateway ends at once.
        (Err(error), Some(tray)) => {
            let work = self::stop::stop_work(&gate, close, None, STOP_GRACE);
            let gone = self::stopped::let_go(places, lock, Some(&gate.llama.job));
            let another =
                self::stopped::taken_elsewhere(&places.instance_lock, self::tray::LOOK_EVERY);
            self::stopped::hold(tray, error, (work, gone), (stop_asked(&stop), another)).await;
            stop.request();
        }
        (Err(_), None) => {}
    }
    *shown = tray;
    finish(places);
    if outcome.is_ok() {
        tracing::info!("stopped");
    }
    outcome
}

#[cfg(test)]
#[path = "startup-tests.rs"]
mod tests;
