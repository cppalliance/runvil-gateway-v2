//! The routes the progress area signs up: `GET /admin/status` and
//! the event stream `GET /admin/progress`. `/admin/status` has the
//! contract's minimum and the fields of S-10.24, with `?model=` for one
//! local model's entry; its body is built in [`super::status`].

use crate::chat::online::not_local;
use crate::http::AppState;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::Credential;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::llama::models::ModelKind;
use crate::progress::status::Status;
use crate::progress::status::build;
use crate::progress::status::entry;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_platform::HEARTBEAT;
use gateway_secrets::Scope;
use gateway_secrets::query_value;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Serialize;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STATUS: Route = Route {
    method: "GET",
    pattern: "/admin/status",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: status,
    lists_problems: false,
    doc: Operation {
        id: "get_status",
        description: "Reports the running profile, what the Gateway is busy with now, the models that can answer, the models still loading, which model routes can answer, live transcription's state, the Gateway's version, the running profile's model list, how many model servers run, the loading limits in effect, and an entry for each local model (its state, error, requests in progress, idle seconds, restarts, load bytes and context). \
            With `model`, it answers that local model's entry alone, whatever its state (404 model_not_found; 400 model_not_local for an online model). \
            It changes nothing. \
            To be told of each change as it happens rather than asking again, use stream_progress instead.",
        tag: Tag::Status,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "A local model's name, as list_library gives it: the answer is that model's entry alone.",
            required: false,
            schema: schema::<String>,
            example: "Qwen/Qwen3-8B-GGUF:Q4_K_M",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The Gateway's status now; with `model`, that local model's entry.",
            content: Content::Json {
                schema: schema::<Status>,
                example: include_str!("examples/get_status.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PROGRESS: Route = Route {
    method: "GET",
    pattern: "/admin/progress",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: progress,
    lists_problems: false,
    doc: Operation {
        id: "stream_progress",
        description: "Opens a stream of server-sent events, each a progress summary (`busy` and `text`): one at once, then one each time it changes, with a heartbeat comment after each quiet spell. \
            It changes nothing, and the stream never ends by itself; close it when done. \
            For one reading without a stream, use get_status instead.",
        tag: Tag::Status,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The event stream.",
            content: Content::Text {
                media: "text/event-stream",
                example: "data: {\"busy\":true,\"text\":\"Loading Qwen3-8B-Q4_K_M\"}\n\n",
            },
        }],
    },
};

/// `GET /admin/status`: the running profile, the progress summary and the
/// rest of S-10.24; with `?model=`, that local model's entry alone.
fn status(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    let given = query_value(parts.uri.query().unwrap_or_default(), "model");
    Box::pin(async move {
        let body = match given {
            None => serde_json::to_vec(&build(&gate, paths)),
            Some(model) => {
                if gate.chat.providers.has(&model) {
                    return not_local(&model, true).into_response();
                }
                match gate.loads.known(&model).await {
                    Ok(name) => serde_json::to_vec(&entry(&gate, &name, paths)),
                    Err(error) => return error.into_response(),
                }
            }
        };
        json(StatusCode::OK, body.unwrap_or_default())
    })
}

/// `GET /admin/progress`: the progress event stream. It has no
/// `Content-Length`: it never ends by itself.
fn progress(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let events = gate.progress.events(gate.stop.watch(), HEARTBEAT);
        let mut response = Response::new(Body::from_stream(events));
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        response
    })
}

/// The model routes' rows: path, name and the kind of model they need.
const MODEL_ROUTES: [(&str, &str, &str); 3] = [
    ("/v1/chat/completions", "Chat completions", "chat"),
    ("/v1/embeddings", "Embeddings", "embedding"),
    ("/v1/rerank", "Rerank", "classifier"),
];

/// One row of `endpoints`.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "EndpointRow")]
pub(crate) struct Row {
    /// The route.
    path: &'static str,
    /// Its name.
    name: &'static str,
    /// Whether it can answer now.
    ready: bool,
    /// Whether a model it needs is downloading or loading.
    provisioning: bool,
}

/// `endpoints`, with `listed` the kinds of the models
/// `GET /v1/models` lists now. A model route's row is `ready` while it
/// lists a model of its kind, and `provisioning` while a local model of
/// that kind is downloading or loading; a loading model's kind is its
/// entry's `kind` key, else `chat` (S-9.16's rules read the file only when
/// it loads). The live-transcription row follows the speech load.
pub(super) fn endpoints(
    library: &crate::library::Library,
    models: &crate::llama::models::Models,
    speech: &crate::speech::Speech,
    listed: &[String],
) -> Vec<Row> {
    let entries = library.local_models();
    let loading: Vec<&str> = models
        .loading_names()
        .iter()
        .map(|name| {
            let entry = entries.iter().find(|entry| entry.name == *name);
            ModelKind::of(entry.and_then(|entry| entry.kind.as_deref())).name()
        })
        .collect();
    let mut rows: Vec<Row> = MODEL_ROUTES
        .iter()
        .map(|&(path, name, kind)| Row {
            path,
            name,
            ready: listed.iter().any(|listed| listed == kind),
            provisioning: loading.contains(&kind),
        })
        .collect();
    rows.push(Row {
        path: "/v1/realtime",
        name: "Live transcription",
        ready: speech.ready(),
        provisioning: speech.loading(),
    });
    rows
}

use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::registry::operation::RequestBody;
use crate::progress::queue::Found;
use crate::progress::queue::Kind;
use crate::progress::queue::Place;
use serde::Deserialize;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static QUEUE_CANCEL: Route = Route {
    method: "POST",
    pattern: "/admin/queue/cancel",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: cancel,
    lists_problems: false,
    doc: Operation {
        id: "cancel_queue_active",
        description: "Cancels the running command that started last, the one `queue.active` in get_status names: a download as cancel_download does, or an apply that has not begun writing. \
            It takes no body. \
            It answers `cancelled` true when a command was cancelled, and false when there was none or it cannot be cancelled (a command past its last step, or the speech load). \
            To cancel one of the other commands, use cancel_queue_pending instead.",
        tag: Tag::Status,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Whether a command was cancelled.",
            content: Content::Json {
                schema: schema::<Cancelled>,
                example: include_str!("examples/cancel_queue.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static QUEUE_CANCEL_PENDING: Route = Route {
    method: "POST",
    pattern: "/admin/queue/cancel-pending",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: cancel_pending,
    lists_problems: false,
    doc: Operation {
        id: "cancel_queue_pending",
        description: "Cancels the command at place `index` (counting from 0) in `queue.pending` of get_status, as the list stands when this arrives: a job that ended since it was read moves the later ones up, so read the queue just before cancelling. \
            It answers `cancelled` true when a command was cancelled, and false when there was none at that place or it cannot be cancelled. \
            To cancel the active command, use cancel_queue_active instead.",
        tag: Tag::Status,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<PendingRequest>,
            example: include_str!("examples/cancel_queue_pending-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "Whether a command was cancelled.",
            content: Content::Json {
                schema: schema::<Cancelled>,
                example: include_str!("examples/cancel_queue_pending.json"),
            },
        }],
    },
};

/// The body of `POST /admin/queue/cancel-pending`, for the
/// OpenAPI document and [`index`].
#[derive(Deserialize, JsonSchema)]
#[schemars(description = "Which pending command to cancel (S-18.36).")]
struct PendingRequest {
    /// The place in `queue.pending`, counting from 0.
    index: u64,
}

/// The answer of both routes.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "QueueCancelled")]
struct Cancelled {
    /// True when a command was cancelled.
    cancelled: bool,
}

/// `index` in a `cancel-pending` body: a JSON object with a whole,
/// non-negative number.
fn index(bytes: &[u8]) -> Result<usize, ApiError> {
    let expected = || ApiError::malformed("expected {\"index\": <whole number>}");
    let body: PendingRequest = serde_json::from_slice(bytes).map_err(|_| expected())?;
    usize::try_from(body.index).map_err(|_| expected())
}

/// Cancels the command `found` names; whether one was cancelled.
async fn cancel_found(gate: &AppState, found: Option<Found>) -> bool {
    match found {
        Some(Found {
            kind: Kind::Download(id),
            ..
        }) => gate.downloads.cancel_running(id).await,
        // Exactly this apply, and only while it has not begun writing.
        Some(Found {
            kind: Kind::Apply,
            flag,
        }) => flag.cancel(),
        Some(Found {
            kind: Kind::SpeechLoad,
            ..
        })
        | None => false,
    }
}

/// The answer for `cancelled`.
fn answer(cancelled: bool) -> Response {
    json(
        StatusCode::OK,
        serde_json::to_vec(&Cancelled { cancelled }).unwrap_or_default(),
    )
}

/// `POST /admin/queue/cancel`: the active command.
fn cancel(gate: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let found = gate.progress.queue().at(Place::Active);
        answer(cancel_found(&gate, found).await)
    })
}

/// `POST /admin/queue/cancel-pending`: `pending[index]`.
fn cancel_pending(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, body) = request.into_parts();
    Box::pin(async move {
        let place = match read_json(&parts, body).await {
            Ok(bytes) => index(&bytes),
            Err(error) => Err(error),
        };
        match place {
            Ok(place) => {
                let found = gate.progress.queue().at(Place::Pending(place));
                answer(cancel_found(&gate, found).await)
            }
            Err(error) => error.into_response(),
        }
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests;
