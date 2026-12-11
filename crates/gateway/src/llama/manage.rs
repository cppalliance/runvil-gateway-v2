//! The program's own llama.cpp while the Gateway runs (section 13): where
//! the program in use came from (S-13.22), the llama.cpp job (`job`,
//! S-13.26), the latest release kept for a day (`cache`, S-13.23),
//! GitHub's rate-limit hold ([`hold`], S-13.9), the update check
//! (`update_check`, `GET /admin/llama/update`, S-13.24), the build list
//! (`builds`, `GET /admin/llama/backend`, S-13.31), the install route
//! ([`install_route`], `POST /admin/llama/install`, S-13.42), the update
//! ([`update`], `POST /admin/llama/update`, S-13.25) and the switch
//! ([`switch`], `POST /admin/llama/backend`, S-13.32, S-13.33) and the
//! release notes ([`notes`], `GET /admin/llama/release-notes`, S-13.28 to
//! S-13.30); their routes are in `routes`. Named `manage`, since `llama::job` is the
//! Windows job object.

pub(crate) mod install_route;
pub(crate) mod notes;
mod routes;
pub(crate) mod switch;
pub(crate) mod update;

use self as hold;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::llama as size;
use crate::llama::Environment;
use crate::llama::fallback::SharedSource;
use crate::llama::find as record;
use crate::llama::find as choose;
use crate::llama::find::BACKENDS;
use crate::llama::find::Choice;
use crate::llama::find::Platform;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::find::pick;
use crate::llama::github::GitHub;
use crate::llama::github::REPO;
use crate::llama::github::Release;
use crate::llama::place::Folders;
use crate::system::hardware;
use axum::http::StatusCode;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::SystemTime;
/// A 409 with `code` and `message` (S-13.25, S-13.42).
pub(crate) fn conflict(code: &'static str, message: impl Into<String>) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        code,
        message,
    )
}

/// The reason the Gateway cannot update the program from `source`
/// (S-13.22); `None` for its own install.
pub(crate) fn unsupported_reason(source: Option<Source>) -> Option<&'static str> {
    match source {
        Some(Source::Own) => None,
        Some(Source::ConfigFile) => Some(
            "llama_server_path in gateway.toml names the llama-server to use; the Gateway only updates its own install",
        ),
        Some(Source::Env) => Some(
            "RUNVIL_LLAMA_SERVER names the llama-server to use; the Gateway only updates its own install",
        ),
        Some(Source::Path) | None => Some(
            "the Gateway has no llama.cpp install of its own; install one from the Settings page or with runvil-gateway --install-llama-cpp",
        ),
    }
}

/// The source's name (S-13.22): `none` when nothing was found.
pub(crate) fn source_name(source: Option<Source>) -> &'static str {
    source.map_or("none", Source::name)
}

/// The update check's overall limit (OVERNIGHT-DECISIONS.md 186).
pub(crate) const UPDATE_LIMIT: Duration = Duration::from_secs(30);

/// The program's own llama.cpp, while the Gateway runs; one per Gateway.
#[derive(Debug)]
pub(crate) struct Manage {
    /// The llama.cpp job.
    pub(crate) job: self::Job,
    /// Where the program in use came from; `None` until found, or when
    /// nothing was. Shared with the processor fallback (S-13.35).
    source: SharedSource,
    /// The install folder and its working folders.
    folders: Folders,
    /// GitHub's address and token, and the graphics tools.
    environment: Environment,
    /// The latest release, kept (S-13.23).
    latest: self::Latest,
    /// GitHub's rate-limit hold (S-13.9), shared with the automatic
    /// install's lookups.
    pub(crate) hold: self::Hold,
    /// The update check's overall limit: [`UPDATE_LIMIT`], shorter in tests.
    update_limit: Duration,
    /// The release notes' reads, kept (S-13.28).
    notes: self::notes::Kept,
    /// `[local] llama_server_path`, for looking for the program again
    /// after an install (S-13.1).
    setting: Option<PathBuf>,
    /// Whether start-up has repaired, stopped leftovers and looked for the
    /// program, and taken the job for any automatic install: until then
    /// `source` is "not looked yet", not "none" (OVERNIGHT-DECISIONS.md
    /// 191).
    looked: tokio::sync::watch::Sender<bool>,
}

impl Manage {
    /// The program's own llama.cpp in `folders`, asking GitHub as
    /// `environment` says.
    pub(crate) fn new(folders: Folders, environment: Environment) -> Self {
        Self {
            job: self::Job::default(),
            source: SharedSource::default(),
            folders,
            environment,
            latest: self::Latest::default(),
            hold: self::Hold::default(),
            update_limit: UPDATE_LIMIT,
            notes: self::notes::Kept::default(),
            setting: None,
            looked: tokio::sync::watch::channel(false).0,
        }
    }

    /// The same, with `[local] llama_server_path` set to `setting`.
    pub(crate) fn with_setting(mut self, setting: Option<PathBuf>) -> Self {
        self.setting = setting;
        self
    }

    /// For unit tests: no install, GitHub out of reach, start-up's look
    /// ended.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        let none = std::path::PathBuf::new;
        let manage = Self::new(
            Folders {
                install: none(),
                download: none(),
                staging: none(),
                rollback: none(),
            },
            Environment {
                github_api: Some("http://127.0.0.1:9".to_owned()),
                ..Environment::default()
            },
        );
        manage.look_ended();
        manage
    }

    /// For unit tests: start-up has not looked for the program yet.
    #[cfg(test)]
    pub(crate) fn look_pending(&self) {
        self.looked.send_replace(false);
    }

    /// The same with the update check's overall limit `limit`, for tests.
    #[cfg(test)]
    pub(crate) fn with_update_limit(mut self, limit: Duration) -> Self {
        self.update_limit = limit;
        self
    }

    /// The look for the program (S-13.1) found it at `source`, or nothing.
    pub(crate) fn found(&self, source: Option<Source>) {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner) = source;
    }

    /// Start-up has looked for the program and, when it installs llama.cpp
    /// automatically, taken the job (OVERNIGHT-DECISIONS.md 191).
    pub(crate) fn look_ended(&self) {
        self.looked.send_replace(true);
    }

    /// Waits, within the overall limit, for start-up's look to end
    /// (OVERNIGHT-DECISIONS.md 191); whether it has.
    pub(crate) async fn wait_for_look(&self) -> bool {
        let mut looked = self.looked.subscribe();
        matches!(
            tokio::time::timeout(self.update_limit, looked.wait_for(|looked| *looked)).await,
            Ok(Ok(_))
        )
    }

    /// Looks for the program again after an install, update or switch
    /// (S-13.1), noting where it came from and handing it to `found`.
    pub(crate) fn look_again(&self, found: impl FnOnce(Result<PathBuf, String>)) {
        let setting = self.setting.as_deref();
        let look = crate::llama::look(&self.folders, setting, &self.environment);
        self.found(crate::llama::source_of(&look, setting));
        found(crate::llama::program(look));
    }

    /// Where the program in use came from, as the processor fallback reads
    /// it (S-13.35).
    pub(crate) fn shared_source(&self) -> SharedSource {
        Arc::clone(&self.source)
    }

    /// Where the program in use came from.
    pub(crate) fn source(&self) -> Option<Source> {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The update check (S-13.24); `force` asks GitHub again (S-13.23).
    /// The lookup and the size stop after the overall limit
    /// (OVERNIGHT-DECISIONS.md 186).
    pub(crate) async fn update_check(&self, force: bool) -> Check {
        let source = self.source();
        let reason = unsupported_reason(source);
        let mut update = Check {
            supported: reason.is_none(),
            reason,
            source: source_name(source),
            release_repo: REPO,
            installed_tag: None,
            installed_at: None,
            backend: None,
            latest_tag: None,
            update_available: false,
            stale: false,
            age_days: None,
            update_size_bytes: None,
            error: None,
            job: self.job.view(),
        };
        if reason.is_some() {
            return update;
        }
        let installed = record::read(&self.folders.install);
        if let Some(record) = &installed {
            update.installed_tag = Some(record.tag.clone());
            update.installed_at = Some(record.installed_at.clone());
            update.backend = Some(record.backend.clone());
            let today = time::OffsetDateTime::from(SystemTime::now()).date();
            update.age_days = self::age_days(&record.installed_at, today);
        }
        let looked = tokio::time::timeout(self.update_limit, async {
            let latest = self
                .latest
                .get(force, &self.hold, || self.ask_latest())
                .await;
            let size = match (&latest, &installed) {
                (Ok(release), Some(record)) => self.size_for(release, record).await,
                _ => None,
            };
            (latest, size)
        })
        .await;
        // Past the overall limit, as when GitHub cannot be reached, kept as
        // a failure (OVERNIGHT-DECISIONS.md 186).
        let (latest, size) =
            looked.unwrap_or_else(|_| (self.latest.keep(Err(self.too_late())), None));
        match latest {
            Ok(release) => {
                let installed_tag = installed.as_ref().map_or("", |record| &record.tag);
                update.update_available = self::update_available(installed_tag, &release.tag_name);
                update.stale = self::stale(update.update_available, update.age_days);
                update.update_size_bytes = size;
                update.latest_tag = Some(release.tag_name);
            }
            Err(error) => update.error = Some(error),
        }
        update.job = self.job.view();
        update
    }

    /// Why the latest release is not known once the overall limit has
    /// passed: as when GitHub cannot be reached (OVERNIGHT-DECISIONS.md 186).
    fn too_late(&self) -> String {
        format!(
            "cannot reach GitHub (no answer within {} s)",
            self.update_limit.as_secs()
        )
    }

    /// The latest release, from GitHub, noting any rate limit (S-13.9).
    async fn ask_latest(&self) -> Result<Release, String> {
        let github = GitHub::new(
            self.environment.github_api.as_deref(),
            self.environment.token.as_deref(),
        )?
        .with_hold(self.hold.clone());
        github.latest().await
    }

    /// The download size of the build S-13.7 picks from `release` for the
    /// backend `record` names; `None` when there is none. The hardware look
    /// is the one kept for this run (`hardware::once`, OVERNIGHT-DECISIONS.md
    /// 188).
    async fn size_for(&self, release: &Release, record: &Record) -> Option<u64> {
        let backend = BACKENDS
            .into_iter()
            .find(|backend| *backend == record.backend)?;
        let tools = self.environment.tools.clone();
        let hardware = tokio::task::spawn_blocking(move || hardware::once(&tools))
            .await
            .ok()?;
        let choice = Choice {
            backend,
            automatic: false,
        };
        pick(release, choice, &hardware, Platform::this())
            .ok()
            .map(|picked| size::download_bytes(&picked))
    }
}

use serde_json::Map;
use serde_json::Value;
/// The body's fields: none for an empty body. Refused (400
/// `malformed_request`) when it is not JSON, not an object, or holds a key
/// other than `keys`.
pub(crate) fn read(bytes: &[u8], keys: &[&str]) -> Result<Map<String, Value>, ApiError> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| ApiError::malformed(format!("Invalid JSON in request body: {error}")))?;
    let Value::Object(object) = value else {
        return Err(ApiError::malformed("the body must be a JSON object"));
    };
    if let Some(other) = object.keys().find(|key| !keys.contains(&key.as_str())) {
        return Err(ApiError::malformed(format!(
            "unknown field `{other}`; expected {}",
            listed(keys)
        )));
    }
    Ok(object)
}

/// `keys` as words: `a, b or c`.
fn listed(keys: &[&str]) -> String {
    match keys.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

/// The flag `name`: `false` when left out.
pub(crate) fn flag(object: &Map<String, Value>, name: &str) -> Result<bool, ApiError> {
    match object.get(name) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(ApiError::malformed(format!(
            "`{name}` must be true or false"
        ))),
    }
}

/// `backend`, checked as a backend someone may ask for (S-13.6); `None`
/// when left out. A value that is not a string is refused first, so its
/// words do not say "unknown backend".
pub(crate) fn backend(object: &Map<String, Value>) -> Result<Option<String>, ApiError> {
    match object.get("backend") {
        None => Ok(None),
        Some(Value::String(backend)) => choose::check_name(backend)
            .map(Some)
            .map_err(ApiError::malformed),
        Some(_) => Err(ApiError::malformed("`backend` must be a string")),
    }
}

use crate::llama::find::AUTO;
use crate::system::hardware::Hardware;
use schemars::JsonSchema;
use serde::Serialize;
/// `GET /admin/llama/backend`'s answer (S-13.31).
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaBuilds")]
pub(crate) struct Builds {
    /// Whether the Gateway manages the program in use: only its own
    /// install.
    pub(crate) supported: bool,
    /// Why not, when not supported; else null.
    pub(crate) reason: Option<&'static str>,
    /// Where the program in use came from: `config_file`, `env`, `own`,
    /// `path` or `none`.
    pub(crate) source: &'static str,
    /// The installed build's backend.
    pub(crate) backend: Option<String>,
    /// The automatic choice on this computer: `cpu`, `cuda`, `rocm`,
    /// `vulkan` or `metal`.
    pub(crate) automatic: &'static str,
    /// The installed release.
    pub(crate) installed_tag: Option<String>,
    /// The remembered choice: a backend, or `auto` (also without an
    /// install).
    pub(crate) backend_choice: String,
    /// Whether the installed build is the one the remembered choice asks
    /// for.
    pub(crate) backend_choice_applied: bool,
    /// One option per backend: `cpu`, `cuda`, `rocm`, `vulkan`, `metal`;
    /// empty when the latest release cannot be read, or when the settings
    /// or the environment name the program.
    pub(crate) options: Vec<BuildOption>,
    /// Why the latest release could not be looked up.
    pub(crate) error: Option<String>,
    /// The llama.cpp job (S-13.26).
    pub(crate) job: View,
}

/// One backend and the latest release's build of it for this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "LlamaBuildOption")]
pub(crate) struct BuildOption {
    /// `cpu`, `cuda`, `rocm`, `vulkan` or `metal`.
    pub(crate) backend: &'static str,
    /// Whether the latest release has a build of it for this computer.
    pub(crate) available: bool,
    /// Why not, when not available; else null.
    pub(crate) unavailable_reason: Option<String>,
    /// The latest release.
    pub(crate) release_tag: String,
    /// The build file, when available.
    pub(crate) asset: Option<String>,
    /// Its download size, NVIDIA's libraries included, when available.
    pub(crate) download_size_bytes: Option<u64>,
}

/// One option per backend for `release` on this computer (S-13.31, S-13.7).
pub(crate) fn options(
    release: &Release,
    hardware: &Hardware,
    platform: Platform,
) -> Vec<BuildOption> {
    BACKENDS
        .into_iter()
        .map(|backend| {
            let picked = choose::choose(Some(backend), None, hardware, platform)
                .and_then(|choice| pick(release, choice, hardware, platform));
            let (available, unavailable_reason, asset, download_size_bytes) = match picked {
                Ok(picked) => (
                    true,
                    None,
                    Some(picked.build.name.clone()),
                    Some(size::download_bytes(&picked)),
                ),
                Err(reason) => (false, Some(reason), None, None),
            };
            BuildOption {
                backend,
                available,
                unavailable_reason,
                release_tag: release.tag_name.clone(),
                asset,
                download_size_bytes,
            }
        })
        .collect()
}

/// The choice `record` remembers (S-13.19): its `backend_choice`, else,
/// in an old record, the backend it records (S-13.20); `auto` without a
/// record.
pub(crate) fn remembered(record: Option<&Record>) -> String {
    record.map_or_else(
        || AUTO.to_owned(),
        |record| {
            record
                .backend_choice
                .clone()
                .unwrap_or_else(|| record.backend.clone())
        },
    )
}

/// `backend_choice_applied` (S-13.31): true without a record; for a
/// backend, when it is the installed one; for `auto`, when the automatic
/// choice against the latest release (`automatic_build`, `None` when that
/// release cannot be read) is the installed one.
pub(crate) fn applied(record: Option<&Record>, automatic_build: Option<&str>) -> bool {
    let Some(installed) = record else {
        return true;
    };
    let choice = remembered(record);
    if choice == AUTO {
        automatic_build == Some(installed.backend.as_str())
    } else {
        choice == installed.backend
    }
}

impl Manage {
    /// The build list (S-13.31).
    pub(crate) async fn builds(&self) -> Builds {
        let source = self.source();
        let reason = unsupported_reason(source);
        let installed = if reason.is_none() {
            record::read(&self.folders.install)
        } else {
            None
        };
        // Options for an install of the Gateway's own, now or to come
        // (OVERNIGHT-DECISIONS.md 192).
        let listed = matches!(source, Some(Source::Own | Source::Path) | None);
        let tools = self.environment.tools.clone();
        let mut looked_at = None;
        let looked = tokio::time::timeout(self.update_limit, async {
            let hardware = tokio::task::spawn_blocking(move || hardware::once(&tools))
                .await
                .unwrap_or_default();
            looked_at = Some(hardware.clone());
            let latest = if listed {
                let asked = self.latest.get(false, &self.hold, || self.ask_latest());
                Some(asked.await)
            } else {
                None
            };
            (hardware, latest)
        })
        .await;
        // Past the overall limit: as when GitHub cannot be reached, kept as
        // a failure only when the lookup was what ran late
        // (OVERNIGHT-DECISIONS.md 186, 193).
        let (hardware, latest) = looked.unwrap_or_else(|_| match looked_at {
            Some(hardware) => (hardware, Some(self.latest.keep(Err(self.too_late())))),
            None => (Hardware::default(), Some(Err(self.too_late()))),
        });
        let platform = Platform::this();
        let automatic = choose::automatic(&hardware, platform);
        let mut builds = Builds {
            supported: reason.is_none(),
            reason,
            source: source_name(source),
            backend: installed.as_ref().map(|record| record.backend.clone()),
            automatic: automatic.backend,
            installed_tag: installed.as_ref().map(|record| record.tag.clone()),
            backend_choice: remembered(installed.as_ref()),
            backend_choice_applied: applied(installed.as_ref(), None),
            options: Vec::new(),
            error: None,
            job: self.job.view(),
        };
        match latest {
            None => {}
            Some(Ok(release)) => {
                let automatic_build = pick(&release, automatic, &hardware, platform)
                    .ok()
                    .map(|picked| picked.backend);
                builds.backend_choice_applied = applied(installed.as_ref(), automatic_build);
                builds.options = options(&release, &hardware, platform);
            }
            Some(Err(error)) => builds.error = Some(error),
        }
        builds.job = self.job.view();
        builds
    }
}

use std::future::Future;
use std::sync::Mutex;
use std::time::Instant;
/// How long a success is kept.
pub(crate) const KEEP_SUCCESS: Duration = Duration::from_hours(24);

/// How long a failure is kept.
pub(crate) const KEEP_FAILURE: Duration = Duration::from_secs(60);

/// Whether an answer (a success when `success`) kept for `age` is still
/// used.
pub(crate) fn fresh(success: bool, age: Duration) -> bool {
    age < if success { KEEP_SUCCESS } else { KEEP_FAILURE }
}

/// The lookup's answer.
pub(crate) type Answer = Result<Release, String>;

/// The kept answer.
#[derive(Debug, Default)]
pub(crate) struct Latest {
    /// The answer and when it came.
    kept: Mutex<Option<(Instant, Answer)>>,
    /// Held while GitHub is asked: one request at a time.
    asking: tokio::sync::Mutex<()>,
}

impl Latest {
    /// The kept answer, when it is still used.
    fn kept(&self, now: Instant) -> Option<Answer> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.as_ref()
            .filter(|(at, answer)| fresh(answer.is_ok(), now.duration_since(*at)))
            .map(|(_, answer)| answer.clone())
    }

    /// The kept answer, when it came at `since` or later and is still used.
    fn kept_since(&self, since: Instant) -> Option<Answer> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.as_ref()
            .filter(|(at, answer)| *at >= since && fresh(answer.is_ok(), at.elapsed()))
            .map(|(_, answer)| answer.clone())
    }

    /// Keeps `answer` from now and gives it back.
    pub(crate) fn keep(&self, answer: Answer) -> Answer {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        *kept = Some((Instant::now(), answer.clone()));
        answer
    }

    /// Drops the kept answer: after an install, update or switch (S-13.23).
    pub(crate) fn forget(&self) {
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The latest release: kept, or from `ask` (S-13.23, S-13.9).
    pub(crate) async fn get<F>(&self, force: bool, hold: &Hold, ask: impl FnOnce() -> F) -> Answer
    where
        F: Future<Output = Answer>,
    {
        let arrived = Instant::now();
        if !force && let Some(answer) = self.kept(arrived) {
            return answer;
        }
        let _asking = self.asking.lock().await;
        if let Some(answer) = self.kept_since(arrived) {
            return answer;
        }
        let kept = self.kept(Instant::now());
        let hold_left = hold.remaining();
        match (kept, hold_left) {
            (Some(answer), _) if !force => answer,
            (Some(Ok(release)), Some(_)) => Ok(release),
            (_, Some(left)) => self.keep(Err(hold::text(left))),
            (_, None) => {
                let answer = ask().await;
                self.keep(answer)
            }
        }
    }
}

use reqwest::header::HeaderMap;
/// The longest hold.
pub(crate) const LONGEST: Duration = Duration::from_hours(1);

/// The hold when no header says how long.
pub(crate) const DEFAULT: Duration = Duration::from_mins(15);

/// How much of a 403's body is read for the words.
pub(crate) const BODY_START: usize = 2048;

/// The hold; clones share it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Hold(Arc<Mutex<Option<Instant>>>);

impl Hold {
    /// Starts a hold of `length` from now.
    pub(crate) fn start(&self, length: Duration) {
        self.start_at(Instant::now(), length);
    }

    /// Starts a hold of `length` (at most [`LONGEST`]) from `now`; a hold
    /// already lasting longer is kept.
    pub(crate) fn start_at(&self, now: Instant, length: Duration) {
        let until = now + length.min(LONGEST);
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_none_or(|before| before < until) {
            *held = Some(until);
        }
    }

    /// How long the hold still lasts, if one does.
    pub(crate) fn remaining(&self) -> Option<Duration> {
        self.remaining_at(Instant::now())
    }

    /// How long the hold lasts after `now`, if it does.
    pub(crate) fn remaining_at(&self, now: Instant) -> Option<Duration> {
        let held = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.and_then(|until| until.checked_duration_since(now))
            .filter(|left| !left.is_zero())
    }
}

/// The lookup's error during a hold that lasts `left` more.
pub(crate) fn text(left: Duration) -> String {
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    format!("GitHub is rate limiting the Gateway's requests; asking again in {seconds} s")
}

/// The hold a GitHub answer `status` with `headers` and the start of its
/// body starts, when it is a rate limit; `now` is the Unix time in seconds.
pub(crate) fn rate_limit(
    status: u16,
    headers: &HeaderMap,
    body_start: &[u8],
    now: u64,
) -> Option<Duration> {
    if !matches!(status, 403 | 429) {
        return None;
    }
    let header = |name: &str| {
        headers
            .get(name)
            .map(|value| value.to_str().unwrap_or_default().trim().to_owned())
    };
    let retry_after = header("retry-after");
    let remaining_zero = header("x-ratelimit-remaining").as_deref() == Some("0");
    let words = || {
        let start = &body_start[..body_start.len().min(BODY_START)];
        let start = String::from_utf8_lossy(start).to_lowercase();
        start.contains("rate limit") || start.contains("abuse detection")
    };
    if !(status == 429 || retry_after.is_some() || remaining_zero || words()) {
        return None;
    }
    let length = if let Some(retry_after) = retry_after {
        retry_after
            .parse::<u64>()
            .map_or(DEFAULT, Duration::from_secs)
    } else if let Some(reset) = header("x-ratelimit-reset") {
        reset.parse::<u64>().map_or(DEFAULT, |reset| {
            Duration::from_secs(reset.saturating_sub(now))
        })
    } else {
        DEFAULT
    };
    Some(length.min(LONGEST))
}

use crate::llama::find::utc_seconds;
use tokio::sync::watch;
/// The progress while unpacking.
pub(crate) const UNPACKING: f64 = 0.9;
/// The progress while trying the new build.
pub(crate) const TRYING: f64 = 0.95;
/// The progress while putting it in place.
pub(crate) const PLACING: f64 = 0.98;
/// The progress once done.
pub(crate) const DONE: f64 = 1.0;

/// The progress while downloading: 0 to 0.9 by `done` bytes of `total`.
pub(crate) fn downloading(done: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let permille = u128::from(done.min(total)) * 900 / u128::from(total);
    f64::from(u32::try_from(permille).unwrap_or(900)) / 1000.0
}

/// The job's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum JobState {
    /// No job yet.
    #[default]
    Idle,
    /// Running.
    Running,
    /// Ended well.
    Success,
    /// Ended with an error.
    Error,
}

/// What the job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Operation {
    /// An install (automatic or from the install route).
    Install,
    /// An update (S-13.25).
    Update,
    /// A switch (S-13.32).
    Switch,
}

/// The job as the routes show it (S-13.26).
#[derive(Debug, Clone, PartialEq, Default, Serialize, JsonSchema)]
#[schemars(rename = "LlamaJob")]
pub(crate) struct View {
    /// `idle`, `running`, `success` or `error`.
    pub(crate) state: JobState,
    /// `install`, `update` or `switch`; null before the first job.
    pub(crate) operation: Option<Operation>,
    /// The backend asked for (`auto` for the automatic choice).
    pub(crate) requested_backend: Option<String>,
    /// The step now, or how the job ended, in words for people.
    pub(crate) message: Option<String>,
    /// The release installed before the job.
    pub(crate) from_tag: Option<String>,
    /// The release installed by the job, once it succeeded.
    pub(crate) to_tag: Option<String>,
    /// Whether loaded models must be loaded again to use the new build.
    pub(crate) reload_required: Option<bool>,
    /// Why the job failed.
    pub(crate) error: Option<String>,
    /// From 0 to 1.
    pub(crate) progress: Option<f64>,
    /// The install's step.
    pub(crate) phase: Option<String>,
    /// When it started, UTC.
    pub(crate) started_at: Option<String>,
    /// When it ended, UTC.
    pub(crate) finished_at: Option<String>,
    /// Whether it is the automatic first install (S-13.41); not shown.
    #[serde(skip)]
    pub(crate) automatic: bool,
    /// Whether new loads of local models are refused while it runs: an
    /// update or switch stopping models and installing (S-13.27); not
    /// shown.
    #[serde(skip)]
    pub(crate) refusing_loads: bool,
    /// Counts the jobs begun, so a guard armed for one job never ends a
    /// later one; not shown.
    #[serde(skip)]
    pub(crate) number: u64,
}

/// How a job starts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Start<'a> {
    /// What it does.
    pub(crate) operation: Operation,
    /// The backend asked for.
    pub(crate) requested_backend: Option<&'a str>,
    /// The release installed before it.
    pub(crate) from_tag: Option<&'a str>,
    /// Whether it is the automatic first install.
    pub(crate) automatic: bool,
}

/// The job's message and error when the request that started an update
/// or switch ended before the change began (S-13.34).
pub(crate) const DROPPED: &str = "The request that started this llama.cpp change ended before the change began; nothing was installed.";

/// The one llama.cpp job; clones share it.
#[derive(Debug, Clone)]
pub(crate) struct Job(Arc<watch::Sender<View>>);

impl Default for Job {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(View::default())))
    }
}

/// Now, UTC, as the job shows it.
fn now() -> Option<String> {
    utc_seconds(SystemTime::now()).ok()
}

impl Job {
    /// The job now.
    pub(crate) fn view(&self) -> View {
        self.0.borrow().clone()
    }

    /// A receiver that hears of each change.
    pub(crate) fn changes(&self) -> watch::Receiver<View> {
        self.0.subscribe()
    }

    /// Whether the automatic first install is running (S-13.41).
    pub(crate) fn automatic_install_running(&self) -> bool {
        let view = self.0.borrow();
        view.automatic && view.state == JobState::Running
    }

    /// Starts a job as `start` says; `false`, changing nothing, while
    /// another runs (one at a time).
    pub(crate) fn begin(&self, start: Start<'_>) -> bool {
        self.0.send_if_modified(|view| {
            if view.state == JobState::Running {
                return false;
            }
            *view = View {
                number: view.number.wrapping_add(1),
                state: JobState::Running,
                operation: Some(start.operation),
                requested_backend: start.requested_backend.map(str::to_owned),
                from_tag: start.from_tag.map(str::to_owned),
                progress: Some(0.0),
                started_at: now(),
                automatic: start.automatic,
                ..View::default()
            };
            true
        })
    }

    /// New loads of local models are refused until the running job ends
    /// (S-13.27).
    pub(crate) fn refuse_loads(&self) {
        self.0.send_if_modified(|view| {
            if view.state != JobState::Running {
                return false;
            }
            view.refusing_loads = true;
            true
        });
    }

    /// Whether new loads of local models are refused now (S-13.27).
    pub(crate) fn loads_refused(&self) -> bool {
        let view = self.0.borrow();
        view.refusing_loads && view.state == JobState::Running
    }

    /// The running job says `message`, and, when given, that `from_tag` is
    /// the release installed before it (S-13.32's steps).
    pub(crate) fn say(&self, message: &str, from_tag: Option<&str>) {
        self.0.send_if_modified(|view| {
            if view.state != JobState::Running {
                return false;
            }
            view.message = Some(message.to_owned());
            if let Some(from_tag) = from_tag {
                view.from_tag = Some(from_tag.to_owned());
            }
            true
        });
    }

    /// A switch's refusal `message` ends the running job (S-13.32): as
    /// `success` with progress 1 when `selected` (the build asked for is
    /// already the one in use), otherwise as `error`; either way `message`
    /// and `error` both hold the refusal's message, as the spec says.
    pub(crate) fn refuse(&self, message: &str, selected: bool) {
        self.end(|view| {
            view.message = Some(message.to_owned());
            view.error = Some(message.to_owned());
            if selected {
                view.state = JobState::Success;
                view.progress = Some(DONE);
            } else {
                view.state = JobState::Error;
            }
        });
    }

    /// The running job failed with `error` before any model was stopped,
    /// saying `message`: nothing needs loading again (S-13.33).
    pub(crate) fn fail_before_stopping(&self, message: &str, error: &str) {
        self.end(|view| {
            view.state = JobState::Error;
            view.message = Some(message.to_owned());
            view.error = Some(error.to_owned());
            view.reload_required = Some(false);
        });
    }

    /// Ends the running job with [`DROPPED`] when what this gives is
    /// dropped before it is disarmed: the request that started the change
    /// went away (S-13.34).
    pub(crate) fn end_if_dropped(&self) -> Armed {
        let number = self.0.borrow().number;
        Armed(Some((self.clone(), number)))
    }

    /// The running job is at `phase`, saying `message`, `progress` done.
    pub(crate) fn step(&self, phase: &str, message: String, progress: f64) {
        self.0.send_if_modified(|view| {
            if view.state != JobState::Running {
                return false;
            }
            view.phase = Some(phase.to_owned());
            view.message = Some(message);
            view.progress = Some(progress);
            true
        });
    }

    /// The running job succeeded, installing `to_tag`.
    pub(crate) fn succeed(&self, to_tag: &str, reload_required: bool, message: String) {
        self.end(|view| {
            view.state = JobState::Success;
            view.to_tag = Some(to_tag.to_owned());
            view.reload_required = Some(reload_required);
            view.message = Some(message);
            view.progress = Some(DONE);
            view.phase = Some("done".to_owned());
        });
    }

    /// The running job failed with `error`, saying `message`.
    pub(crate) fn fail(&self, message: &str, error: &str) {
        self.end(|view| {
            view.state = JobState::Error;
            view.message = Some(message.to_owned());
            view.error = Some(error.to_owned());
        });
    }

    /// Ends the running job as `how` says, setting `finished_at`.
    fn end(&self, how: impl FnOnce(&mut View)) {
        let number = self.0.borrow().number;
        self.end_numbered(number, how);
    }

    /// [`Job::end`], only when the running job is job `number`.
    fn end_numbered(&self, number: u64, how: impl FnOnce(&mut View)) {
        self.0.send_if_modified(|view| {
            if view.state != JobState::Running || view.number != number {
                return false;
            }
            how(view);
            view.finished_at = now();
            true
        });
    }
}

/// Ends the job with [`DROPPED`] when dropped, unless disarmed (S-13.34).
#[derive(Debug)]
#[must_use = "dropping it at once ends the job"]
pub(crate) struct Armed(Option<(Job, u64)>);

impl Armed {
    /// The change has begun, or the job has ended otherwise: dropping no
    /// longer ends it.
    pub(crate) fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        if let Some((job, number)) = self.0.take() {
            job.end_numbered(number, |view| {
                view.state = JobState::Error;
                view.message = Some(DROPPED.to_owned());
                view.error = Some(DROPPED.to_owned());
            });
        }
    }
}

use crate::llama::github::is_build_tag;
/// `GET /admin/llama/update`'s answer (S-13.24).
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "LlamaUpdate")]
pub(crate) struct Check {
    /// Whether the Gateway can update the program in use: only its own
    /// install.
    pub(crate) supported: bool,
    /// Why not, when not supported; else null.
    pub(crate) reason: Option<&'static str>,
    /// Where the program in use came from: `config_file`, `env`, `own`,
    /// `path` or `none`.
    pub(crate) source: &'static str,
    /// Always `ggml-org/llama.cpp`.
    pub(crate) release_repo: &'static str,
    /// The installed release.
    pub(crate) installed_tag: Option<String>,
    /// When it was installed, UTC.
    pub(crate) installed_at: Option<String>,
    /// The installed build's backend.
    pub(crate) backend: Option<String>,
    /// The latest release.
    pub(crate) latest_tag: Option<String>,
    /// Whether the latest release is newer than the installed one.
    pub(crate) update_available: bool,
    /// Whether an update is available and the install is at least 3 days
    /// old.
    pub(crate) stale: bool,
    /// Whole days since the install (UTC dates).
    pub(crate) age_days: Option<i64>,
    /// The download size of the latest release's build for the installed
    /// backend, NVIDIA's libraries included.
    pub(crate) update_size_bytes: Option<u64>,
    /// Why the latest release could not be looked up.
    pub(crate) error: Option<String>,
    /// The llama.cpp job (S-13.26).
    pub(crate) job: View,
}

/// How many days old an install must be to count as stale.
pub(crate) const STALE_DAYS: i64 = 3;

/// The build number of `tag`: the digits after a leading `b`.
fn number(tag: &str) -> Option<u64> {
    let digits: String = tag
        .strip_prefix('b')?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Whether `latest` is an update over `installed` (S-13.24): never when
/// either is empty or both are the same; by build number when both have
/// one (never a downgrade), and with the same number only when `latest`
/// is not the plain `b<number>`; always when either has none.
pub(crate) fn update_available(installed: &str, latest: &str) -> bool {
    if installed.is_empty() || latest.is_empty() || installed == latest {
        return false;
    }
    match (number(installed), number(latest)) {
        (Some(old), Some(new)) if old != new => new > old,
        (Some(_), Some(_)) => !is_build_tag(latest),
        _ => true,
    }
}

/// The days from the date of `installed_at` (`YYYY-MM-DDTHH:MM:SSZ`) to
/// `today`, both UTC; `None` when it cannot be read.
pub(crate) fn age_days(installed_at: &str, today: time::Date) -> Option<i64> {
    let part = |range: std::ops::Range<usize>| installed_at.get(range)?.parse::<u16>().ok();
    let year = i32::from(part(0..4)?);
    let month = time::Month::try_from(u8::try_from(part(5..7)?).ok()?).ok()?;
    let day = u8::try_from(part(8..10)?).ok()?;
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    Some((today - date).whole_days())
}

/// Whether an install `age_days` old is stale: an update is available
/// and it is at least [`STALE_DAYS`] old.
pub(crate) fn stale(update_available: bool, age_days: Option<i64>) -> bool {
    update_available && age_days.is_some_and(|days| days >= STALE_DAYS)
}

#[cfg(test)]
mod body_inline_tests {
    use super::*;

    #[test]
    fn s13_25_s13_42_keys_are_listed_in_words() {
        assert_eq!(listed(&["a"]), "a");
        assert_eq!(listed(&["a", "b", "c"]), "a, b or c");
        let other = read(br#"{"x": 1}"#, &["backend", "force", "confirm_large"]).unwrap_err();
        assert_eq!(
            other.object()["message"],
            "unknown field `x`; expected backend, force or confirm_large"
        );
    }
}

#[cfg(test)]
mod cache_inline_tests {
    use super::*;

    use std::time::Duration;

    fn release(tag: &str) -> Release {
        serde_json::from_value(serde_json::json!({"tag_name": tag})).unwrap()
    }

    #[test]
    fn s13_23_kept_a_day_or_a_minute() {
        assert!(fresh(
            true,
            Duration::from_hours(24) - Duration::from_secs(1)
        ));
        assert!(!fresh(true, Duration::from_hours(24)));
        assert!(fresh(false, Duration::from_secs(59)));
        assert!(!fresh(false, Duration::from_secs(60)));
    }

    #[tokio::test]
    async fn s13_23_s13_9_force_refresh_asks_again_except_during_a_hold() {
        let latest = Latest::default();
        let hold = Hold::default();
        let first = latest
            .get(false, &hold, || async { Ok(release("b1")) })
            .await;
        assert_eq!(first.unwrap().tag_name, "b1");
        let kept = latest
            .get(false, &hold, || async { Ok(release("b2")) })
            .await;
        assert_eq!(kept.unwrap().tag_name, "b1");
        let forced = latest
            .get(true, &hold, || async { Ok(release("b2")) })
            .await;
        assert_eq!(forced.unwrap().tag_name, "b2");
        // During a hold, a kept success is used, and GitHub is not asked.
        hold.start(Duration::from_secs(60));
        let during = latest
            .get(true, &hold, || async { Err("asked".to_owned()) })
            .await;
        assert_eq!(during.unwrap().tag_name, "b2");
        // Without one, the hold's error, kept as a failure.
        let latest = Latest::default();
        let refused = latest
            .get(true, &hold, || async { Err("asked".to_owned()) })
            .await;
        assert!(refused.unwrap_err().starts_with("GitHub is rate limiting"));
    }

    /// After an install the kept latest release is dropped (S-13.23,
    /// S-13.42): the next check asks again.
    #[tokio::test]
    async fn s13_23_s13_42_a_dropped_answer_is_asked_again() {
        let latest = Latest::default();
        let hold = Hold::default();
        let first = latest
            .get(false, &hold, || async { Ok(release("b1")) })
            .await;
        assert_eq!(first.unwrap().tag_name, "b1");
        latest.forget();
        let again = latest
            .get(false, &hold, || async { Ok(release("b2")) })
            .await;
        assert_eq!(again.unwrap().tag_name, "b2");
    }

    /// OVERNIGHT-DECISIONS.md 189: checks that arrive together with nothing
    /// kept share one request.
    #[tokio::test]
    async fn s13_23_checks_arriving_together_share_one_request() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let latest = Latest::default();
        let hold = Hold::default();
        let asked = AtomicUsize::new(0);
        let ask = || async {
            asked.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(200)).await;
            Ok(release("b1"))
        };
        let (first, second, third) = tokio::join!(
            latest.get(false, &hold, ask),
            latest.get(false, &hold, ask),
            latest.get(true, &hold, ask),
        );
        assert_eq!(first.unwrap().tag_name, "b1");
        assert_eq!(second.unwrap().tag_name, "b1");
        assert_eq!(third.unwrap().tag_name, "b1");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
#[path = "manage-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "manage-builds-tests.rs"]
mod builds_tests;

#[cfg(test)]
#[path = "manage-builds-builds-manage-tests.rs"]
mod builds_manage_tests;

#[cfg(test)]
#[path = "manage-hold-tests.rs"]
mod hold_tests;

#[cfg(test)]
#[path = "manage-job-tests.rs"]
mod job_tests;

#[cfg(test)]
#[path = "manage-update_check-tests.rs"]
mod update_check_tests;
