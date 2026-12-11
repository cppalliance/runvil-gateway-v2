//! The log routes (S-21.2 to S-21.10): `GET /admin/logs/sources`,
//! `GET /admin/logs` and `GET /admin/logs/export`, for this computer only
//! and for the Settings page's sign-in cookie only (S-21.2), never the key
//! alone. The file work runs off the request threads within its time
//! limit: 10 seconds to list or read, 60 to export. Paths are shown as
//! they are (S-21.2); every line has keys hidden (S-21.8, S-21.28).

use crate::auth::query_value;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::log::sources as export;
use crate::log::sources as read;
use crate::log::sources::LogRead;
use crate::log::sources::Logs;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::http::header::CONTENT_DISPOSITION;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
use axum::http::header::PRAGMA;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
/// How many lines a read gives when `lines` is left out (S-21.6).
pub(crate) const DEFAULT_LINES: usize = 1000;

/// The most lines a read gives (S-21.6).
pub(crate) const MAX_LINES: usize = 2000;

/// The reason a read gives past its time limit.
pub(crate) const TOO_LONG: &str = "Reading the log took too long.";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SOURCES: Route = Route {
    method: "GET",
    pattern: "/admin/logs/sources",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: sources,
    lists_problems: false,
    doc: Operation {
        id: "list_log_sources",
        description: "Lists the logs that can be read: the 10 most recently changed model server logs, newest first, then the Gateway's own log and its earlier runs, with each one's id, path, size and whether it is being written now. \
            It only reads. \
            Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused. \
            To read one log, use read_log with its id.",
        tag: Tag::Logs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The logs, the one shown first and the log folder.",
            content: Content::Json {
                schema: schema::<crate::log::sources::Listed>,
                example: include_str!("examples/list_log_sources.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static READ: Route = Route {
    method: "GET",
    pattern: "/admin/logs",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: read_log,
    lists_problems: false,
    doc: Operation {
        id: "read_log",
        description: "Gives the end of one log, so you can see why a model failed to load: its last lines, or, sent back with the cursor of the last read, only the whole lines added since (following). \
            It only reads; keys in the lines are shown as `<redacted>`, colour codes are removed and a line longer than 32 KiB comes as several. \
            Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused. \
            To list the logs, use list_log_sources; to save them all, use export_logs.",
        tag: Tag::Logs,
        marks: Marks::READ,
        path: &[],
        query: &[
            Parameter {
                name: "source",
                description: "The log's id, as list_log_sources gives it; left out, the log list_log_sources names as its default.",
                required: false,
                schema: schema::<String>,
                example: "llama-server:0123456789abcdef",
            },
            Parameter {
                name: "cursor",
                description: "The cursor of the last read, to get only the lines added since; left out, the log's last lines.",
                required: false,
                schema: schema::<String>,
                example: "c1.5d2f8e0a4b1c9d7300000000000000000000000000000b8a6c6c616d612d7365727665723a33663961316332376230346436653835",
            },
            Parameter {
                name: "lines",
                description: "The most lines to give, a whole number from 1 to 2000; 1000 when left out.",
                required: false,
                schema: schema::<String>,
                example: "200",
            },
        ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The lines, or why there are none, and the cursor for the next read.",
            content: Content::Json {
                schema: schema::<LogRead>,
                example: include_str!("examples/read_log.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static EXPORT: Route = Route {
    method: "GET",
    pattern: "/admin/logs/export",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: export_logs,
    lists_problems: false,
    doc: Operation {
        id: "export_logs",
        description: "Gives every listed log packed in one ZIP file to save or send: the last 8 MiB of each at most, and 32 MiB for all together, with keys shown as `<redacted>`. \
            It only reads, and one export is built at a time. \
            Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused. \
            To look at one log here, use read_log instead.",
        tag: Tag::Logs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The ZIP file, to save with the name `Content-Disposition` gives.",
            content: Content::Text {
                media: "application/zip",
                example: "(the ZIP file's bytes)",
            },
        }],
    },
};

/// Runs `work` off the request threads within `limit` (after the test
/// delay); `None` past it or when it failed.
async fn off_thread<T: Send + 'static>(
    logs: &Arc<Logs>,
    limit: Duration,
    work: impl FnOnce(&Logs) -> T + Send + 'static,
) -> Option<T> {
    let logs = Arc::clone(logs);
    let job = tokio::task::spawn_blocking(move || {
        std::thread::sleep(logs.limits.delay);
        work(&logs)
    });
    tokio::time::timeout(limit, job).await.ok()?.ok()
}

/// `value` as JSON with status 200.
fn ok_json(value: &impl serde::Serialize) -> Response {
    json(
        StatusCode::OK,
        serde_json::to_vec(value).unwrap_or_default(),
    )
}

/// `GET /admin/logs/sources` (S-21.5).
fn sources(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let limit = gate.logs.limits.read;
        match off_thread(&gate.logs, limit, Logs::list).await {
            Some(listed) => ok_json(&listed),
            None => ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorType::Server,
                "blocking_task_failed",
                "Listing the logs failed or took too long.",
            )
            .into_response(),
        }
    })
}

/// `GET /admin/logs` (S-21.6, S-21.7, S-21.9).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn read_log(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let query = request.uri().query().unwrap_or_default().to_owned();
    Box::pin(async move {
        let wanted = match query_value(&query, "lines") {
            None => DEFAULT_LINES,
            // Digits only: Rust would also read a leading `+`.
            Some(text) => match text.parse::<usize>() {
                Ok(n)
                    if text.bytes().all(|b| b.is_ascii_digit()) && (1..=MAX_LINES).contains(&n) =>
                {
                    n
                }
                _ => {
                    return ApiError::malformed("lines must be a whole number from 1 to 2000.")
                        .with_param("lines")
                        .into_response();
                }
            },
        };
        let source = query_value(&query, "source");
        let cursor = query_value(&query, "cursor");
        let asked = source.clone();
        let limit = gate.logs.limits.read;
        let found = off_thread(&gate.logs, limit, move |logs| {
            read_one(logs, source.as_deref(), cursor.as_deref(), wanted)
        })
        .await;
        match found {
            Some(Some(read)) => ok_json(&read),
            Some(None) => ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "log_source_not_found",
                "Unknown log source.",
            )
            .into_response(),
            None => {
                let mut read = LogRead::unreadable(None, TOO_LONG, &gate.logs.secrets.values());
                read.source_id = asked;
                ok_json(&read)
            }
        }
    })
}

/// The read of `source` (the default when left out) with `cursor`;
/// `None` when no listed source has that id.
fn read_one(
    logs: &Logs,
    source: Option<&str>,
    cursor: Option<&str>,
    wanted: usize,
) -> Option<LogRead> {
    let listed = logs.list();
    let id = match source {
        Some(id) => id.to_owned(),
        None => match listed.default_source_id {
            Some(id) => id,
            None => return Some(LogRead::none_written()),
        },
    };
    let found = listed.sources.iter().find(|one| one.id == id)?;
    Some(read::read(
        found,
        (cursor, wanted),
        logs.tag,
        &logs.secrets.values(),
    ))
}

/// Lets the export go when dropped. The export's own work holds it, so an
/// export past its time limit still keeps another from starting until its
/// work has ended; a work that never runs drops it too.
struct Exporting(Arc<Logs>);

impl Drop for Exporting {
    fn drop(&mut self) {
        self.0.exporting.store(false, Ordering::Release);
    }
}

/// `GET /admin/logs/export` (S-21.10).
fn export_logs(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let logs = &gate.logs;
        if logs.exporting.swap(true, Ordering::AcqRel) {
            return ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorType::RateLimit,
                "log_export_running",
                "A log export is already running. Wait for it to finish and try again.",
            )
            .into_response();
        }
        let exporting = Exporting(Arc::clone(logs));
        let limit = logs.limits.export;
        let built = off_thread(logs, limit, move |logs| {
            let _exporting = exporting;
            export::build(&logs.list().sources, &logs.limits, &logs.secrets.values())
        })
        .await;
        match built {
            Some(Ok(bytes)) => zip_answer(bytes),
            Some(Err(reason)) => failed(&reason),
            None => failed("it failed or took too long"),
        }
    })
}

/// 500 `log_export_failed`, the reason logged (keys hidden there too).
fn failed(reason: &str) -> Response {
    tracing::warn!("the log export could not be built: {reason}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        "log_export_failed",
        "The log export could not be built.",
    )
    .into_response()
}

/// The export's answer, with S-21.10's headers.
fn zip_answer(bytes: Vec<u8>) -> Response {
    let length = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{}\"",
        export::file_name(time::OffsetDateTime::now_utc())
    )) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("no-store, no-cache, must-revalidate, private"),
    );
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
    response
}

use crate::http::registry::Params;
use crate::http::registry::operation::piece;
use crate::log::mask::hide_values;
use crate::log::monitor::Entry;
use crate::log::monitor::Full;
use crate::log::monitor::Monitor;
use crate::log::monitor::now_seconds;
use schemars::JsonSchema;
use serde::Serialize;
/// How long reading the monitor may take.
const MONITOR_READ_LIMIT: Duration = Duration::from_secs(10);

/// The slots, running requests, waiting requests and free slots of the
/// loaded local models (S-21.21, decision 574).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Queue {
    /// Their request slots.
    pub(crate) capacity: u32,
    /// Their running requests.
    pub(crate) active: u32,
    /// Their waiting requests (none until waiting lines exist, S-8.12).
    pub(crate) queued: u32,
    /// Their free slots.
    pub(crate) free: u32,
}

/// `GET /admin/requests`'s answer (S-21.21).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct Listed {
    /// `generating` while any row runs, else `ready` with a local model
    /// loaded, else `idle`.
    pub(crate) status: String,
    /// Now, in seconds since 1970.
    pub(crate) server_time: f64,
    /// The first loaded local model, or null.
    pub(crate) active_model: Option<String>,
    /// Its context, or null.
    pub(crate) context_length: Option<u32>,
    /// How many rows are running.
    pub(crate) active_requests: u32,
    /// The loaded local models' slots, or null when none is loaded.
    pub(crate) queue: Option<Queue>,
    /// `[server] request_monitor`.
    pub(crate) enabled: bool,
    /// The rows, newest first, without their full prompt and reply.
    pub(crate) entries: Vec<Entry>,
}

/// `DELETE /admin/requests`'s answer (S-21.23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Cleared {
    /// Always true.
    pub(crate) cleared: bool,
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MONITOR_LIST: Route = Route {
    method: "GET",
    pattern: "/admin/requests",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: list,
    lists_problems: false,
    doc: Operation {
        id: "list_requests",
        description: concat!(
            "Lists the recent chats the Gateway recorded, newest first, with the start of each prompt and reply, tokens and speed, and what the local models are doing now. \
            It only reads; keys are shown as `<redacted>`. Recent chats are kept in memory only. ",
            "Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused.",
            " To see one chat whole, use read_request; to empty the list, use clear_requests."
        ),
        tag: Tag::Logs,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What the local models are doing and the recorded chats.",
            content: Content::Json {
                schema: schema::<Listed>,
                example: include_str!("examples/list_requests.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MONITOR_ONE: Route = Route {
    method: "GET",
    pattern: "/admin/requests/{id}",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: one,
    lists_problems: false,
    doc: Operation {
        id: "read_request",
        description: concat!(
            "Gives one recorded chat whole: its prompt as text, the reply as gathered (at most 12,000 characters), tokens and speed. \
            It only reads; keys are shown as `<redacted>`. ",
            "Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused.",
            " To list the chats, use list_requests."
        ),
        tag: Tag::Logs,
        marks: Marks::READ,
        path: &[piece(
            "id",
            "The chat's id, as list_requests or a reply's X-Runvil-Monitor-Id header gives it.",
            "mon-0123456789abcdef0123456789abcdef",
        )],
        query: &[Parameter {
            name: "include_prompt",
            description: "`false` to leave the prompt out; `true` when left out.",
            required: false,
            schema: schema::<String>,
            example: "false",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The chat, with its prompt and reply.",
            content: Content::Json {
                schema: schema::<Full>,
                example: include_str!("examples/read_request.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MONITOR_CLEAR: Route = Route {
    method: "DELETE",
    pattern: "/admin/requests",
    access: Access::ThisComputerCookieOnly,
    scope: Scope::Admin,
    handler: clear,
    lists_problems: false,
    doc: Operation {
        id: "clear_requests",
        description: concat!(
            "Empties the list of recorded chats: every finished chat is dropped and cannot be read again; chats still running stay and are recorded to their end. ",
            "Only the Settings page, opened in a browser from the tray, may call it: the key alone is refused.",
            " To look at the list first, use list_requests."
        ),
        tag: Tag::Logs,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The finished chats were dropped.",
            content: Content::Json {
                schema: schema::<Cleared>,
                example: "{\"cleared\": true}",
            },
        }],
    },
};

/// Runs `work` off the request threads within `READ_LIMIT`; `None`
/// past it or when it failed.
async fn monitor_off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let job = tokio::task::spawn_blocking(work);
    tokio::time::timeout(MONITOR_READ_LIMIT, job)
        .await
        .ok()?
        .ok()
}

/// `value` as JSON with status 200.
fn monitor_ok_json(value: &impl Serialize) -> Response {
    json(
        StatusCode::OK,
        serde_json::to_vec(value).unwrap_or_default(),
    )
}

/// The 500 for a read that failed or took too long.
fn too_long() -> Response {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        "blocking_task_failed",
        "Reading the request monitor failed or took too long.",
    )
    .into_response()
}

/// `GET /admin/requests` (S-21.21).
fn list(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let serving = gate.models.serving();
        let monitor = Arc::clone(&gate.monitor);
        match monitor_off_thread(move || listed(&monitor, &serving)).await {
            Some(listed) => monitor_ok_json(&listed),
            None => too_long(),
        }
    })
}

/// The monitor's list, with `serving` the ready local models, each with
/// its context and slots.
fn listed(monitor: &Monitor, serving: &[(String, Option<u32>, u32)]) -> Listed {
    let rows = monitor.entries();
    let count = |rows: &mut dyn Iterator<Item = &(Entry, Option<String>)>| {
        u32::try_from(rows.count()).unwrap_or(u32::MAX)
    };
    let running = || {
        rows.iter()
            .filter(|(entry, _)| entry.status == crate::log::monitor::Status::Running)
    };
    let active_requests = count(&mut running());
    let queue = (!serving.is_empty()).then(|| {
        let capacity = serving.iter().map(|(_, _, slots)| *slots).sum::<u32>();
        let active = count(&mut running().filter(|(_, local)| {
            local
                .as_ref()
                .is_some_and(|local| serving.iter().any(|(name, _, _)| name == local))
        }));
        Queue {
            capacity,
            active,
            queued: 0,
            free: capacity.saturating_sub(active),
        }
    });
    let status = if active_requests > 0 {
        "generating"
    } else if serving.is_empty() {
        "idle"
    } else {
        "ready"
    };
    let first = serving.first();
    Listed {
        status: status.to_owned(),
        server_time: now_seconds(),
        active_model: first.map(|(name, _, _)| name.clone()),
        context_length: first.and_then(|(_, context, _)| *context),
        active_requests,
        queue,
        enabled: monitor.enabled(),
        entries: rows.into_iter().map(|(entry, _)| entry).collect(),
    }
}

/// `GET /admin/requests/{id}` (S-21.22).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn one(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let id = request
        .extensions()
        .get::<Params>()
        .and_then(|params| params.get("id"))
        .unwrap_or_default()
        .to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    Box::pin(async move {
        let include_prompt = match query_value(&query, "include_prompt").as_deref() {
            None | Some("true") => true,
            Some("false") => false,
            Some(_) => {
                return ApiError::malformed("include_prompt must be true or false.")
                    .with_param("include_prompt")
                    .into_response();
            }
        };
        let monitor = Arc::clone(&gate.monitor);
        let found = monitor_off_thread(move || {
            let (entry, reply, prompt) = monitor.one(&id)?;
            let secrets = monitor.secrets.values();
            let prompt = prompt
                .filter(|_| include_prompt)
                .map(|prompt| hide_values(&prompt, &secrets));
            Some(Full {
                entry,
                reply,
                prompt,
            })
        })
        .await;
        match found {
            Some(Some(full)) => monitor_ok_json(&full),
            Some(None) => ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "request_not_found",
                "Monitor entry not found",
            )
            .into_response(),
            None => too_long(),
        }
    })
}

/// `DELETE /admin/requests` (S-21.23).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the gate by value"
)]
fn clear(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    gate.monitor.clear();
    Box::pin(async move { monitor_ok_json(&Cleared { cleared: true }) })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests;
