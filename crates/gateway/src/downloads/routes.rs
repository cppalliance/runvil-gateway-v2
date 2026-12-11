//! The routes the download manager signs up: `POST /admin/downloads`
//! (S-18.15), `GET /admin/downloads` (S-18.16) and
//! `DELETE /admin/downloads/{id}` (S-18.17), for this computer only
//! (S-3.4), with the key or the sign-in cookie (S-3.6). Programs holding
//! the key see no paths (S-3.9, S-3.10).

use crate::download::pick::parse_source;
use crate::downloads::Asked;
use crate::downloads::Row;
use crate::hf::TOKEN_PARAMETER;
use crate::hf::Whose;
use crate::http::Gate;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json as answer;
use crate::http::registry::Access;
use crate::http::registry::Credential;
use crate::http::registry::Params;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::piece;
use crate::http::registry::operation::schema;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
/// The words for one download's path (E-2.2).
const ID_PATH: &[Parameter] = &[piece(
    "id",
    "The download's `id`, as list_downloads gives it.",
    "1",
)];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static START: Route = Route {
    method: "POST",
    pattern: "/admin/downloads",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: start_download,
    lists_problems: false,
    doc: Operation {
        id: "start_download",
        description: "Starts downloading a model from Hugging Face into the models folder, named as `owner/repo:QUANT` in `source`. \
            It answers 202 with the new download, or 200 with the download already running for the same `source`; the files arrive in the background. \
            A Hugging Face token for gated models may be sent in the `X-Runvil-HF-Token` header. \
            To follow it, use list_downloads; to stop it, use cancel_download.",
        tag: Tag::Downloads,
        marks: Marks::AT_ONCE,
        path: &[],
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: Some(RequestBody {
            schema: schema::<DownloadRequest>,
            example: include_str!("examples/start_download-request.json"),
        }),
        answers: &[
            Answer {
                status: 200,
                description: "The download already running for this `source`.",
                content: Content::Json {
                    schema: schema::<Row>,
                    example: include_str!("examples/start_download.json"),
                },
            },
            Answer {
                status: 202,
                description: "The new download.",
                content: Content::Json {
                    schema: schema::<Row>,
                    example: include_str!("examples/start_download.json"),
                },
            },
        ],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LIST: Route = Route {
    method: "GET",
    pattern: "/admin/downloads",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: list_downloads,
    lists_problems: false,
    doc: Operation {
        id: "list_downloads",
        description: "Lists the running downloads and the 50 newest finished ones since the Gateway started, then a row for each model load fetching files, each with its progress. \
            It changes nothing. \
            Folders are shown only to the Settings page signed in with its cookie. \
            To start a download, use start_download instead.",
        tag: Tag::Downloads,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every download.",
            content: Content::Json {
                schema: schema::<DownloadList>,
                example: include_str!("examples/list_downloads.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CANCEL: Route = Route {
    method: "DELETE",
    pattern: "/admin/downloads/{id}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: cancel_download,
    lists_problems: false,
    doc: Operation {
        id: "cancel_download",
        description: "Cancels the download with this `id`, as list_downloads gives it, at once; it ends `cancelled` and adds no model. \
            Its unfinished files stay, so a later start_download of the same `source` picks up where it stopped. \
            A download that has already ended is left as it is with the same answer; an `id` the Gateway does not know gets 404 `download_not_found`. \
            To remove a finished model's files, use remove_model_files instead.",
        tag: Tag::Downloads,
        marks: Marks::DESTRUCTIVE,
        path: ID_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The download was cancelled.",
            content: Content::Json {
                schema: schema::<Cancelled>,
                example: include_str!("examples/cancel_download.json"),
            },
        }],
    },
};

/// A download body (S-18.15), for the OpenAPI document only: [`parse`]
/// reads the body itself, so its refusals keep the spec's words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "A download to start (S-18.15).")]
pub(super) struct DownloadRequest {
    /// The version to download: `owner/repo:QUANT`.
    pub(super) source: String,
    /// Whether to fetch the vision projector too; left out or null, it is
    /// fetched when the version has one.
    pub(super) mmproj: Option<bool>,
    /// The folder to download into; left out, null or empty, the models
    /// folder (choosing another folder is not available yet).
    pub(super) target_dir: Option<String>,
}

/// `GET /admin/downloads`'s body (S-18.16).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "DownloadList")]
pub(super) struct DownloadList {
    /// Every download, in the order they were created.
    downloads: Vec<Row>,
}

/// `DELETE /admin/downloads/{id}`'s body (S-18.17).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "CancelledDownload")]
pub(super) struct Cancelled {
    /// Always true.
    cancelled: bool,
    /// The download's number.
    id: u64,
}
/// A download body's fields (S-18.15), before `source` is read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sent {
    /// `source`, as sent.
    pub(super) source: String,
    /// `mmproj`.
    pub(super) mmproj: Option<bool>,
    /// `target_dir`, as sent (checked after S-18.21).
    pub(super) target_dir: Option<Value>,
}

/// Reads a download body (S-18.15): a JSON object with `source` as text;
/// `mmproj` `true`, `false` or null. Other fields are ignored.
pub(super) fn parse(bytes: &[u8]) -> Result<Sent, ApiError> {
    let expected = |detail: &str| {
        ApiError::malformed(format!(
            "expected {{\"source\": \"org/repo:QUANT\"}}: {detail}"
        ))
    };
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| expected(&error.to_string()))?;
    let Value::Object(mut object) = value else {
        return Err(expected("the body is not a JSON object"));
    };
    let source = match object.remove("source") {
        Some(Value::String(source)) => source,
        Some(_) => return Err(expected("`source` is not a string")),
        None => return Err(expected("`source` is missing")),
    };
    let mmproj = match object.remove("mmproj") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(mmproj)) => Some(mmproj),
        Some(_) => return Err(ApiError::malformed("`mmproj` must be true, false or null")),
    };
    Ok(Sent {
        source,
        mmproj,
        target_dir: object.remove("target_dir"),
    })
}

/// `path` with `.` and `..` worked out from its text, in lower case on
/// Windows, where letter case does not tell folders apart.
fn compared(path: &Path) -> String {
    let mut worked: PathBuf = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                worked.pop();
            }
            other => worked.push(other),
        }
    }
    let text = worked.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// A 400 `invalid_folder` with `message` (S-18.22).
fn invalid_folder(message: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "invalid_folder",
        message,
    )
}

/// S-18.22's check of `target_dir`: not sent, null or only spaces means
/// the models folder `models_dir`, and so does the models folder itself
/// however it is written (step 8); a path that is not absolute gets step
/// 3's refusal. Choosing another folder is not built yet (S-18.22 to
/// S-18.25 are on the later list), so it is refused before anything is
/// created, written or fetched (OVERNIGHT-DECISIONS.md entry 37, for the
/// owner to decide).
pub(super) fn folder(target_dir: Option<&Value>, models_dir: &Path) -> Result<(), ApiError> {
    let text = match target_dir {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::String(text)) => text.trim(),
        Some(_) => return Err(ApiError::malformed("`target_dir` must be text")),
    };
    if text.is_empty() {
        return Ok(());
    }
    let chosen = Path::new(text);
    if !chosen.is_absolute() {
        return Err(invalid_folder(
            "The download folder must be an absolute path.",
        ));
    }
    let models = std::path::absolute(models_dir).unwrap_or_else(|_| models_dir.to_path_buf());
    if compared(chosen) == compared(&models) {
        return Ok(());
    }
    Err(invalid_folder(
        "Choosing a download folder is not available yet: leave out `target_dir` to download into the models folder.",
    ))
}

/// `value` as a JSON answer with `status`.
fn send(status: StatusCode, value: &impl serde::Serialize) -> Response {
    answer(status, serde_json::to_vec(value).unwrap_or_default())
}

/// `POST /admin/downloads` (S-18.15): 202 with a new job, 200 with the
/// running job of the same `source`.
fn start_download(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, body) = request.into_parts();
    let credential = parts.extensions.get::<Credential>().copied();
    let paths = credential == Some(Credential::Cookie);
    // The token header first (S-18.13).
    let whose = Whose::of(&parts.headers, credential.as_ref());
    Box::pin(async move {
        let started = async {
            let whose = whose?;
            let sent = parse(&read_json(&parts, body).await?)?;
            let parsed = parse_source(&sent.source).map_err(ApiError::malformed)?;
            gate.downloads.start(Asked {
                source: sent.source,
                parsed,
                mmproj: sent.mmproj,
                target_dir: folder(sent.target_dir.as_ref(), gate.downloads.models_dir()),
                token: whose.token(&gate.hf.own_token()),
                advice: whose.advice(),
            })
        };
        match started.await {
            Ok((job, new)) => {
                let status = if new {
                    StatusCode::ACCEPTED
                } else {
                    StatusCode::OK
                };
                send(status, &gate.downloads.row(&job, paths))
            }
            Err(error) => error.into_response(),
        }
    })
}

/// `GET /admin/downloads` (S-18.16).
fn list_downloads(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    Box::pin(async move {
        let rows = gate.downloads.rows(paths);
        send(StatusCode::OK, &DownloadList { downloads: rows })
    })
}

/// The job number `id` names: digits only.
pub(super) fn job_id(id: &str) -> Option<u64> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

/// `DELETE /admin/downloads/{id}` (S-18.17).
fn cancel_download(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let id = parts
        .extensions
        .get::<Params>()
        .and_then(|params| params.get("id"))
        .unwrap_or_default()
        .to_owned();
    Box::pin(async move {
        let cancelled = match job_id(&id) {
            Some(number) => gate.downloads.cancel(number).await.map(|()| number),
            None => None,
        };
        match cancelled {
            Some(number) => send(
                StatusCode::OK,
                &Cancelled {
                    cancelled: true,
                    id: number,
                },
            ),
            None => ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "download_not_found",
                format!("no download {id}"),
            )
            .into_response(),
        }
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;
