//! The services the routes and the start-up share, made before serving,
//! and the background start-up work (S-1.1 steps 6 to 8). Split from
//! [`super`] to keep each file under 500 lines.

use crate::download;
use crate::library::disk::scan::FolderSource;
use crate::library::disk::scan::ScanDir;
use crate::llama;
use crate::log::Secrets;
use crate::progress::Progress;
use crate::settings;
use crate::startup::StartError;
use crate::startup::places::Places;
use crate::startup::tray::StartedMark;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;
/// The library of the settings' models and the models found on disk (the
/// models folder, the Hugging Face cache and the default cache when another
/// is set, LM Studio's, Ollama's and Hermes' folders, S-9.7, S-19.1,
/// S-19.10, S-19.11, S-19.13, S-19.40; hidden models left out with the
/// embedding model in use, S-19.5), with the states in `models`. Its first
/// update with the disk
/// (S-19.2) starts now, on a thread of its own.
fn library(
    places: &Places,
    settings: &settings::Settings,
    (models, jobs): (&llama::models::Models, &crate::downloads::Jobs),
) -> Result<Arc<crate::library::Library>, StartError> {
    let library = crate::library::Library::new(
        places.models_dir.clone(),
        settings.local_models.clone(),
        models.clone(),
    )
    .map(|library| {
        let var = |name: &str| std::env::var_os(name);
        let default_cache = places.home.join(".cache").join("huggingface").join("hub");
        let others = &places.others;
        let apps = crate::library::disk::others::OtherApps {
            lm_studio_settings: Some(others.lm_studio_settings.clone()),
            lm_studio: others.lm_studio.clone(),
            ollama: others.ollama.clone(),
            hermes: others.hermes_models.clone(),
            links: llama::links::folder(&places.runtime_dir),
        };
        Arc::new(test_opener(
            library
                .with_hf_cache(places.hf_cache.clone(), &var)
                .with_default_hf_cache(default_cache, &var)
                .with_other_apps(apps)
                .with_scan_dirs(scan_dirs(places, settings, &var))
                .with_embedding_model(settings.embedding_model.as_deref())
                .with_jobs(jobs.clone())
                .with_folders(crate::library::browse::Folders {
                    home: places.home.clone(),
                    drives: Arc::new(crate::library::browse::System),
                    // Test builds list no drive root (PLAN-22.md question 2).
                    list_drives: cfg!(not(debug_assertions)),
                })
                .with_caches(caches(places, settings)),
            places,
        ))
    })
    .map_err(StartError::Codes)?;
    // The aliases in effect at start-up (S-9.12).
    library.set_aliases(settings.aliases.clone());
    let first = Arc::clone(&library);
    let started = std::thread::Builder::new()
        .name("library".to_owned())
        .spawn(move || first.update_now());
    if let Err(error) = started {
        tracing::warn!("the first look for models on disk could not start: {error}");
    }
    Ok(library)
}

/// What the cache sizes list is worked out from (S-19.33, S-19.34): this
/// process's variables, `PATH` for pip and npm (S-19.48), the home and
/// temporary folders, the Hugging Face cache and the program's folders.
fn caches(places: &Places, settings: &settings::Settings) -> crate::library::caches::Setup {
    use crate::library::caches::Setup;
    use crate::library::caches::measure as rows;
    Setup {
        home: places.home.clone(),
        temp: std::env::temp_dir(),
        hf_cache: places.hf_cache.clone(),
        hf_setting: settings.folders.hf_cache.is_some(),
        own: rows::Own {
            state: places.state_dir.clone(),
            runtime: places.runtime_dir.clone(),
            models: places.models_dir.clone(),
            llama: places.llama_dir.clone(),
            logs: places.logs_dir.clone(),
            settings: places.settings_file.clone(),
        },
        var: Arc::new(|name: &str| std::env::var_os(name)),
        // pip and npm run in the temporary folder, never the working folder.
        ask: crate::library::caches::system(
            std::env::var_os("PATH"),
            Arc::new(crate::library::browse::System),
            std::env::temp_dir(),
        ),
        os: rows::Os::current(),
    }
}

/// The scan folders (S-19.15): `[local] scan_dirs` with their `subfolders`
/// switch, then each `--scan-dir` folder S-19.16's steps accept (S-1.5),
/// kept for the whole run (the library lists one the file names too only
/// once, `crate::library::disk::scan_live`); a refused one is logged as
/// `--scan-dir folder skipped: <reason>` (S-1.5's words) and start-up goes
/// on. The system's variables are read through `var`.
fn scan_dirs(
    places: &Places,
    settings: &settings::Settings,
    var: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<ScanDir> {
    let folders = &settings.folders;
    let mut dirs = crate::library::disk::scan::in_file(
        &folders.scan_dirs,
        &folders.scan_subfolders,
        &places.scan_dirs,
    );
    for (text, leads) in places.command_line_scan_dirs() {
        let checked = leads.and_then(|path| {
            crate::library::disk::scan::checked_on_disk(&text, &path, var).map(|_| path)
        });
        match checked {
            Err(reason) => tracing::warn!("--scan-dir folder skipped: {reason}"),
            Ok(path) => dirs.push(ScanDir {
                path,
                subfolders: false,
                written: text,
                source: FolderSource::CommandLine,
            }),
        }
    }
    dirs
}

/// The services the routes and start-up share, as [`super::serving`] uses them.
pub(super) type Services = (
    llama::models::Models,
    Arc<crate::system::System>,
    Arc<crate::library::Library>,
    Arc<llama::load::Loader>,
    Arc<llama::loads::Loads>,
    crate::hf::OwnToken,
    Arc<crate::downloads::Downloads>,
    Arc<llama::manage::Manage>,
);

/// The models' states, the computer, the library, what starts the model
/// servers, the loads, the Gateway's own Hugging Face token and the
/// download manager, and the program's own llama.cpp (S-13.22 to S-13.26).
pub(super) fn services(
    places: &Places,
    settings: &settings::Settings,
    secrets: &Secrets,
    progress: &Progress,
    start_up_models: &[String],
) -> Result<Services, StartError> {
    let created = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let local_models = settings.local_models.iter().map(|model| model.name.clone());
    let models = llama::models::Models::new(local_models, created);
    let system = Arc::new(crate::system::System::new(crate::system::folders(places)));
    // Before serving, so a request never finds a start-up model not waiting.
    models.waiting_for_start_up(start_up_models);
    let jobs = crate::downloads::Jobs::default();
    let library = library(places, settings, (&models, &jobs))?;
    let manage = Arc::new(
        llama::manage::Manage::new(
            llama::folders(places),
            llama::Environment::from_env(|name| std::env::var_os(name)),
        )
        .with_setting(settings.llama_server_path.clone()),
    );
    let fallback = llama::fallback::Fallback::new(
        places.runtime_dir.clone(),
        places.llama_dir.clone(),
        manage.shared_source(),
    );
    let loader = loader(
        places,
        (settings, secrets),
        progress,
        (&models, &jobs, fallback),
    );
    let token = crate::hf::OwnToken::new(hf_token(settings, secrets));
    let downloads = Arc::new(crate::downloads::Downloads::new(
        jobs,
        crate::downloads::run::Work {
            models_dir: places.models_dir.clone(),
            base_url: settings.hf_base_url.clone(),
            token: None,
            advice: crate::download::list::Advice::Settings,
            mmproj: None,
            local_models: Arc::new(settings.local_models.clone()),
            library: None,
        },
        models.clone(),
        Arc::clone(&library),
        progress.queue().clone(),
    ));
    let loads = Arc::new(llama::loads::Loads::new(
        Arc::clone(&loader),
        Arc::clone(&library),
        llama::loads::Hub {
            models_dir: places.models_dir.clone(),
            base_url: settings.hf_base_url.clone(),
            own_token: token.clone(),
            ollama_links: llama::links::folder(&places.runtime_dir),
        },
        manage.job.clone(),
    ));
    loads.set_loading(settings.loading);
    loads.set_embedding_model(settings.embedding_model.clone());
    Ok((
        models, system, library, loader, loads, token, downloads, manage,
    ))
}

/// What starts the model servers, holding the models' states and the
/// progress summary.
fn loader(
    places: &Places,
    (settings, secrets): (&settings::Settings, &Secrets),
    progress: &Progress,
    (models, jobs, fallback): (
        &llama::models::Models,
        &crate::downloads::Jobs,
        llama::fallback::Fallback,
    ),
) -> Arc<llama::load::Loader> {
    Arc::new(llama::load::Loader {
        logs_dir: places.logs_dir.clone(),
        secrets: secrets.clone(),
        ports: llama::server::Ports::default(),
        limits: std::sync::Mutex::new(llama::server::Limits {
            stall: Duration::from_secs(settings.load_stall_seconds),
            max: Duration::from_secs(settings.load_max_seconds),
        }),
        models: models.clone(),
        progress: progress.clone(),
        help: llama::help::Cache::default(),
        slots_dir: places.runtime_dir.join("llama-slots"),
        jobs: jobs.clone(),
        record: llama::children::Record::in_folder(&places.run_dir),
        fallback,
        home: places.home.clone(),
        templates_dir: places.runtime_dir.join("chat-templates"),
        hold: std::sync::Mutex::new(settings.hold),
        saves: llama::loads::Saves::default(),
    })
}

/// The logs the log routes read (S-21.3 to S-21.5): the logs folder, with
/// the values hidden by value (the Gateway's key first, S-21.28) and the
/// logs the running model servers write now.
pub(super) fn logs(
    places: &Places,
    secrets: &Secrets,
    models: &llama::models::Models,
) -> Arc<crate::log::sources::Logs> {
    let models = models.clone();
    Arc::new(crate::log::sources::Logs::new(
        places.logs_dir.clone(),
        secrets.clone(),
        Arc::new(move || models.writing_logs()),
    ))
}

/// The request monitor (S-21.14), recording while `[server]
/// request_monitor` is on, hiding the Gateway's key and the saved keys by
/// value when read (decision 579).
pub(super) fn monitor(
    settings: &settings::Settings,
    secrets: &Secrets,
) -> Arc<crate::log::monitor::Monitor> {
    Arc::new(crate::log::monitor::Monitor::new(
        settings.request_monitor,
        secrets.clone(),
    ))
}

/// The speed lines (S-21.25): every `[local] stats_interval_seconds`, the
/// ready local models' model servers are read until the stop.
pub(super) fn speed(
    settings: &settings::Settings,
    models: &llama::models::Models,
    stop: &crate::startup::stop::Stop,
) -> llama::speed::Speed {
    let speed = llama::speed::Speed::new(settings.stats_interval_seconds);
    speed.start(models, stop.clone());
    speed
}

/// This run's sign-in secret (S-3.3). The sign-in cookie's value for `key`
/// is hidden by value from every log line and log route from now on, like
/// the key itself (S-3.15, S-21.28).
pub(super) fn session(
    key: &settings::ApiKey,
    secrets: &Secrets,
) -> Result<crate::auth::Session, StartError> {
    let session = crate::auth::Session::new().map_err(StartError::Session)?;
    secrets.hide(&session.value(key.as_str()));
    Ok(session)
}

/// The named API keys (S-3.16), read from their file in the state folder.
pub(super) fn named_keys(places: &Places) -> Arc<crate::auth::named_keys::NamedKeys> {
    Arc::new(crate::auth::named_keys::NamedKeys::load(
        places.api_keys_file(),
    ))
}

/// The public address (S-3.21), off, keeping `cloudflared` in
/// `<home>/.runvil/cloudflared` and downloading it from GitHub at
/// `RUNVIL_GITHUB_API_URL` (tests), else GitHub itself.
pub(super) fn tunnel(places: &Places) -> Arc<crate::tunnel::Tunnel> {
    let api = std::env::var("RUNVIL_GITHUB_API_URL").ok();
    Arc::new(crate::tunnel::Tunnel::new(places.cloudflared_dir(), api))
}

/// Live transcription for the speech models the profile chosen at start
/// names (S-23.1, S-23.3); speech loads once per start, from that profile
/// (S-23.5).
pub(super) fn speech(
    (settings, places): (&settings::Settings, &Places),
    profiles: &settings::profiles::Selection,
    token: &crate::hf::OwnToken,
) -> Arc<crate::speech::Speech> {
    Arc::new(crate::speech::Speech::with_setup(
        crate::speech::load::Setup {
            models: settings.speech_models(profiles.running()),
            stt: settings.stt.clone(),
            whisper_dir: places.whisper_dir(),
            models_dir: places.models_dir.clone(),
            hf_base_url: settings.hf_base_url.clone(),
            token: token.clone(),
        },
    ))
}

/// What starts once serving: the cloud model sheet's refresh (E-1.23),
/// the speech load (S-23.5, C-2.3) and, when on in the file, the public
/// address (S-3.21).
pub(super) fn serving_started(gate: &Arc<crate::http::Gate>, settings: &settings::Settings) {
    gate.sheets.start();
    gate.loads.watch_idle();
    gate.speech.start(&gate.progress);
    gate.tunnel.launch(gate, settings.public_tunnel);
}

/// Starts the background start-up work (S-1.1 steps 6 to 8): the
/// llama.cpp side, then the profile's models. The loads learn the model
/// server program first. `started` is marked done when the work ends (the
/// tray's status line, C-3.9), or when it cannot run at all.
pub(super) fn start_up(
    places: &Places,
    settings: &settings::Settings,
    secrets: &Secrets,
    (loader, loads, token, manage): (
        Arc<llama::load::Loader>,
        Arc<llama::loads::Loads>,
        crate::hf::OwnToken,
        Arc<llama::manage::Manage>,
    ),
    (system, start_up_models, started): (Arc<crate::system::System>, Vec<String>, StartedMark),
) {
    let environment = llama::Environment::from_env(|name| std::env::var_os(name));
    if let Some(token) = &environment.token {
        secrets.hide(token);
    }
    let progress = loader.progress.clone();
    let record = loader.record.clone();
    let start_up = download::StartUp {
        models_dir: places.models_dir.clone(),
        hf_base_url: settings.hf_base_url.clone(),
        token,
        local_models: settings.local_models.clone(),
        profile_models: start_up_models,
        loader,
        loads: Arc::clone(&loads),
    };
    llama::start_up(
        places,
        settings.llama_server_path.clone(),
        environment,
        (progress, record),
        manage,
        Box::new(move |program| {
            system.use_program(program.as_ref().ok().cloned());
            loads.program_found(program.clone());
            download::start_up_models(&start_up, &program);
            started.done();
        }),
    );
}

/// Hugging Face through the Gateway (`/admin/hf/*`, S-17), with the
/// Gateway's own token for the sign-in cookie, shared with the loads.
pub(super) fn hf_area(
    places: &Places,
    settings: &settings::Settings,
    token: crate::hf::OwnToken,
) -> Result<Arc<crate::hf::Hf>, StartError> {
    let readable =
        crate::library::disk::hf_cache::readable(&places.hf_cache, &|name| std::env::var_os(name));
    crate::hf::Hf::new(
        settings.hf_base_url.clone(),
        token,
        places.models_dir.clone(),
    )
    .map(|hf| Arc::new(hf.with_hf_cache(readable.then(|| places.hf_cache.clone()))))
    .map_err(StartError::Hf)
}

/// The Gateway's own Hugging Face token (S-2.2, S-18.13): `[hf] token`
/// from the settings file, else `HF_TOKEN` when set and not blank, else the
/// token saved from the Settings page ([`crate::settings::store::hf_token`]).
/// It is hidden from the log.
fn hf_token(settings: &settings::Settings, secrets: &Secrets) -> Option<String> {
    let variable = std::env::var("HF_TOKEN").ok();
    let token = crate::settings::store::hf_token(
        settings.hf_token.as_deref(),
        variable.as_deref(),
        &settings.saved,
    )?;
    secrets.hide(&token);
    Some(token)
}

/// Test builds (R-41, R-49): `library` records the file manager's command
/// line in `test-revealed.txt` in the state folder, never starting it
/// (S-19.32).
#[cfg(debug_assertions)]
fn test_opener(library: crate::library::Library, places: &Places) -> crate::library::Library {
    library.with_opener(crate::library::reveal::Opener::Record(places.revealed()))
}

/// Release builds start the file manager (S-19.32): `library` as it is.
#[cfg(not(debug_assertions))]
fn test_opener(library: crate::library::Library, _: &Places) -> crate::library::Library {
    library
}

#[cfg(test)]
mod tests {
    #[test]
    fn s3_15_the_sign_in_cookie_is_hidden_by_value() {
        let secrets = crate::log::Secrets::default();
        let key = crate::settings::ApiKey::for_tests("the-key");
        let session = super::session(&key, &secrets).unwrap();
        let cookie = session.value("the-key");
        let line = crate::log::mask::mask(&format!("seen {cookie} here"), &secrets.values());
        assert_eq!(line, "seen <redacted> here");
    }
}
