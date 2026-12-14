//! The Runvil Gateway executable, `runvil-gateway`.
//!
//! It serves Runvil Workshop and other programs on a loopback port it
//! publishes in `<home>/.runvil/run/gateway.json`. The start-up order is in
//! [`startup`].
//!
//! The test safeguard (R-41) is compiled in exactly when debug assertions are
//! on: every `cargo build`, `cargo test` and `cargo nextest run` build, so no
//! test has to ask for it, and never `cargo build --release`, so users never
//! get it. It runs before anything else.

mod auth;
mod chat;
mod discovery;
mod docs;
mod download;
mod downloads;
mod hf;
mod http;
mod library;
mod llama;
mod log;
mod progress;
mod settings;
mod speech;
mod startup;
mod system;
mod tunnel;
mod web;

// Cargo builds this executable alongside fuzz tests; link the coverage
// runtime for that instrumented build as well as for the test target.
#[cfg(fuzzing)]
use bolero as _;

use std::io::Write as _;
use std::process::ExitCode;

use discovery::InstanceLock;
use startup::cli::{self, Asked, Launch};
use startup::hand_off::When;
use startup::places::Places;
#[cfg(debug_assertions)]
use startup::safeguard;
use startup::second::Waited;

// `dirs` serves only the safeguard; naming it here keeps Cargo from calling
// it unused in release builds.
#[cfg(not(debug_assertions))]
use dirs as _;

#[cfg(all(test, not(debug_assertions)))]
compile_error!("test builds need debug assertions on, so the test safeguard (R-41) is compiled in");

/// The fixed text the swap installer tells this Gateway from Workshop's own
/// by, reading the file, never running it (PLAN-SWAP-INSTALLER.md,
/// OVERNIGHT-DECISIONS.md 499; the same text is `MARK` in
/// `crates/swap-installer/src/payload.rs`). Kept in every build.
#[used]
static SWAP_MARK: [u8; 64] = *b"runvil-gateway-v2 swap mark 5f0c9e2a-8b14-4d6e-a3c7-91d2e6b04f38";

/// Program entry point.
fn main() -> ExitCode {
    std::hint::black_box(&SWAP_MARK);
    let var = |name: &str| std::env::var_os(name);
    let command_line = cli::parse(std::env::args_os());
    // `--scan-dir` folders are places too (S-1.5, R-41.3); a relative one is
    // read from the working folder.
    let working_dir = std::env::current_dir().unwrap_or_default();
    let places = Places::from_env(var)
        .map(|places| places.with_scan_dir_args(command_line.scan_dirs(), working_dir));
    // The settings files the command line and the environment name are
    // judged from their text before any file is looked at (R-41).
    #[cfg(debug_assertions)]
    if let Err(refusal) = guard(&places, named_settings_files(&command_line)) {
        say(&refusal);
        return ExitCode::FAILURE;
    }
    let places = places.map(|places| {
        let chosen = places
            .settings_candidates(command_line.config(), var)
            .choose(std::path::Path::is_file);
        places
            .with_settings_file(chosen.path)
            .with_passed_over(chosen.passed_over)
    });
    #[cfg(debug_assertions)]
    if let Err(refusal) = guard(&places, Vec::new()) {
        say(&refusal);
        return ExitCode::FAILURE;
    }
    let profile = command_line.profile();
    let config = command_line.config();
    let (launch, install) = match command_line.answer() {
        Asked::Serve(launch) => (launch, None),
        Asked::InstallLlama(options) => (Launch::default(), Some(options)),
        Asked::Diagnostics => {
            // Needs no home folder (S-1.27; runvil-gateway#2).
            let without_home = places
                .is_err()
                .then(|| startup::diagnostics::config_without_home(config, var))
                .flatten();
            startup::diagnostics::print(places.as_ref().ok(), without_home);
            return ExitCode::SUCCESS;
        }
        Asked::Exit(code) => return code,
    };
    let places = match places {
        Ok(places) => load_dot_env(&places),
        Err(error) => {
            say(&format!("{}: {error}", cli::PROGRAM));
            return ExitCode::FAILURE;
        }
    };
    // The `.env` file may move the places (`HF_HOME`, say), so test builds
    // check them again (R-41).
    #[cfg(debug_assertions)]
    if let Err(refusal) = guard(&Ok(places.clone()), Vec::new()) {
        say(&refusal);
        return ExitCode::FAILURE;
    }
    if let Some(options) = install {
        return install_llama(&places, &options);
    }
    // The lock comes before the log is touched (S-1.1 step 2, D-105): until
    // this launch holds it, lines go to standard error only.
    let lock = startup::claim(&places);
    let sink = log::Sink::before_logging();
    let (subscriber, warning) = sink.subscriber(std::env::var_os("RUST_LOG").as_deref());
    #[expect(
        clippy::disallowed_methods,
        reason = "the program's entry point installs the one log subscriber"
    )]
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        say(&format!("{}: logging could not be started", cli::PROGRAM));
    }
    let notes: Vec<String> = warning.into_iter().collect();
    match lock {
        Ok(InstanceLock::Held(lock)) => {
            startup::start_logging(&sink, &places, &notes);
            startup::serve(
                &places,
                lock,
                (&sink.secrets(), &sink.level()),
                (launch, profile),
            )
        }
        Ok(InstanceLock::HeldElsewhere) => {
            for note in &notes {
                tracing::warn!("{note}");
            }
            second_launch(&places, &sink, &notes, (launch, profile))
        }
        Err(error) => {
            tracing::error!("runvil-gateway failed: {}", startup::causes(&error));
            ExitCode::FAILURE
        }
    }
}

/// Loads the `.env` file beside the settings file into the environment
/// (S-2.3): a variable already set wins. Its unreadable lines are reported
/// when the settings are read ([`startup::config_file::read_settings`]).
/// Gives the places worked out again from the environment, the settings
/// file (and the places passed over choosing it) and the `--scan-dir`
/// folders kept.
fn load_dot_env(places: &Places) -> Places {
    let file = settings::dot_env::read(&settings::dot_env::beside(&places.settings_file));
    for (name, value) in &file.values {
        if std::env::var_os(name).is_none() {
            set_variable(name, value);
        }
    }
    Places::from_env(|name| std::env::var_os(name)).map_or(places.clone(), |fresh| {
        fresh
            .with_settings_file(places.settings_file.clone())
            .with_passed_over(places.passed_over.clone())
            .with_scan_dir_args(places.scan_dir_args.clone(), places.working_dir.clone())
    })
}

/// Sets the environment variable `name` to `value`.
#[expect(
    unsafe_code,
    reason = "S-2.3 loads `.env` into the Gateway's own environment, which only `set_var` can do"
)]
fn set_variable(name: &str, value: &str) {
    // SAFETY: called only from `main` through `load_dot_env`, before the
    // log, the runtime or any other thread is started, so nothing reads or
    // writes the environment at the same time. `dot_env::read` gives only
    // non-empty names of letters, digits, `_` and `.` (dotenvy's rule) and
    // values without NUL, so `set_var` never panics.
    unsafe { std::env::set_var(name, value) };
}

/// The test safeguard (R-41) over every place in `places` and `extra`: the
/// refusal's text when one is not inside the temporary folder.
///
/// With no home folder no place under it can be worked out, so only `extra`
/// (the settings files the command line and the environment name) is
/// checked: `--help`, `--version` and `diagnostics` need no home
/// (runvil-gateway#2), and serving stops at the missing home folder before
/// it touches anything.
#[cfg(debug_assertions)]
fn guard(
    places: &Result<Places, startup::places::NoHome>,
    extra: Vec<startup::places::Place>,
) -> Result<(), String> {
    let all = match places {
        Ok(places) => [places.all(), extra].concat(),
        Err(_) => extra,
    };
    safeguard::System::current()
        .and_then(|system| safeguard::check(&all, &system))
        .map_err(|refusal| refusal.to_string())
}

/// The settings files `--config` and `RUNVIL_GATEWAY_CONFIG` name (C-12.1).
#[cfg(debug_assertions)]
fn named_settings_files(command_line: &cli::CommandLine) -> Vec<startup::places::Place> {
    let variable = std::env::var_os(startup::config_file::VARIABLE)
        .filter(|value| !value.is_empty())
        .map(|value| startup::places::Place {
            name: "settings file named by RUNVIL_GATEWAY_CONFIG",
            path: value.into(),
        });
    let flag = command_line.config().map(|path| startup::places::Place {
        name: "settings file named with --config",
        path,
    });
    flag.into_iter().chain(variable).collect()
}

/// The install command (S-1.6): its lines on standard output only, never
/// in the log, and no instance lock (OVERNIGHT-DECISIONS.md 169, 172).
fn install_llama(places: &Places, options: &cli::Install) -> ExitCode {
    #[expect(
        clippy::disallowed_methods,
        reason = "the program's entry point installs the one log subscriber"
    )]
    if tracing::subscriber::set_global_default(log::plain_lines()).is_err() {
        say(&format!("{}: logging could not be started", cli::PROGRAM));
    }
    llama::command::run(places, options)
}

/// Writes `line` to standard error. A failure is ignored: standard error
/// may be missing or a closed pipe, and there is nowhere else to say it.
fn say(line: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{line}");
    let _ = stderr.flush();
}

/// A launch that found the instance lock held: waits for the holder's live
/// `gateway.json`, hands over its Settings page and exits 0, or serves if
/// the lock comes free first, starting its log then (with `notes`)
/// (C-3.5, [`startup::second`]). Until then its lines go to standard error
/// only, never into the holder's log (S-1.1, D-105).
fn second_launch(
    places: &Places,
    sink: &log::Sink,
    notes: &[String],
    (launch, profile): (Launch, Option<String>),
) -> ExitCode {
    let wait = startup::second::WAIT;
    let waited = startup::second::wait_for_winner(
        &places.instance_lock,
        &places.discovery_file,
        std::process::id(),
        (startup::second::POLL, wait),
        || {
            tracing::info!(
                "another process holds {}; waiting up to {} seconds for its gateway.json to go live",
                places.instance_lock.display(),
                wait.as_secs()
            );
        },
    );
    match waited {
        Ok(Waited::Lock(lock)) => {
            tracing::info!(
                "{} came free; this launch serves",
                places.instance_lock.display()
            );
            startup::start_logging(sink, places, notes);
            startup::serve(
                places,
                lock,
                (&sink.secrets(), &sink.level()),
                (launch, profile),
            )
        }
        Ok(Waited::Live { live, at_once }) => {
            tracing::info!(
                "the Gateway on port {} is live; this launch does not serve",
                live.port
            );
            let when = if at_once {
                When::AlreadyLive
            } else {
                When::CameLive
            };
            startup::hand_off::hand_off(launch, when, live.port, &live.api_key, places);
            ExitCode::SUCCESS
        }
        Ok(Waited::TimedOut) => {
            tracing::error!(
                "runvil-gateway failed: another process holds {}, but no live gateway.json appeared in {} within {} seconds",
                places.instance_lock.display(),
                places.discovery_file.display(),
                wait.as_secs()
            );
            ExitCode::FAILURE
        }
        Err(error) => {
            tracing::error!(
                "runvil-gateway failed: cannot take the instance lock {}: {error}",
                places.instance_lock.display()
            );
            ExitCode::FAILURE
        }
    }
}
