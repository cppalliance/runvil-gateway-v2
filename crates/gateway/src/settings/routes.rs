//! The routes the settings area signs up: `GET /admin/profiles`
//! and `POST /admin/switch-profile`, answered from the
//! profiles the settings file defines and the saved selection
//! ([`super::profiles`]).

use crate::http::AppState;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Applies;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::settings::profiles::SwitchError;
use crate::settings::profiles::Switched;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_secrets::Scope;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PROFILES: Route = Route {
    method: "GET",
    pattern: "/admin/profiles",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: profiles,
    lists_problems: false,
    doc: Operation {
        id: "list_profiles",
        description: "Lists the names of the profiles the settings file defines, in the file's order. \
            A profile is the set of models loaded when the Gateway starts. \
            It changes nothing; its ETag is the settings' revision. \
            To see which profile is running, use get_status; to choose the one the next start uses, use switch_profile instead.",
        tag: Tag::Status,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every profile.",
            content: Content::Json {
                schema: schema::<Profiles<'static>>,
                example: include_str!("examples/list_profiles.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SWITCH: Route = Route {
    method: "POST",
    pattern: "/admin/switch-profile",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: switch,
    lists_problems: false,
    doc: Operation {
        id: "switch_profile",
        description: "Saves which profile the Gateway starts with next time, or no profile when the name is null. \
            It loads and unloads nothing now: the running models stay until the Gateway is restarted, and the answer says whether a restart is needed. \
            A name the settings file does not define is refused and changes nothing. \
            To list the profiles, use list_profiles; to load or unload one model now, use load_model or unload_model instead.",
        tag: Tag::Status,
        marks: Marks {
            applies: Applies::AtOnce,
            restart: true,
            destructive: false,
        },
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<SwitchRequest>,
            example: include_str!("examples/switch_profile-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The selection was saved.",
            content: Content::Json {
                schema: schema::<SwitchAnswer>,
                example: include_str!("examples/switch_profile.json"),
            },
        }],
    },
};

/// `GET /admin/profiles`'s body.
#[derive(Serialize, JsonSchema)]
pub(crate) struct Profiles<'a> {
    /// Every profile's name, in the settings file's order.
    profiles: &'a [String],
}

/// `GET /admin/profiles`: every profile, in order.
fn profiles(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let body = Profiles {
            profiles: &gate.profiles.names(),
        };
        let answer = json(
            StatusCode::OK,
            serde_json::to_vec(&body).unwrap_or_default(),
        );
        // The revision only in ETag: the body is the contract's (C-7.1,
        // E-1.1). A disk too slow to read it leaves the header out.
        let view = Arc::clone(&gate.view);
        let read = tokio::task::spawn_blocking(move || view.revision());
        match tokio::time::timeout(REVISION_WAIT, read).await {
            Ok(Ok(revision)) => crate::settings::revision::with_etag(answer, &revision),
            _ => answer,
        }
    })
}

/// How long `GET /admin/profiles` waits for the revision.
const REVISION_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// `POST /admin/switch-profile`'s body, for the OpenAPI document
/// only: the route reads the body itself, so its refusals keep the
/// contract's code.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The profile to start with next time (C-7.3).")]
pub(crate) struct SwitchRequest {
    /// A profile's name, as list_profiles gives it, or null for no
    /// profile.
    pub(crate) name: Option<String>,
}

/// `POST /admin/switch-profile`'s answer.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct SwitchAnswer {
    /// The selection now saved, or null for no profile.
    profile: Option<String>,
    /// Whether it differs from the running profile, so a restart is needed
    /// to start it.
    restart_required: bool,
}

/// A 400 `switch_failed` with `message`.
fn switch_failed(message: String) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::SwitchFailed,
        message,
    )
}

/// The name a switch's body asks for: a text, or `None` for null.
async fn wanted(request: Request) -> Result<Option<String>, ApiError> {
    const SHAPE: &str = "{\"name\": \"<profile>\"} or {\"name\": null}";
    let (parts, body) = request.into_parts();
    let bytes = read_json(&parts, body).await?;
    let expected = |detail: &str| switch_failed(format!("expected {SHAPE}: {detail}"));
    let object = match serde_json::from_slice(&bytes) {
        Ok(Value::Object(object)) => object,
        Ok(_) => return Err(expected("the body is not a JSON object")),
        Err(error) => return Err(expected(&error.to_string())),
    };
    match object.get("name") {
        Some(Value::String(name)) => Ok(Some(name.clone())),
        Some(Value::Null) => Ok(None),
        Some(_) => Err(expected("`name` is not a string or null")),
        None => Err(expected("`name` is missing")),
    }
}

/// `POST /admin/switch-profile`.
fn switch(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let switched = async {
            let name = wanted(request).await?;
            let profiles = Arc::clone(&gate.profiles);
            let done = tokio::task::spawn_blocking(move || profiles.switch(name.as_deref()))
                .await
                .map_err(|error| {
                    ApiError::task_failed("saving the profile selection", &error.to_string())
                })?;
            match done {
                Ok(switched) => Ok(switched),
                Err(SwitchError::Malformed(message)) => Err(switch_failed(message)),
                Err(SwitchError::Undefined(message)) => Err(ApiError::new(
                    StatusCode::NOT_FOUND,
                    ErrorType::InvalidRequest,
                    crate::http::error::ErrorCode::ProfileNotFound,
                    message,
                )),
                Err(SwitchError::Write(reason)) => Err(write_error(&reason)),
            }
        };
        match switched.await {
            Ok(Switched {
                profile,
                restart_required,
            }) => {
                if let Some(name) = &profile {
                    tracing::info!("saved the profile selection \"{name}\"");
                } else {
                    tracing::info!("saved the profile selection: no profile");
                }
                let body = SwitchAnswer {
                    profile,
                    restart_required,
                };
                json(
                    StatusCode::OK,
                    serde_json::to_vec(&body).unwrap_or_default(),
                )
            }
            Err(error) => error.into_response(),
        }
    })
}

/// 500 `config_write_error`: the selection could not be saved.
/// The reason, with the file's path, goes to the log only.
fn write_error(reason: &str) -> ApiError {
    tracing::error!("{reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        crate::http::error::ErrorCode::ConfigWriteError,
        "the profile selection could not be saved; the Gateway's log says why",
    )
}

use crate::progress::queue::Slot;
use crate::settings::apply as effects;
use crate::settings::apply as write;
use crate::settings::apply::APPLYING;
use crate::settings::apply::Applied;
use crate::settings::apply::Job;
use crate::settings::apply::Refusal;
use crate::settings::apply::Running;
use crate::settings::apply::apply;
use crate::settings::change_log::Action;
use crate::settings::live::Edits;
use crate::settings::live::Late;
use crate::settings::revision;
use crate::settings::stage::Place;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Kind;
use crate::settings::stage::routes::late;
use crate::settings::stage::routes::not_set_up;
use crate::settings::stage::routes::ok;
use crate::settings::stage::routes::server_error;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
/// How long an apply may take, waiting for another edit included: its
/// checks parse every chat template the edit changes.
pub(crate) const APPLY_WAIT: Duration = Duration::from_secs(60);

/// How long before the request gives up an apply must have begun writing,
/// so a write never follows a "did not finish in time" answer.
const WRITE_MARGIN: Duration = Duration::from_secs(5);

/// When an apply asked for at `asked` must have begun writing.
pub(crate) fn write_deadline(asked: Instant) -> Instant {
    asked + APPLY_WAIT.saturating_sub(WRITE_MARGIN)
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static APPLY: Route = Route {
    method: "POST",
    pattern: "/admin/config-apply",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: post_apply,
    lists_problems: true,
    doc: Operation {
        id: "apply_staged_config",
        description: "Writes the staged edit into the settings file and the saved keys, keeping the owner's comments and layout, after checking it once more against the file on disk now. \
            An edit that no longer passes a check stays staged, as it does when writing fails; with nothing staged it answers applied false. \
            Each change then takes effect as its applies says: reloaded is true when one took effect without a restart, restart_required when one waits for the next start. \
            A loaded model whose settings changed keeps running and shows reload_required until it is loaded again. \
            Send the revision of review_staged_config's answer (?revision= or If-Match), so an edit staged since is never applied unseen; to drop the edit instead, use revert_staged_config.",
        tag: Tag::Settings,
        marks: Marks {
            applies: Applies::AtOnce,
            restart: true,
            destructive: true,
        },
        path: &[],
        query: &[revision::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The staged edit is applied, or nothing was staged.",
            content: Content::Json {
                schema: schema::<ApplyAnswer>,
                example: include_str!("examples/apply_staged_config.json"),
            },
        }],
    },
};

/// `POST /admin/config-apply`'s answer.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct ApplyAnswer {
    /// False when nothing was staged (then nothing happened).
    applied: bool,
    /// Whether any change took effect at once.
    reloaded: bool,
    /// Whether a change takes effect only at the next start.
    restart_required: bool,
    /// The settings' revision after this apply.
    revision: String,
}

impl ApplyAnswer {
    /// The answer for `applied`, at `revision`.
    fn new(applied: Applied, revision: String) -> Self {
        Self {
            applied: applied.applied,
            reloaded: applied.reloaded,
            restart_required: applied.restart_required,
            revision,
        }
    }
}

/// The apply's check just before writing: a revert since `ticket` cancels
/// it; else the queue's one decision is taken, so a queue cancel
/// answers true only if it came first. Whether the apply is cancelled.
fn last_check(queued: &Slot, edits: &Edits, ticket: u64) -> bool {
    edits.cancelled_since(ticket) || !queued.commit()
}

/// `POST /admin/config-apply`.
fn post_apply(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let parts = request.into_parts().0;
        let caller = By::of(&parts.extensions);
        // Only what the applier reviewed is applied.
        let asked = match revision::asked(&parts, true) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let settings_file = view.settings_file().to_path_buf();
        let progress = gate.progress.clone();
        let edits = view.edits().clone();
        // A revert or a queue cancel from here on cancels this apply,
        // which waits in the command queue for its turn.
        let ticket = edits.ticket();
        let queued = (progress.queue()).add(APPLYING, crate::progress::Kind::Apply, false);
        let deadline = write_deadline(Instant::now());
        let running_profile = gate.profiles.running().map(str::to_owned);
        let runtime = tokio::runtime::Handle::current();
        let services = Arc::clone(&gate);
        let checked = Arc::clone(&view);
        let work = move || {
            // Under the lock, so nothing is staged between the check and
            // the apply.
            queued.start();
            checked.notice_hand_edits();
            revision::check(asked.as_deref(), &checked.revision()).map_err(Err)?;
            let var = |name: &str| std::env::var(name).ok();
            let var_os = |name: &str| std::env::var_os(name);
            let cancelled = || last_check(&queued, &edits, ticket);
            let running = staging.live.get();
            let entries = services.view.report().settings(&var_os);
            let started = AtomicBool::new(false);
            let first = |staged: &crate::settings::Settings| {
                let owner = caller.kind == Kind::Page;
                tunnel_first(&services, &runtime, (staged, &running), owner, &started)
            };
            let outcome = apply(
                &Job {
                    place: Place {
                        settings_file: &settings_file,
                        store: &staging.store,
                        places: &staging.places,
                        var: &var,
                        var_os: &var_os,
                        deadline: Some(deadline),
                    },
                    progress: &progress,
                    secrets: &staging.secrets,
                    cancelled: &cancelled,
                    running: Some(Running {
                        settings: &running,
                        entries: &entries,
                        state_file: &staging.state_file,
                        profile: running_profile.as_deref(),
                        first: &first,
                    }),
                },
                &write::go,
            );
            // Nothing was written: a public address this apply started stops.
            if outcome.is_err() && started.load(Ordering::SeqCst) {
                services.tunnel.stop();
            }
            let outcome = outcome.map_err(Ok)?;
            // Step 4, under the lock, so the next edit sees it in effect; the
            // removed entries' unloads start here, so a request that stops
            // waiting cannot drop them.
            let effects = outcome
                .settings
                .map_or_else(effects::Effects::default, |settings| {
                    effects::take_effect(&services, &staging.live, settings, &staging.secrets)
                });
            for name in effects.removed {
                let loads = Arc::clone(&services.loads);
                drop(runtime.spawn(async move { loads.unload_removed(&name).await }));
            }
            // A replaced embedding helper is unloaded, even mid-reply.
            if let Some(name) = effects.helper {
                let loads = Arc::clone(&services.loads);
                drop(runtime.spawn(async move { loads.unload_replaced_helper(&name).await }));
            }
            // A new scan folder's models are found at once, a removed
            // one's dropped once they answer nothing.
            if effects.scan_changed {
                let library = Arc::clone(&services.library);
                drop(runtime.spawn(library.follow_scan_change()));
            }
            if outcome.applied.applied {
                checked.log_change(Action::Apply, &caller, &outcome.changes);
            }
            Ok((outcome.applied, checked.revision()))
        };
        match view.edits().run(APPLY_WAIT, work).await {
            Ok(Ok((applied, revision))) => {
                if applied.applied {
                    tracing::info!(
                        "applied the staged settings edit (reloaded: {}, restart required: {})",
                        applied.reloaded,
                        applied.restart_required
                    );
                }
                ok(&ApplyAnswer::new(applied, revision))
            }
            Ok(Err(Err(error))) => error.structured().into_response(),
            Ok(Err(Ok(refusal))) => refused(refusal),
            Err(why) => late("applying the settings edit", &why),
        }
    })
}
/// The answer for `refusal`: in each case nothing was written and
/// the edit stays staged. A 4xx lists its problems.
fn refused(refusal: Refusal) -> Response {
    use crate::http::error::ErrorCode;
    match refusal {
        Refusal::Rejected(refused) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorType::InvalidRequest,
            ErrorCode::ConfigWriteRejected,
            refused.message,
        )
        .with_errors(refused.errors)
        .into_response(),
        Refusal::Unreadable(reason) => server_error(
            ErrorCode::ConfigReadError,
            &format!("the settings file cannot be read for applying: {reason}"),
            "the settings file cannot be read; the Gateway's log says why",
        ),
        Refusal::Pending(reason) => crate::settings::stage::routes::pending_error(&reason),
        Refusal::NotWritten(reason) => server_error(
            ErrorCode::ConfigWriteError,
            &reason,
            format!("the settings were not changed: {reason}"),
        ),
        Refusal::Changed(message) => ApiError::new(
            StatusCode::CONFLICT,
            ErrorType::InvalidRequest,
            ErrorCode::ConfigFileChanged,
            message,
        )
        .structured()
        .into_response(),
        Refusal::Cancelled => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorType::Server,
            ErrorCode::ApplyCancelled,
            "the apply was cancelled before anything was written; the edit is still staged",
        )
        .into_response(),
        Refusal::Late => late("applying the settings edit", &Late::TimedOut),
        Refusal::SignInRequired => ApiError::tunnel_owner_only().structured().into_response(),
        Refusal::ReloadFailed(reason) => {
            server_error(ErrorCode::ApplyReloadFailed, &reason, reason.clone())
        }
    }
}

/// Step 2 for the public address: when the staged settings
/// `staged` have it on and it is not running (`running` being the
/// settings in effect), an edit that turns it on needs the sign-in cookie
/// (`owner`), and it is started now, so a failure writes nothing;
/// `started` then says so. A key leaves one that failed as it is: only the
/// owner starts it again.
fn tunnel_first(
    gate: &Arc<AppState>,
    runtime: &tokio::runtime::Handle,
    (staged, running): (&crate::settings::Settings, &crate::settings::Settings),
    owner: bool,
    started: &AtomicBool,
) -> Result<(), Refusal> {
    if !staged.public_tunnel || gate.tunnel.is_up() {
        return Ok(());
    }
    if !owner {
        return if running.public_tunnel {
            Ok(())
        } else {
            Err(Refusal::SignInRequired)
        };
    }
    let factory = gate.public_router_factory();
    runtime
        .block_on(gate.tunnel.start(&factory))
        .map_err(|why| {
            Refusal::ReloadFailed(format!("the public address could not start: {why}"))
        })?;
    started.store(true, Ordering::SeqCst);
    Ok(())
}

use crate::http::registry::operation::Parameter;
use crate::settings::change_log::Author;
use crate::settings::change_log::limit;
use crate::settings::stage::review::Change;
use crate::settings::view::View;
/// How long reading the log may take, waiting for an edit included.
const LOG_WAIT: Duration = Duration::from_secs(10);

/// `?limit=`, for the OpenAPI document.
const LIMIT: Parameter = Parameter {
    name: "limit",
    description: "How many entries to answer, newest first: 1 to 1000 (default 100).",
    required: false,
    schema: schema::<u32>,
    example: "20",
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CONFIG_LOG: Route = Route {
    method: "GET",
    pattern: "/admin/config-log",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_log,
    lists_problems: true,
    doc: Operation {
        id: "config_log",
        description: "Lists the changes made to the configuration, newest first: each staging write, revert and apply, with who made it and the rows of the change set, each named API key made or revoked (its id, name and scope), and each hand edit of the settings file the Gateway noticed. \
            Keys show only as \"***\" or null, and a ${NAME} reference as written, never its value. Dry runs and refused writes are not listed; the newest 1000 entries are kept. It changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[LIMIT],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The newest entries.",
            content: Content::Json {
                schema: schema::<LogAnswer>,
                example: include_str!("examples/config_log.json"),
            },
        }],
    },
};

/// `GET /admin/config-log`'s answer.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct LogAnswer {
    /// The entries, newest first.
    #[schemars(with = "Vec<LogEntry>")]
    entries: Vec<Value>,
}

/// One entry of the change log, for the OpenAPI document only:
/// the route answers the entries as the file holds them.
#[derive(JsonSchema)]
#[schemars(rename = "ConfigLogEntry")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route answers the file's entries"
)]
struct LogEntry {
    /// When, in RFC 3339.
    at: String,
    /// What was done.
    action: Action,
    /// Who did it.
    by: Author,
    /// The settings' revision after it.
    revision: String,
    /// The rows of the change set; empty for a hand edit and the
    /// key actions.
    changes: Vec<Change>,
    /// For a named key made or revoked: its id.
    id: Option<String>,
    /// For a named key made or revoked: its name.
    name: Option<String>,
    /// For a named key made or revoked: its scope.
    scope: Option<String>,
}

/// `GET /admin/config-log`.
fn get_log(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let limit = match limit(request.uri().query().unwrap_or_default()) {
            Ok(limit) => limit,
            Err(error) => return error.structured().into_response(),
        };
        match read_now(Arc::clone(&gate.view), limit).await {
            Ok(None) => not_set_up(),
            Ok(Some(Ok(entries))) => ok(&LogAnswer { entries }),
            Ok(Some(Err(error))) => {
                tracing::error!("the change log cannot be read: {error}");
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorType::Server,
                    crate::http::error::ErrorCode::ConfigLogError,
                    "the change log cannot be read; the Gateway's log says why",
                )
                .into_response()
            }
            Err(why) => late("reading the change log", &why),
        }
    })
}

/// The newest `limit` entries of `view`'s change log, a hand edit noticed
/// first while no edit runs (it never waits for one, as `GET
/// /admin/config` and `config-dirty`); `None` without staging.
async fn read_now(
    view: Arc<View>,
    limit: usize,
) -> Result<Option<std::io::Result<Vec<Value>>>, Late> {
    let Some(staging) = view.staging().cloned() else {
        return Ok(None);
    };
    let held = view.edits().try_hold();
    let work = tokio::task::spawn_blocking(move || {
        if let Some(_held) = held {
            view.notice_hand_edits();
        }
        Some(staging.change_log.read(limit))
    });
    match tokio::time::timeout(LOG_WAIT, work).await {
        Ok(Ok(read)) => Ok(read),
        Ok(Err(error)) => Err(Late::Stopped(error.to_string())),
        Err(_) => Err(Late::TimedOut),
    }
}

use crate::http::registry::Credential;
use crate::settings::view as config;
use crate::settings::view as env;
use crate::settings::view::entries::Entry;
use std::collections::BTreeMap;
/// How long the disk work of a read may take before 500
/// `blocking_task_failed`.
const VIEW_DISK_WAIT: Duration = Duration::from_secs(10);

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ENV: Route = Route {
    method: "GET",
    pattern: "/admin/env",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: list_env,
    lists_problems: false,
    doc: Operation {
        id: "list_env_variables",
        description: "Lists, by name only, every variable in the .env file beside the settings file and every variable a ${NAME} in the settings file names: whether each has a value now, a short hint of it, and the settings that use it. \
            Values are never returned, and no route writes .env: it is edited by hand and read at the next start. \
            It changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every variable, by name.",
            content: Content::Json {
                schema: schema::<EnvAnswer>,
                example: include_str!("examples/list_env_variables.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CONFIG: Route = Route {
    method: "GET",
    pattern: "/admin/config",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_config,
    lists_problems: true,
    doc: Operation {
        id: "get_config",
        description: "Answers the settings file as it is on disk now, as JSON in TOML's shape, and every setting's entry: its value in effect, its default, where the value comes from, when a change takes effect and whether it can be changed through the Gateway. \
            A key written in the file shows as \"***\" (a ${NAME} reference as written), and so does a key saved from the Settings page; a secret's entry has no value, only its status and a short hint. \
            The values in effect can differ from the file when it was changed by hand after the start. \
            The entry of local.scan_dirs also lists each scan folder in effect (the settings file's, then those of --scan-dir): the folder as written, whether its subfolders are searched, where it comes from, its status looked at now (ok, missing, permission_denied, unreadable, partial, or slow when it could not be looked at in time) and the models found in it, named by their location codes for a program holding the key, and that of server.public_tunnel gives the public address's state (off, starting, running or failed), its address while running and the reason while failed. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The settings file and every setting.",
            content: Content::Json {
                schema: schema::<ConfigAnswer>,
                example: include_str!("examples/get_config.json"),
            },
        }],
    },
};

/// `GET /admin/config`'s body.
#[derive(Serialize, JsonSchema)]
pub(crate) struct ConfigAnswer {
    /// The settings file as it is on disk now; secrets as `"***"`.
    #[schemars(schema_with = "crate::http::registry::operation::settings_file")]
    config: serde_json::Map<String, serde_json::Value>,
    /// Every setting's entry, by `<section>.<key>`.
    settings: BTreeMap<String, Entry>,
    /// The settings' revision, also in `ETag`.
    pub(crate) revision: String,
}

/// `GET /admin/config`'s answer, read now from `view`: the revision
/// first, then the content, so a change in between leaves the revision
/// stale and the next write is refused, never undoing it.
/// `between` runs between the two reads (a test hook).
pub(crate) fn config_answer(
    view: &View,
    between: &dyn Fn(),
) -> Result<ConfigAnswer, (std::path::PathBuf, String)> {
    let revision = view.revision();
    between();
    // The saved keys as they are on disk now, so a key an apply saved or
    // removed shows as it is.
    let saved = view
        .staging()
        .and_then(|staging| staging.store.raw().ok())
        .map_or_else(
            || view.report().saved().to_vec(),
            |keys| keys.iter().map(|raw| raw.setting().to_owned()).collect(),
        );
    let file = config::read(view.settings_file(), &saved);
    let settings = view.report().settings(&|name| std::env::var_os(name));
    file.map(|config| ConfigAnswer {
        config,
        settings,
        revision,
    })
    .map_err(|reason| (view.settings_file().to_path_buf(), reason))
}

/// `GET /admin/config`, with the scan folders' report under
/// `local.scan_dirs`: models named by their location codes unless
/// the caller came with the sign-in cookie.
fn get_config(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        // A hand edit is noticed only while no edit runs: this never waits.
        let held = view.edits().try_hold();
        let work = tokio::task::spawn_blocking(move || {
            if let Some(_held) = held {
                view.notice_hand_edits();
            }
            config_answer(&view, &|| {})
        });
        let read = match tokio::time::timeout(VIEW_DISK_WAIT, work).await {
            Ok(Ok(read)) => read,
            Ok(Err(error)) => {
                return ApiError::task_failed(
                    "reading the settings file",
                    &format!("the disk work stopped: {error}"),
                )
                .into_response();
            }
            Err(_) => {
                return ApiError::task_failed(
                    "reading the settings file",
                    "the disk did not answer in time",
                )
                .into_response();
            }
        };
        match read {
            Ok(mut answer) => {
                if let Some(entry) = answer.settings.get_mut("server.public_tunnel") {
                    entry.tunnel = Some(gate.tunnel.report());
                }
                if let Some(entry) = answer.settings.get_mut("local.scan_dirs") {
                    // Answered in time whatever the drives do.
                    entry.folders = Some(Arc::clone(&gate.library).scan_folders(paths).await);
                }
                crate::settings::revision::with_etag(
                    json(
                        StatusCode::OK,
                        serde_json::to_vec(&answer).unwrap_or_default(),
                    ),
                    &answer.revision,
                )
            }
            Err((file, reason)) => {
                // The reason names the file and a line, never a value.
                tracing::error!(
                    "the settings file {} cannot be read: {reason}",
                    file.display()
                );
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorType::Server,
                    crate::http::error::ErrorCode::ConfigReadError,
                    "the settings file cannot be read; the Gateway's log says why",
                )
                .into_response()
            }
        }
    })
}

/// `GET /admin/env`'s body.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct EnvAnswer {
    /// The variables in `.env`, in its order, then those only the settings
    /// file names.
    variables: Vec<env::Variable>,
}

/// `GET /admin/env`.
fn list_env(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let settings_file = gate.view.settings_file().to_path_buf();
        let work = tokio::task::spawn_blocking(move || {
            env::list(&settings_file, &|name| std::env::var(name).ok())
        });
        let listed = match tokio::time::timeout(VIEW_DISK_WAIT, work).await {
            Ok(Ok(listed)) => listed,
            Ok(Err(error)) => {
                return ApiError::task_failed(
                    "reading the .env file",
                    &format!("the disk work stopped: {error}"),
                )
                .into_response();
            }
            Err(_) => {
                return ApiError::task_failed(
                    "reading the .env file",
                    "the disk did not answer in time",
                )
                .into_response();
            }
        };
        match listed {
            Ok(variables) => json(
                StatusCode::OK,
                serde_json::to_vec(&EnvAnswer { variables }).unwrap_or_default(),
            ),
            Err(problems) => {
                // The problems name the file and the line, never a value;
                // the answer names neither.
                for problem in &problems {
                    tracing::error!("{problem}");
                }
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorType::Server,
                    crate::http::error::ErrorCode::EnvFileError,
                    "the .env file beside the settings file cannot be read; the Gateway's log says why",
                )
                .into_response()
            }
        }
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "routes-apply-tests.rs"]
mod apply_tests;

#[cfg(test)]
#[path = "routes-change_log-tests.rs"]
mod change_log_tests;

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod view_tests;
