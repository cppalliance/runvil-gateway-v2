//! The staging routes (part 26d): `PUT /admin/config` stages an edit,
//! `GET /admin/config-pending` and `GET /admin/config-dirty`
//! review it, `POST /admin/config-revert` deletes it.
//! `PUT /admin/config?dry_run=true` makes every check and stages nothing;
//! each staged change is credited to its caller.
//! This computer only, with the key or the sign-in cookie; the
//! cross-site check covers them, and the body is read as every
//! route reads one (415, 413, 408). Staging, the review and the revert run
//! one at a time, each within its time limit; the dirty
//! check reads only and may be polled.

use crate::http::AppState;
use crate::http::body::read_json;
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
use crate::settings::live::Late;
use crate::settings::revision;
use crate::settings::stage as dry_run;
use crate::settings::stage::DryRunAnswer;
use crate::settings::stage::review;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Dirty;
use crate::settings::stage::review::Pending;
use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_secrets::Scope;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
/// How long a review or a revert may take.
const DISK_WAIT: Duration = Duration::from_secs(10);

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STAGE: Route = Route {
    method: "PUT",
    pattern: "/admin/config",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: put_config,
    lists_problems: true,
    doc: Operation {
        id: "stage_config",
        description: "Checks an edited configuration and keeps it as a staged edit; nothing takes effect until it is applied. \
            Send the whole configuration as get_config's config: a key as \"***\" keeps the current one, text holding a ${...} reference, anywhere in it, is kept as written only where it already is (one can only be added by editing gateway.toml), other text is a new key saved encrypted, and a key left out or null is removed. \
            Settings only a hand edit may change, and a value an environment variable decides, are refused; every other problem comes in one answer, and a refusal stages nothing. \
            Send the revision of the read the edit was made from (?revision= or If-Match); staging again replaces the staged edit, review_staged_config shows it and revert_staged_config drops it. \
            With ?dry_run=true it stages nothing and answers the changes the review would then show, needing no revision; with ?import=true it stages an export (get_config's config, also from another computer), staging keys it cannot keep without one and keeping settings only a hand edit may change as they are, each listed in the answer.",
        tag: Tag::Settings,
        marks: Marks {
            applies: Applies::Staged,
            restart: true,
            destructive: false,
        },
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY, dry_run::IMPORT],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<StageRequest>,
            example: include_str!("../examples/stage_config-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The edit is staged, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<StageResult>,
                example: include_str!("../examples/stage_config.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PENDING: Route = Route {
    method: "GET",
    pattern: "/admin/config-pending",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_pending,
    lists_problems: true,
    doc: Operation {
        id: "review_staged_config",
        description: "Shows the staged edit and what applying it would change: one row per changed setting or entry, with the value in effect, the staged value and when the change would take effect, and whether a restart would be needed. \
            Keys show only as \"***\" or null. It also gives the saved profile selection and the settings' revision (also in ETag), which a write sends back. It changes nothing; to ask cheaply whether anything is staged, use config_dirty.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The staged edit, or none.",
            content: Content::Json {
                schema: schema::<Pending>,
                example: include_str!("../examples/review_staged_config.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static DIRTY: Route = Route {
    method: "GET",
    pattern: "/admin/config-dirty",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_dirty,
    lists_problems: true,
    doc: Operation {
        id: "config_dirty",
        description: "Says whether an edit is staged, which settings files it would change and which top-level sections differ. \
            It checks nothing, so a page may ask it often; its revision (also in ETag) changes whenever the settings or the staged edit change. It changes nothing; for the changes themselves, use review_staged_config.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Whether anything is staged.",
            content: Content::Json {
                schema: schema::<Dirty>,
                example: include_str!("../examples/config_dirty.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REVERT: Route = Route {
    method: "POST",
    pattern: "/admin/config-revert",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Stage,
    handler: self::post_revert,
    lists_problems: true,
    doc: Operation {
        id: "revert_staged_config",
        description: "Discards the staged edit by deleting its files. The settings file, the saved keys and the profile selection are untouched, and nothing running changes. \
            With nothing staged it deletes nothing. To change the settings, stage a new edit with stage_config. \
            It needs no revision, but one sent is checked.",
        tag: Tag::Settings,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[revision::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The staged files deleted.",
            content: Content::Json {
                schema: schema::<self::RevertAnswer>,
                example: include_str!("../examples/revert_staged_config.json"),
            },
        }],
    },
};

/// `PUT /admin/config`'s body, for the OpenAPI document only: the
/// route reads the body itself, so its refusals keep the spec's codes.
#[derive(Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route reads the body itself"
)]
#[schemars(description = "A whole configuration to stage (S-2.7).")]
pub(crate) struct StageRequest {
    /// The whole configuration, as get_config's `config`; other fields of
    /// get_config's answer are ignored.
    #[schemars(schema_with = "crate::http::registry::operation::settings_file")]
    pub(crate) config: serde_json::Map<String, serde_json::Value>,
    /// Used only when choosing the embedding model.
    pub(crate) force: Option<bool>,
}

/// `PUT /admin/config`'s answer.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct StageAnswer {
    /// Each staged file written.
    staged: Vec<String>,
    /// The settings' revision after this write.
    revision: String,
    /// For an import, what it left out or kept.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    imported: Option<crate::settings::stage::Imported>,
}

/// `PUT /admin/config`'s answers, for the OpenAPI document only: the
/// staged files, or a dry run's changes.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "StageResult")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route answers each kind itself"
)]
pub(in crate::settings) enum StageResult {
    /// The edit is staged.
    Staged(StageAnswer),
    /// A dry run: nothing is staged.
    DryRun(DryRunAnswer),
}

/// `PUT /admin/config`.
fn put_config(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let caller = By::of(&parts.extensions);
        // A write names the revision it was made from; a dry run
        // needs none, so this is read before the body.
        let asked = match dry_run::asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let body = match read_json(&parts, body).await {
            Ok(body) => body,
            Err(error) => return error.structured().into_response(),
        };
        // S-15.39 step 2, before the edits lock: it asks Hugging Face.
        if let Err(error) = self::verify(&gate, &body).await {
            return error.structured().into_response();
        }
        let import = asked.import;
        let written =
            self::staging_write(&gate, (asked, caller), move |_, _| Ok(body), |_, _, _| ()).await;
        match written {
            Ok(Done {
                outcome: Outcome::Staged(staged, imported),
                revision,
                ..
            }) => {
                tracing::info!("staged a settings edit");
                ok(&StageAnswer {
                    staged: texts(staged),
                    revision,
                    imported,
                })
            }
            Ok(Done {
                outcome: Outcome::DryRun(run),
                revision,
                ..
            }) => ok(&DryRunAnswer {
                dry_run: true,
                revision,
                changes: run.changes,
                restart_required: run.restart_required,
                imported: import.then_some(run.imported),
            }),
            Err(failed) => failed.into_response(),
        }
    })
}

/// `GET /admin/config-pending`.
fn get_pending(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let running_profile = gate.profiles.running().map(str::to_owned);
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                review::pending_now(&view, &staging, running_profile.as_deref(), &|| {})
            }
        };
        match view.edits().run(DISK_WAIT, work).await {
            Ok(Ok(pending)) => {
                let tag = pending.revision.clone();
                revision::with_etag(ok(&pending), &tag)
            }
            Ok(Err(reason)) => pending_error(&reason),
            Err(why) => late("reading the staged edit", &why),
        }
    })
}

/// `GET /admin/config-dirty`: reads only, without waiting for an
/// edit running.
fn get_dirty(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        // A hand edit is noticed only while no edit runs: this never waits.
        let held = view.edits().try_hold();
        let work = tokio::task::spawn_blocking(move || {
            if let Some(_held) = held {
                view.notice_hand_edits();
            }
            review::dirty_now(&view, &staging, &|| {})
        });
        match tokio::time::timeout(DISK_WAIT, work).await {
            Ok(Ok(Ok(dirty))) => {
                let tag = dirty.revision.clone();
                revision::with_etag(ok(&dirty), &tag)
            }
            Ok(Ok(Err(reason))) => pending_error(&reason),
            Ok(Err(error)) => late("reading the staged edit", &Late::Stopped(error.to_string())),
            Err(_) => late("reading the staged edit", &Late::TimedOut),
        }
    })
}

use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
use crate::settings::stage::files;
use axum::http::StatusCode;
use std::path::PathBuf;
/// The paths as text.
pub(crate) fn texts(paths: Vec<PathBuf>) -> Vec<String> {
    paths
        .into_iter()
        .map(|path| path.display().to_string())
        .collect()
}

/// `value` as a 200 JSON answer.
pub(crate) fn ok(value: &impl Serialize) -> Response {
    json(
        StatusCode::OK,
        serde_json::to_vec(value).unwrap_or_default(),
    )
}

/// A 500 with `code`, for the log `reason` and the answer `message`.
pub(crate) fn server_error(
    code: crate::http::error::ErrorCode,
    reason: &str,
    message: impl Into<String>,
) -> Response {
    tracing::error!("{reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        code,
        message,
    )
    .into_response()
}

/// 500 `blocking_task_failed` for `what`, which gave no answer (decision
/// 13).
pub(crate) fn late(what: &str, late: &Late) -> Response {
    let reason = match late {
        Late::TimedOut => "it did not finish in time".to_owned(),
        Late::Stopped(why) => format!("the disk work stopped: {why}"),
    };
    let message = format!("{what} failed: {reason}");
    server_error(
        crate::http::error::ErrorCode::BlockingTaskFailed,
        &message,
        message.clone(),
    )
}

/// 500 for the edit routes when the Gateway was set up without staging
/// (only in tests of other routes).
pub(crate) fn not_set_up() -> Response {
    server_error(
        crate::http::error::ErrorCode::ConfigWriteError,
        "the settings routes were set up without the staged files",
        "settings cannot be staged in this run",
    )
}

/// 500 `pending_config_error`: an incomplete staged edit says so
/// (revert and stage again); a file that cannot be read is named only in
/// the log.
pub(crate) fn pending_error(reason: &str) -> Response {
    let shown = if reason == files::INCOMPLETE {
        files::INCOMPLETE
    } else {
        "a staged settings file cannot be read; the Gateway's log says why"
    };
    server_error(
        crate::http::error::ErrorCode::PendingConfigError,
        reason,
        shown,
    )
}

use crate::llama::loads::idle::Names;
use crate::llama::loads::idle::name_problem;
use serde_json::Value;
/// The embedding model `[local]` names in the staged file when there is
/// one, else in the settings file.
fn current(settings_file: &std::path::Path) -> Option<String> {
    let text = match files::read_next(settings_file) {
        Ok(Some(staged)) => staged,
        _ => std::fs::read_to_string(settings_file).ok()?,
    };
    let table: toml::Table = text.parse().ok()?;
    table
        .get("local")?
        .get("embedding_model")?
        .as_str()
        .map(|name| name.trim().to_owned())
}

/// The refusal for a name that could not be verified.
fn unverified(message: String) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::EmbeddingModelUnverified,
        message,
    )
}

/// Verifies the embedding model the staging request `body` chooses, as
/// S-15.39's step 2 says; `Ok` when it chooses none, the default, the
/// choice already staged or in the file, or carries `force`. A body or a
/// name staging will refuse itself passes here.
pub(crate) async fn verify(gate: &AppState, body: &[u8]) -> Result<(), ApiError> {
    let Ok(sent) = serde_json::from_slice::<Value>(body) else {
        return Ok(());
    };
    if sent["force"] == Value::Bool(true) {
        return Ok(());
    }
    let Some(name) = sent["config"]["local"]["embedding_model"]
        .as_str()
        .map(str::trim)
    else {
        return Ok(());
    };
    let names = Names::of(Some(name));
    if name_problem(name).is_some() || !names.custom() {
        return Ok(());
    }
    let file = gate.view.settings_file().to_path_buf();
    let already = tokio::task::spawn_blocking(move || current(&file))
        .await
        .ok()
        .flatten();
    if already.as_deref() == Some(name) {
        return Ok(());
    }
    let checked = tokio::time::timeout(STAGE_WAIT, check(gate, name, &names)).await;
    checked.unwrap_or_else(|_| Err(unverified(not_verified(name))))
}

/// The tag check (when the name's repo does not say GGUF) and the files'
/// check.
async fn check(gate: &AppState, name: &str, names: &Names) -> Result<(), ApiError> {
    let repo = name.split(':').next().unwrap_or(name);
    if names.gguf_repo != repo
        && let Some((org, repo)) = repo.split_once('/')
        && !gate.hf.ask_about(None, org, repo).await.embedding
    {
        return Err(unverified(not_verified(name)));
    }
    match gate.loads.resolve(name).await.error {
        None => Ok(()),
        Some(reason) => Err(unverified(reason)),
    }
}

/// S-15.39's message for a name that could not be verified.
fn not_verified(name: &str) -> String {
    format!(
        "Could not verify \"{name}\" as an embedding model on Hugging Face (it may be the wrong model type, gated, or you may be offline)."
    )
}

use crate::settings::change_log::Action;
use crate::settings::stage::review::Change;
use std::time::Instant;
/// `POST /admin/config-revert`'s answer.
#[derive(Serialize, JsonSchema)]
pub(in crate::settings) struct RevertAnswer {
    /// Each staged file deleted; empty when nothing was staged.
    reverted: Vec<String>,
    /// The settings' revision after this revert.
    revision: String,
}

/// `POST /admin/config-revert`.
pub(crate) fn post_revert(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let parts = request.into_parts().0;
        let caller = By::of(&parts.extensions);
        // A revert needs no revision, but one sent is checked.
        let asked = match revision::asked(&parts, false) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let deadline = Instant::now() + DISK_WAIT;
        // A stale revision cancels no apply either: it is checked before
        // the cancel, and again under the lock.
        if let Some(asked) = asked.as_deref()
            && let Some(answer) = stale_now(&view, asked).await
        {
            return answer;
        }
        let settings_file = view.settings_file().to_path_buf();
        // A revert during an apply cancels the apply first, but a
        // key that reverts only its own changes cancels nothing.
        let own_only = caller.reverts_only_its_own();
        if !own_only {
            view.edits().cancel_applies();
        }
        let checked = Arc::clone(&view);
        let running_profile = gate.profiles.running().map(str::to_owned);
        let work = move || {
            checked.notice_hand_edits();
            revision::check(asked.as_deref(), &checked.revision()).map_err(Err)?;
            if Instant::now() >= deadline {
                return Err(Ok(
                    "it did not start in time; nothing was deleted".to_owned()
                ));
            }
            // What the revert drops.
            let pending =
                review::pending_now(&checked, &staging, running_profile.as_deref(), &|| {});
            let dropped = match pending {
                Ok(pending) => pending.changes,
                // Who staged what must be known to let such a key revert.
                Err(why) if own_only => return Err(Ok(why)),
                Err(_) => Vec::new(),
            };
            if own_only && staged_by_others(&dropped, &caller) {
                return Err(Err(others_refusal()));
            }
            let reverted = files::revert(&settings_file, &staging.store).map_err(Ok)?;
            if !reverted.is_empty() {
                checked.log_change(Action::Revert, &caller, &dropped);
            }
            Ok((reverted, checked.revision()))
        };
        match view.edits().run(DISK_WAIT, work).await {
            Ok(Ok((reverted, revision))) => {
                if !reverted.is_empty() {
                    tracing::info!("reverted the staged settings edit");
                }
                ok(&RevertAnswer {
                    reverted: texts(reverted),
                    revision,
                })
            }
            Ok(Err(Err(error))) => error.structured().into_response(),
            Ok(Err(Ok(reason))) => server_error(
                crate::http::error::ErrorCode::ConfigWriteError,
                &reason,
                reason.clone(),
            ),
            Err(why) => late("reverting the staged edit", &why),
        }
    })
}

/// The refusal's answer when `asked` is not the revision now,
/// read without the edit lock, or when it cannot be read in time; `None`
/// when it is current.
async fn stale_now(view: &Arc<crate::settings::view::View>, asked: &[String]) -> Option<Response> {
    let read = Arc::clone(view);
    let now = tokio::time::timeout(
        DISK_WAIT,
        tokio::task::spawn_blocking(move || read.revision()),
    )
    .await;
    match now {
        Ok(Ok(now)) => revision::check(Some(asked), &now)
            .err()
            .map(|error| error.structured().into_response()),
        Ok(Err(error)) => Some(late(
            "reverting the staged edit",
            &Late::Stopped(error.to_string()),
        )),
        Err(_) => Some(late("reverting the staged edit", &Late::TimedOut)),
    }
}

/// Whether any of `changes` was staged by someone other than `caller`
/// (by a named key's id; a change credited to no one counts as someone
/// else's), so `caller`, a key that reverts only its own changes, may not
/// revert.
fn staged_by_others(changes: &[Change], caller: &By) -> bool {
    changes.iter().any(|change| {
        !change
            .staged_by
            .as_ref()
            .is_some_and(|by| by.same_key(caller))
    })
}

/// 409 `config_staged_by_others`: nothing is reverted.
fn others_refusal() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::ConfigStagedByOthers,
        "Some staged changes were made by someone else: ask the owner to review or revert them.",
    )
}

use crate::http::error::ErrorItem;
use crate::settings::problem::Refused;
use crate::settings::stage::Asked;
use crate::settings::stage::DryRun;
use crate::settings::stage::Imported;
use crate::settings::stage::Place;
use crate::settings::stage::Refusal;
use crate::settings::stage::import_as;
use crate::settings::stage::review::Review;
use crate::settings::stage::secrets as keys_sent;
use crate::settings::stage::stage_as;
use crate::settings::view::Staging;
use crate::settings::view::View;
/// How long staging may take, waiting for another edit included: its
/// checks parse every chat template it changes.
pub(crate) const STAGE_WAIT: Duration = Duration::from_secs(60);

/// What a staging write did.
pub(crate) enum Outcome {
    /// The staged files written, and for an import what it left out or
    /// kept.
    Staged(Vec<PathBuf>, Option<Imported>),
    /// A dry run's rows.
    DryRun(DryRun),
}

/// A staging write done: what it did, the revision after it (unchanged by
/// a dry run) and, for a write that staged, what `after` made under the
/// same lock.
pub(crate) struct Done<T> {
    /// What it did.
    pub(crate) outcome: Outcome,
    /// The settings' revision after it.
    pub(crate) revision: String,
    /// What `after` made once the write staged; `None` for a dry run.
    pub(crate) after: Option<T>,
}

/// Why a staging write gave no [`Done`].
#[derive(Debug)]
pub(crate) enum Failed {
    /// Staging refused it.
    Refused(Refusal),
    /// A refusal before staging: the revision, or the body made.
    Api(ApiError),
    /// The work gave no answer in time.
    Late(Late),
    /// The Gateway runs without the staged files (tests of other routes).
    NotSetUp,
}

impl Failed {
    /// This refusal with each problem's pointer under `from` moved to the
    /// body as the route took it (`from` taken off); a problem elsewhere
    /// is about the request as a whole (`""`).
    #[must_use]
    pub(crate) fn repointed(self, from: &str) -> Self {
        self.repointed_by(&|pointer| match pointer.strip_prefix(from) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.to_owned(),
            _ => String::new(),
        })
    }

    /// This refusal with each problem's pointer replaced by what `moved`
    /// makes of it.
    #[must_use]
    pub(crate) fn repointed_by(mut self, moved: &dyn Fn(&str) -> String) -> Self {
        if let Self::Refused(Refusal::Rejected(refused) | Refusal::SetByEnvironment(refused)) =
            &mut self
        {
            for item in &mut refused.errors {
                item.pointer = moved(&item.pointer);
            }
        }
        if let Self::Refused(Refusal::KeysNotAllowed(pointers)) = &mut self {
            for pointer in pointers {
                *pointer = moved(pointer);
            }
        }
        self
    }

    /// The answer for this failure; a 4xx lists its problems.
    pub(crate) fn into_response(self) -> Response {
        match self {
            Self::Refused(refusal) => refused(refusal),
            Self::Api(error) => error.structured().into_response(),
            Self::Late(why) => late("staging the settings edit", &why),
            Self::NotSetUp => not_set_up(),
        }
    }
}

/// The answer for `refusal`; a 4xx lists its problems.
fn refused(refusal: Refusal) -> Response {
    use crate::http::error::ErrorCode;
    let unprocessable = |code: ErrorCode, refused: Refused| {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorType::InvalidRequest,
            code,
            refused.message,
        )
        .with_errors(refused.errors)
        .into_response()
    };
    match refusal {
        Refusal::Malformed(message) => ApiError::malformed(message).structured().into_response(),
        Refusal::Rejected(refused) => unprocessable(ErrorCode::ConfigWriteRejected, refused),
        Refusal::SetByEnvironment(refused) => unprocessable(ErrorCode::SetByEnvironment, refused),
        Refusal::Unreadable(reason) => server_error(
            ErrorCode::ConfigReadError,
            &format!("the settings file cannot be read for staging: {reason}"),
            "the settings file cannot be read; the Gateway's log says why",
        ),
        Refusal::Late => late("staging the settings edit", &Late::TimedOut),
        Refusal::KeysNotAllowed(pointers) => {
            let items = pointers
                .into_iter()
                .map(|pointer| {
                    let message = crate::http::error::KEYS_NOT_ALLOWED.to_owned();
                    ErrorItem::new(pointer, message, Some(keys_sent::HINT))
                })
                .collect();
            ApiError::keys_not_allowed()
                .with_errors(items)
                .into_response()
        }
        Refusal::NotWritten(reason) => server_error(
            ErrorCode::ConfigWriteError,
            &reason,
            format!("the staged edit could not be saved: {reason}"),
        ),
        Refusal::SignInRequired => ApiError::tunnel_owner_only().structured().into_response(),
    }
}

/// Runs a staging write asked as `asked` by `caller`: under the edit lock
/// (nothing changes between the check and the write), notices a hand
/// edit, checks the revision, makes the body with `make` from the
/// settings as they are then (a document as `PUT /admin/config` takes),
/// and stages it, or checks it only for a dry run. A write that staged is
/// logged, then `after` runs, still under the lock, with the
/// profile running.
pub(crate) async fn staging_write<S, T, M, A>(
    gate: &Arc<S>,
    (asked, caller): (Asked, By),
    make: M,
    after: A,
) -> Result<Done<T>, Failed>
where
    S: crate::settings::resources::ResourceState,
    T: Send + 'static,
    M: FnOnce(&View, &Staging) -> Result<Vec<u8>, ApiError> + Send + 'static,
    A: FnOnce(&View, &Staging, Option<&str>) -> T + Send + 'static,
{
    let view = Arc::clone(gate.view());
    let Some(staging) = view.staging().cloned() else {
        return Err(Failed::NotSetUp);
    };
    let settings_file = view.settings_file().to_path_buf();
    // Past this, the work gives up before writing (S-2.7: a request that
    // timed out stages nothing).
    let deadline = Instant::now() + STAGE_WAIT;
    let checked = Arc::clone(&view);
    let running_profile = gate.profiles().running().map(str::to_owned);
    let Asked {
        dry_run: trying,
        import,
        revision: asked,
    } = asked;
    let ran = view
        .edits()
        .run(STAGE_WAIT, move || {
            checked.notice_hand_edits();
            let now = checked.revision();
            revision::check(asked.as_deref(), &now).map_err(Failed::Api)?;
            let body = make(&checked, &staging).map_err(Failed::Api)?;
            let var = |name: &str| std::env::var(name).ok();
            let var_os = |name: &str| std::env::var_os(name);
            let place = Place {
                settings_file: &settings_file,
                store: &staging.store,
                places: &staging.places,
                var: &var,
                var_os: &var_os,
                deadline: Some(deadline),
            };
            if trying {
                // Nothing is written: the revision stays `now`.
                let running = staging.live.get();
                let entries = checked.report().settings(&var_os);
                let review = Review {
                    settings_file: &settings_file,
                    store: &staging.store,
                    state_file: &staging.state_file,
                    running: running.written.table(),
                    settings: &entries,
                    running_profile: running_profile.as_deref(),
                };
                let run = dry_run::dry_run_as(&place, &body, (&caller, import), &review)
                    .map_err(Failed::Refused)?;
                return Ok(Done {
                    outcome: Outcome::DryRun(run),
                    revision: now,
                    after: None,
                });
            }
            let staged = if import {
                import_as(&place, &body, &caller)
                    .map(|(files, imported)| Outcome::Staged(files, Some(imported)))
            } else {
                stage_as(&place, &body, &caller).map(|files| Outcome::Staged(files, None))
            };
            let outcome = staged.map_err(Failed::Refused)?;
            // The change set as it now stands.
            let rows = review::pending_now(&checked, &staging, running_profile.as_deref(), &|| {});
            let rows = rows.map_or_default(|pending| pending.changes);
            checked.log_change(Action::Stage, &caller, &rows);
            let answered = after(&checked, &staging, running_profile.as_deref());
            Ok(Done {
                outcome,
                revision: checked.revision(),
                after: Some(answered),
            })
        })
        .await;
    ran.map_err(Failed::Late)?
}

#[cfg(test)]
mod revert_tests {
    use serde_json::json;

    use super::{By, Change, staged_by_others};
    use crate::http::key::KeyName;
    use crate::http::registry::Credential;
    use crate::settings::stage::review::Kind;
    use crate::settings::view::entries::Applies;
    use gateway_secrets::KeyId;
    use gateway_secrets::Scope;

    fn named(id: &[u8; 16], name: &str) -> By {
        let mut extensions = axum::http::Extensions::new();
        extensions.insert(Credential::NamedKey(
            KeyId::parse(std::str::from_utf8(id).unwrap()).unwrap(),
            Scope::Stage,
        ));
        extensions.insert(KeyName(name.to_owned()));
        By::of(&extensions)
    }

    fn by(staged_by: Option<By>) -> Change {
        let mut change = Change::new(
            "local.max_queue",
            (json!(1), json!(2)),
            Applies::Apply,
            false,
        );
        change.staged_by = staged_by;
        change
    }

    #[test]
    fn e3_6_a_stage_key_reverts_only_when_every_change_is_its_own() {
        let agent = named(b"0123456789abcdef", "agent");
        // The same key under another name is still the same key.
        let renamed = named(b"0123456789abcdef", "renamed");
        let other = named(b"fedcba9876543210", "agent");
        assert!(!staged_by_others(&[], &agent));
        assert!(!staged_by_others(
            &[by(Some(renamed.clone())), by(Some(agent.clone()))],
            &agent
        ));
        for someone in [
            Some(other),
            Some(By::kind(Kind::Page)),
            Some(By::kind(Kind::GatewayKey)),
            None,
        ] {
            let changes = [by(Some(agent.clone())), by(someone.clone())];
            assert!(staged_by_others(&changes, &agent), "{someone:?}");
        }
    }
}
