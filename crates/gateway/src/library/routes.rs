//! The routes the library area signs up: `GET /admin/library`,
//! `GET /admin/model-info?model=` and `GET /admin/orphans`,
//! for this computer only, with the key or the
//! sign-in cookie; model details for a Hugging Face repo that is no
//! local model ask Hugging Face (`super::repo`, S-9.18); and
//! `GET /admin/model-chat-template?model=`, for any computer with
//! either. Only the sign-in cookie sees paths.

use crate::hf::TOKEN_PARAMETER;
use crate::http::AppState;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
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
use crate::library::Details;
use crate::library::Row;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_secrets::Scope;
use gateway_secrets::query_value;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LIBRARY: Route = Route {
    method: "GET",
    pattern: "/admin/library",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: library,
    lists_problems: false,
    doc: Operation {
        id: "list_library",
        description: "Lists every model on this computer that the Gateway knows, read from the disk now: models named in the settings, downloads, GGUF files put into the models folder by hand (named by their path; removable like downloads), the models in the Hugging Face cache and in the default cache when another is set, and the models of LM Studio, Ollama (named ollama/<repo>:<tag>) and Hermes (named by their path), and the models in scan folders ([local] scan_dirs and --scan-dir, named by their path), these last only read and never removed, and whether each is loaded. Helper models other features download are left out. \
            It changes nothing. \
            File names and folders are shown only to the Settings page signed in with its cookie. \
            For one model's details, use get_model_info; for the models that can answer now, use list_models instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Every local model.",
            content: Content::Json {
                schema: schema::<Listed>,
                example: include_str!("examples/list_library.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODEL_INFO: Route = Route {
    method: "GET",
    pattern: "/admin/model-info",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: model_info,
    lists_problems: false,
    doc: Operation {
        id: "get_model_info",
        description: "Gives one local model's details: what it can do, its quantization, its native context, its size and the settings it would load with now. \
            For a Hugging Face repo that is not on this computer (owner/repo or owner/repo:QUANT), it asks Hugging Face, without downloading anything, whether the repo has GGUF files, a vision part and an embedding model; what Hugging Face cannot answer reads as false, and the local fields are null. \
            It changes nothing on this computer. \
            Any other name the Gateway does not know gets 404 `model_not_found`. \
            To list every local model, use list_library instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "The model's name, as list_library gives it, or a Hugging Face repo.",
            required: true,
            schema: schema::<String>,
            example: "Qwen/Qwen3-8B-GGUF:Q4_K_M",
        }],
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The model's details.",
            content: Content::Json {
                schema: schema::<Details>,
                example: include_str!("examples/get_model_info.json"),
            },
        }],
    },
};

/// `GET /admin/library`'s body.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "LibraryList")]
pub(crate) struct Listed {
    models: Vec<Row>,
}

/// `GET /admin/library`: every local model, read from the disk now.
fn library(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    Box::pin(async move {
        match Arc::clone(&gate.library).rows(paths).await {
            Ok(models) => json(
                StatusCode::OK,
                serde_json::to_vec(&Listed { models }).unwrap_or_default(),
            ),
            Err(reason) => failed(&format!("listing models failed: {reason}")),
        }
    })
}

/// `GET /admin/model-info?model=`: one local model's details, or
/// what Hugging Face says about a repo that is no local model.
fn model_info(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let credential = parts.extensions.get::<Credential>().copied();
    let given = query_value(parts.uri.query().unwrap_or_default(), "model")
        .filter(|model| !model.is_empty());
    Box::pin(async move {
        let Some(given) = given else {
            return ApiError::malformed("`model` is required").into_response();
        };
        // An online model, by its name or an alias of it.
        let alias = gate.library.alias_model(&given);
        let online = |name: &str| gate.chat.providers.has(name);
        if online(&given) || alias.as_deref().is_some_and(online) {
            return crate::chat::online::not_local(&given, false).into_response();
        }
        // An alias whose model matches nothing names that model;
        // it is never asked of Hugging Face.
        let repo = alias
            .is_none()
            .then(|| crate::library::shape(&given))
            .flatten();
        let missing = alias.map_or_else(
            || given.clone(),
            |model| crate::library::hide::public_name(&model),
        );
        match Arc::clone(&gate.library).details(given.clone()).await {
            Ok(Some(details)) => json(
                StatusCode::OK,
                serde_json::to_vec(&details).unwrap_or_default(),
            ),
            Err(reason) => failed(&format!("reading the model's details failed: {reason}")),
            // Only once no local model matched.
            Ok(None) if let Some(repo) = repo => {
                // S-17.5's token; a bad header is 400 before anything is
                // sent.
                let token = match gate.hf.token(&parts.headers, credential.as_ref()) {
                    Ok(token) => token,
                    Err(error) => return error.into_response(),
                };
                let facts = gate
                    .hf
                    .ask_about(token.as_deref(), &repo.org, &repo.repo)
                    .await;
                let details = Details::of_repo(given, repo.quant, facts);
                json(
                    StatusCode::OK,
                    serde_json::to_vec(&details).unwrap_or_default(),
                )
            }
            Ok(None) => ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::ModelNotFound,
                format!("The model `{missing}` does not exist."),
            )
            .into_response(),
        }
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODEL_CHAT_TEMPLATE: Route = Route {
    method: "GET",
    pattern: "/admin/model-chat-template",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: model_chat_template,
    lists_problems: false,
    doc: Operation {
        id: "get_model_chat_template",
        description: "Gives the chat template stored in a local model's file, read without loading it: the same template its model server reports once loaded. \
            It is null when the file is not on this computer, holds no template, the template is over 512 KiB, or the name is no local model. \
            It changes nothing. \
            For the model's other details, use get_model_info instead.",
        tag: Tag::ModelList,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "The model's name, alias or the public name list_models shows.",
            required: true,
            schema: schema::<String>,
            example: "Qwen/Qwen3-8B-GGUF:Q4_K_M",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The model's built-in chat template, or null.",
            content: Content::Json {
                schema: schema::<ChatTemplate>,
                example: include_str!("examples/get_model_chat_template.json"),
            },
        }],
    },
};

/// `GET /admin/model-chat-template`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ModelChatTemplate")]
pub(in crate::library) struct ChatTemplate {
    /// The name as given.
    model: String,
    /// The template stored in the model's file, or `null`.
    chat_template: Option<String>,
}

/// `GET /admin/model-chat-template?model=`: a local model's built-in chat
/// template, from any computer with the key or the cookie.
fn model_chat_template(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let given = query_value(parts.uri.query().unwrap_or_default(), "model")
        .filter(|model| !model.is_empty());
    Box::pin(async move {
        let Some(given) = given else {
            return ApiError::malformed("`model` is required").into_response();
        };
        // An online model, by its name or an alias of it.
        let alias = gate.library.alias_model(&given);
        let online = |name: &str| gate.chat.providers.has(name);
        if online(&given) || alias.as_deref().is_some_and(online) {
            return crate::chat::online::not_local(&given, false).into_response();
        }
        match Arc::clone(&gate.library).chat_template(&given).await {
            Ok(chat_template) => json(
                StatusCode::OK,
                serde_json::to_vec(&ChatTemplate {
                    model: given,
                    chat_template,
                })
                .unwrap_or_default(),
            ),
            Err(reason) => failed(&format!(
                "reading the model's chat template failed: {reason}"
            )),
        }
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ORPHANS: Route = Route {
    method: "GET",
    pattern: "/admin/orphans",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: orphans,
    lists_problems: false,
    doc: Operation {
        id: "list_orphans",
        description: "Lists the unused companion files (shared parts of image and video models) a free-up-space screen would offer. \
            The Gateway lists no such models, so the list is always empty. \
            It changes nothing. \
            To free space taken by a local model, use remove_model_files instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The unused companion files: none.",
            content: Content::Json {
                schema: schema::<Orphans>,
                example: include_str!("examples/list_orphans.json"),
            },
        }],
    },
};

/// `GET /admin/orphans`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Orphans")]
pub(in crate::library) struct Orphans {
    /// The unused companion files: always empty.
    orphans: Vec<Map<String, Value>>,
    /// The bytes they take: always 0.
    total_bytes: u64,
}

/// `GET /admin/orphans`: companion files are the shared
/// parts of image and video models, which the Gateway does not list, so
/// the list is always empty and nothing is ever removed.
fn orphans(_gate: Arc<AppState>, _request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let body = Orphans {
            orphans: Vec::new(),
            total_bytes: 0,
        };
        json(
            StatusCode::OK,
            serde_json::to_vec(&body).unwrap_or_default(),
        )
    })
}

/// 500 `blocking_task_failed` with `message`: the disk work failed (C-11.2;
/// never an empty answer in its place).
fn failed(message: &str) -> Response {
    tracing::error!("{message}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        ErrorType::Server,
        crate::http::error::ErrorCode::BlockingTaskFailed,
        message,
    )
    .into_response()
}

use crate::http::error::json as answer;
use crate::library::browse::Listing;
use crate::library::browse::Refusal;
use gateway_platform::PathPolicy;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SUGGESTED: Route = Route {
    method: "GET",
    pattern: "/admin/folders/suggested",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: suggested,
    lists_problems: false,
    doc: Operation {
        id: "suggest_folders",
        description: "Suggests folders other apps keep models in, for choosing scan folders: LM Studio's folders, then Ollama's, each only when it holds a downloaded model. \
            It changes nothing and only reads folder names and Ollama's manifests. \
            Network paths, other apps' private folders and system or credential folders are never suggested. \
            To look inside a folder, use browse_folders instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The suggested folders, as the disk names them.",
            content: Content::Json {
                schema: schema::<Suggested>,
                example: include_str!("examples/suggest_folders.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static BROWSE: Route = Route {
    method: "GET",
    pattern: "/admin/folders",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: browse,
    lists_problems: false,
    doc: Operation {
        id: "browse_folders",
        description: "Lists a folder's subfolders, inside allowed places only (the home folder, this computer's fixed drives, the Hugging Face caches, scan folders and other apps' model folders), so a scan folder can be picked by browsing. \
            It changes nothing; links are judged by their stored targets before they are followed. \
            A network or device path, a mapped network drive and another app's private folder are refused with 403 `folder_not_browsable` before anything is looked at on the disk. \
            To get folders worth starting from, use suggest_folders instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[
            Parameter {
                name: "path",
                description: "The folder: empty for the home folder, `~` or `~/...` for it or inside it, `.` and `..` worked out from the text.",
                required: false,
                schema: schema::<String>,
                example: "~/models",
            },
            Parameter {
                name: "show_hidden",
                description: "Whether folders whose name starts with `.` are listed: true or 1, false or 0 (the default).",
                required: false,
                schema: schema::<bool>,
                example: "false",
            },
        ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The folder and its subfolders.",
            content: Content::Json {
                schema: schema::<Listing>,
                example: include_str!("examples/browse_folders.json"),
            },
        }],
    },
};

/// `GET /admin/folders/suggested`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct Suggested {
    /// The folders, as the disk names them.
    folders: Vec<String>,
}

/// A 403 `folder_not_browsable` with `message`.
fn not_browsable(message: String) -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorType::Authentication,
        crate::http::error::ErrorCode::FolderNotBrowsable,
        message,
    )
}

/// `refusal`'s answer.
pub(crate) fn browse_refused(refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::Network => not_browsable(
            "A network or device path can't be browsed: only folders on this computer's drives may be (Windows would contact the computer it names).".to_owned(),
        ),
        Refusal::Private(path) => not_browsable(PathPolicy::private_problem("path", &path)),
        Refusal::Missing(path) => ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::FolderNotFound,
            format!("Path does not exist: {path}"),
        ),
        Refusal::NotAllowed => not_browsable(
            "Path is not in the browseable allowlist. Add it as a scan folder first, or pick a folder under your home folder.".to_owned(),
        ),
        Refusal::Credential => not_browsable(
            "Credential or configuration directories are not browseable.".to_owned(),
        ),
        Refusal::System => not_browsable("System directories are not browseable.".to_owned()),
        Refusal::NotFolder(path) => ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::InvalidFolder,
            format!("Not a directory: {path}"),
        ),
        Refusal::Denied(path) => not_browsable(format!("Permission denied reading {path}")),
        Refusal::Unreadable(path) => ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            crate::http::error::ErrorCode::FolderReadError,
            format!("Could not read {path}"),
        ),
        Refusal::Task(reason) => ApiError::task_failed("reading the disk", &reason),
    }
}

/// `show_hidden` as given: `true` or `1`, `false` or `0`, any letter case;
/// false when not given; else 400 `malformed_request`.
pub(crate) fn show_hidden(given: Option<&str>) -> Result<bool, ApiError> {
    match given {
        None => Ok(false),
        Some(word) if word == "1" || word.eq_ignore_ascii_case("true") => Ok(true),
        Some(word) if word == "0" || word.eq_ignore_ascii_case("false") => Ok(false),
        Some(_) => Err(ApiError::malformed(
            "show_hidden must be true, false, 1 or 0",
        )),
    }
}

/// `GET /admin/folders/suggested`.
fn suggested(gate: Arc<AppState>, _request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match Arc::clone(&gate.library).suggested_folders().await {
            Ok(folders) => answer(
                StatusCode::OK,
                serde_json::to_vec(&Suggested {
                    folders: folders
                        .iter()
                        .map(|folder| folder.to_string_lossy().into_owned())
                        .collect(),
                })
                .unwrap_or_default(),
            ),
            Err(reason) => ApiError::task_failed("reading the disk", &reason).into_response(),
        }
    })
}

/// `GET /admin/folders?path=&show_hidden=`.
fn browse(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    Box::pin(async move {
        let listed = async {
            let hidden = show_hidden(query_value(&query, "show_hidden").as_deref())?;
            let path = query_value(&query, "path").unwrap_or_default();
            Arc::clone(&gate.library)
                .browse(path, hidden)
                .await
                .map_err(browse_refused)
        };
        match listed.await {
            Ok(listing) => answer(
                StatusCode::OK,
                serde_json::to_vec(&listing).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

use crate::http::body::read_json;
use crate::http::registry::Params;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::piece;
use crate::library::caches::Cleared;
use crate::library::caches::Entry;
use crate::library::caches::Sizes;
use crate::library::caches::measure::KEYS;
use serde::Deserialize;
/// The words for one cache's path.
const KEY_PATH: &[Parameter] = &[piece(
    "key",
    "Which Hugging Face cache: `hf_xet`, `hf_assets`, `hf_datasets` or `hf_hub`, as list_caches gives it.",
    "hf_hub",
)];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SIZES: Route = Route {
    method: "GET",
    pattern: "/admin/caches",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: sizes,
    lists_problems: false,
    doc: Operation {
        id: "list_caches",
        description: "Lists the caches on this computer with their sizes: other programs' caches, the Hugging Face caches and the Gateway's own folders, then the free space on the drive of the Gateway's folder. \
            It only reads: links and junctions are never followed, and network folders, other apps' private folders, the home folder and drive roots are never measured. \
            Sizes are kept a minute; a cache that took over 2 seconds to measure is answered with its last size while it is measured again, with `refreshing` true. \
            To see what is in one Hugging Face cache, use list_cache_entries instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "refresh",
            description: "Whether every cache is measured again now: 1, true, yes, on, t or y (any letter case); 0, false, no, off, f, n or left out keeps sizes measured in the last minute.",
            required: false,
            schema: schema::<String>,
            example: "1",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The caches, their sizes and the free space.",
            content: Content::Json {
                schema: schema::<Sizes>,
                example: include_str!("examples/list_caches.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ENTRIES: Route = Route {
    method: "GET",
    pattern: "/admin/caches/{key}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: entries,
    lists_problems: false,
    doc: Operation {
        id: "list_cache_entries",
        description: "Lists what is directly in one Hugging Face cache (`hf_xet`, `hf_assets`, `hf_datasets` or `hf_hub`), largest first, a folder's size being everything below it. \
            It only reads, and nothing in it can be deleted through the Gateway. \
            Links, junctions and other apps' private folders are left out; any other key gets 400 `malformed_request`. \
            To get every cache's size, use list_caches instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: KEY_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The entries, largest first, then by path.",
            content: Content::Json {
                schema: schema::<Breakdown>,
                example: include_str!("examples/list_cache_entries.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static CLEAR: Route = Route {
    method: "POST",
    pattern: "/admin/caches/clear",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: clear,
    lists_problems: false,
    doc: Operation {
        id: "clear_caches",
        description: "Empties the Gateway's own caches named in `keys`; this cannot be undone. \
            Only `gateway_runtime` (its working files) and `gateway_models` (the models folder, only when named) are ever emptied; \
            every other cache, the Hugging Face cache, other apps' folders, the logs, the settings and the llama.cpp install are never touched, and their result says why. \
            Files a loading or loaded model or a download uses, scan and remembered download folders, and files named by their path in the settings are kept, and links and junctions are removed as links, never followed. \
            New loads, and while the models folder is cleared new downloads, wait until it is done. \
            The answer ends with the cache sizes measured again; to see what a clear would remove first, use list_caches.",
        tag: Tag::OnComputer,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<ClearRequest>,
            example: include_str!("examples/clear_caches-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "What each cache named freed, and the sizes now.",
            content: Content::Json {
                schema: schema::<Cleared>,
                example: include_str!("examples/clear_caches.json"),
            },
        }],
    },
};

/// `POST /admin/caches/clear`'s body, for the OpenAPI document
/// only: the route reads the body itself, so its refusals keep the spec's
/// words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(inline)]
struct ClearRequest {
    /// The caches to empty, by key; a key named twice counts once.
    keys: Vec<String>,
}

/// The body `POST /admin/caches/clear` expects, for its 400s.
const CLEAR_SHAPE: &str = "{\"keys\": [\"<key>\", ...]}";

/// The keys `body` names, each once, in the order first named;
/// or the 400 `malformed_request` for a body that is not JSON, `keys` not a
/// list of text, empty or longer than the number of rows (as sent), or a
/// key not listed.
pub(crate) fn clear_keys(body: &[u8]) -> Result<Vec<String>, ApiError> {
    let expected = |detail: &str| ApiError::malformed(format!("expected {CLEAR_SHAPE}: {detail}"));
    let object = match serde_json::from_slice(body) {
        Ok(Value::Object(object)) => object,
        Ok(_) => return Err(expected("the body is not a JSON object")),
        Err(error) => return Err(expected(&error.to_string())),
    };
    let given: Vec<String> = match object.get("keys") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| expected("`keys` is not a list of text"))?,
        Some(_) => return Err(expected("`keys` is not a list of text")),
        None => return Err(expected("`keys` is missing")),
    };
    if given.is_empty() || given.len() > KEYS.len() {
        return Err(ApiError::malformed(format!(
            "`keys` must name 1 to {} caches",
            KEYS.len()
        )));
    }
    let mut keys: Vec<String> = Vec::new();
    for key in given {
        if !KEYS.contains(&key.as_str()) {
            return Err(ApiError::malformed(format!("Unknown cache key: '{key}'")));
        }
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// `POST /admin/caches/clear`: the keys checked, new loads (and,
/// for the models folder, new downloads) held back while the caches are
/// cleared, then the sizes measured again.
fn clear(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let bytes = match read_json(&parts, body).await {
            Ok(bytes) => bytes,
            Err(error) => return error.into_response(),
        };
        let keys = match clear_keys(&bytes) {
            Ok(keys) => keys,
            Err(error) => return error.into_response(),
        };
        let loads_held = gate.loads.held().await;
        let drops_saves = keys.iter().any(|key| key == "gateway_runtime");
        let downloads_held = keys
            .iter()
            .any(|key| key == "gateway_models")
            .then(|| gate.downloads.hold_clear());
        // The holds go with the disk work, so they last as long as it does,
        // also when the caller goes away meanwhile.
        let holds = (loads_held, downloads_held);
        let results = match Arc::clone(&gate.library).clear_caches(keys, holds).await {
            Ok(results) => results,
            Err(reason) => {
                return ApiError::task_failed("reading the disk", &reason).into_response();
            }
        };
        // The working files held the kept saved conversations.
        if drops_saves {
            gate.loads.drop_kept_save();
        }
        match Arc::clone(&gate.library).cache_sizes(true).await {
            Ok(sizes) => answer(
                StatusCode::OK,
                serde_json::to_vec(&Cleared::new(results, sizes)).unwrap_or_default(),
            ),
            Err(reason) => ApiError::task_failed("reading the disk", &reason).into_response(),
        }
    })
}

/// `GET /admin/caches/{key}`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(inline)]
struct Breakdown {
    /// Every entry directly in the cache's measured folders.
    entries: Vec<Entry>,
    /// Whether measuring ran out of time: then the list or some sizes are
    /// short.
    truncated: bool,
}

/// `refresh` as given: `1`, `true`, `yes`, `on`, `t` or `y`, any
/// letter case, is true; `0`, `false`, `no`, `off`, `f`, `n` or not given
/// is false; anything else is 400 `malformed_request`.
pub(crate) fn refresh(given: Option<&str>) -> Result<bool, ApiError> {
    let Some(word) = given else {
        return Ok(false);
    };
    let word = word.to_ascii_lowercase();
    if ["1", "true", "yes", "on", "t", "y"].contains(&word.as_str()) {
        Ok(true)
    } else if ["0", "false", "no", "off", "f", "n"].contains(&word.as_str()) {
        Ok(false)
    } else {
        Err(ApiError::malformed(
            "refresh must be one of 1, true, yes, on, t, y, 0, false, no, off, f or n",
        ))
    }
}

/// `GET /admin/caches`.
fn sizes(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    Box::pin(async move {
        let refresh = match refresh(query_value(&query, "refresh").as_deref()) {
            Ok(refresh) => refresh,
            Err(error) => return error.into_response(),
        };
        match Arc::clone(&gate.library).cache_sizes(refresh).await {
            Ok(sizes) => answer(
                StatusCode::OK,
                serde_json::to_vec(&sizes).unwrap_or_default(),
            ),
            Err(reason) => ApiError::task_failed("reading the disk", &reason).into_response(),
        }
    })
}

/// `GET /admin/caches/{key}`.
fn entries(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let key = parts
        .extensions
        .get::<Params>()
        .and_then(|params| params.get("key"))
        .unwrap_or_default()
        .to_owned();
    Box::pin(async move {
        match Arc::clone(&gate.library).cache_entries(key).await {
            Ok(Some((entries, truncated))) => answer(
                StatusCode::OK,
                serde_json::to_vec(&Breakdown { entries, truncated }).unwrap_or_default(),
            ),
            Ok(None) => ApiError::malformed("Only Hugging Face caches have a directory breakdown.")
                .into_response(),
            Err(reason) => ApiError::task_failed("reading the disk", &reason).into_response(),
        }
    })
}

use crate::library::hide::hide_paths;
use crate::library::remove::Failure;
use crate::library::remove::plain;
use gateway_hf::repo_part;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REMOVE: Route = Route {
    method: "POST",
    pattern: "/admin/library/remove",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: remove,
    lists_problems: false,
    doc: Operation {
        id: "remove_model_files",
        description: "Deletes a local model's files from the disk and forgets the model; this cannot be undone. \
            A loaded model is unloaded first, and a download or load of its repo in progress makes it refuse. \
            Only versions the Gateway downloaded and GGUF files put into its models folder by hand (with their projector when no other model uses it) are removed; \
            models in the Hugging Face cache, other apps' folders, scan folders or named by their path in the settings are refused with 409 `not_removable`. \
            A model named by its location may be given as its location code. \
            To learn how much it would free first, use preview_model_removal; to only free its memory, use unload_model instead.",
        tag: Tag::OnComputer,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<RemoveRequest>,
            example: include_str!("examples/remove_model_files-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model's files were deleted.",
            content: Content::Json {
                schema: schema::<Removed>,
                example: include_str!("examples/remove_model_files.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PREVIEW: Route = Route {
    method: "POST",
    pattern: "/admin/library/remove-preview",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: preview,
    lists_problems: false,
    doc: Operation {
        id: "preview_model_removal",
        description: "Says how many bytes removing a downloaded repo, or one version of it, would free on the disk. \
            It deletes nothing and changes nothing. \
            To delete the files, use remove_model_files instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<RemovePreviewRequest>,
            example: include_str!("examples/preview_model_removal-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "What removing it would free.",
            content: Content::Json {
                schema: schema::<Previewed>,
                example: include_str!("examples/preview_model_removal.json"),
            },
        }],
    },
};

/// `POST /admin/library/remove`'s body, for the OpenAPI document
/// only: the route reads the body itself, so its refusals keep the spec's
/// words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The model to remove (S-19.24).")]
pub(in crate::library) struct RemoveRequest {
    /// The model's name, as list_library gives it (a location code for a
    /// model named by its location, with the key).
    pub(in crate::library) model: String,
}

/// `POST /admin/library/remove`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "RemovedModel")]
pub(crate) struct Removed {
    /// The model removed, as the caller may see it.
    removed: String,
    /// The bytes freed on the disk.
    freed_bytes: u64,
}

/// `POST /admin/library/remove-preview`'s body, for the OpenAPI
/// document only, as [`RemoveRequest`].
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "What to preview the removal of (S-19.28).")]
pub(in crate::library) struct RemovePreviewRequest {
    /// The repo: `name` or `owner/name`.
    pub(in crate::library) repo: String,
    /// One version of it; left out, null or blank, the whole repo.
    pub(in crate::library) version: Option<String>,
}

/// `POST /admin/library/remove-preview`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "RemovalPreview")]
pub(in crate::library) struct Previewed {
    /// The repo, as sent.
    repo: String,
    /// The version, or null for the whole repo.
    version: Option<String>,
    /// The bytes removing it would free.
    freed_bytes: u64,
}

/// The request's body as a JSON object, and whether it came with the
/// sign-in cookie; `shape` is the body expected, for the 400's message.
async fn object(request: Request, shape: &str) -> Result<(Map<String, Value>, bool), ApiError> {
    let cookie = request.extensions().get::<Credential>() == Some(&Credential::Cookie);
    let expected = |detail: &str| ApiError::malformed(format!("expected {shape}: {detail}"));
    let (parts, body) = request.into_parts();
    let bytes = read_json(&parts, body).await?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(object)) => Ok((object, cookie)),
        Ok(_) => Err(expected("the body is not a JSON object")),
        Err(error) => Err(expected(&error.to_string())),
    }
}

/// `object`'s text field `name`, or the 400 for `shape`.
fn text(object: &Map<String, Value>, name: &str, shape: &str) -> Result<String, ApiError> {
    match object.get(name) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(ApiError::malformed(format!(
            "expected {shape}: `{name}` is not a string"
        ))),
        None => Err(ApiError::malformed(format!(
            "expected {shape}: `{name}` is missing"
        ))),
    }
}

/// A 409 `not_removable` with `message`.
fn not_removable(message: String) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        crate::http::error::ErrorCode::NotRemovable,
        message,
    )
}

/// `refusal`'s answer, the model's name as `shown` gives it and
/// paths hidden unless `paths`.
fn remove_refused(
    refusal: crate::library::remove::Refusal,
    shown: impl Fn(&str) -> String,
    paths: bool,
) -> ApiError {
    use crate::library::remove::Refusal;
    let path = |path: &std::path::Path| {
        let text = plain(path);
        if paths { text } else { hide_paths(&text) }
    };
    match refusal {
        Refusal::NotFound => ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::ModelNotFound,
            "The model does not exist.",
        ),
        Refusal::NotOnDisk(name) => ApiError::new(
            StatusCode::CONFLICT,
            ErrorType::InvalidRequest,
            crate::http::error::ErrorCode::NotOnDisk,
            format!("'{}' has no files on disk", shown(&name)),
        ),
        Refusal::SetByPath(name) => not_removable(format!(
            "'{}' was not removed: it is a file you set in gateway.toml; the Gateway does not delete it",
            shown(&name)
        )),
        Refusal::InHfCache(name) => not_removable(format!(
            "'{}' was not removed: it is stored in the Hugging Face cache, outside the Gateway's models folder; it is not removed here",
            shown(&name)
        )),
        Refusal::OtherApp(name, app) => not_removable(format!(
            "'{}' was not removed: it belongs to {app}; the Gateway never deletes another app's files",
            shown(&name)
        )),
        Refusal::NotRemovable(name) => not_removable(format!(
            "'{}' was not removed: the Gateway does not delete it",
            shown(&name)
        )),
        Refusal::ChosenFolder(name) => not_removable(format!(
            "'{}' was not removed: it is in a folder you chose; the Gateway does not delete files there",
            shown(&name)
        )),
        Refusal::NoModelsFolder => not_removable("the models folder does not exist".to_owned()),
        Refusal::Outside(real) => {
            not_removable(format!("{} is outside the models folder", path(&real)))
        }
    }
}

/// `POST /admin/library/remove`.
fn remove(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match removed(&gate, request).await {
            Ok(body) => answer(
                StatusCode::OK,
                serde_json::to_vec(&body).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

/// [`remove`]'s work: its answer's body, or its refusal.
async fn removed(gate: &Arc<AppState>, request: Request) -> Result<Removed, ApiError> {
    const SHAPE: &str = "{\"model\": \"<name>\"}";
    let (object, cookie) = object(request, SHAPE).await?;
    let given = text(&object, "model", SHAPE)?;
    let library = &gate.library;
    let shown = |name: &str| library.shown(name, cookie);
    let plan = match Arc::clone(library).removal(&given).await {
        Ok(Ok(plan)) => plan,
        Ok(Err(crate::library::remove::Refusal::NotFound)) => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::ModelNotFound,
                format!("The model '{given}' does not exist."),
            ));
        }
        Ok(Err(refusal)) => return Err(remove_refused(refusal, shown, cookie)),
        Err(reason) => return Err(ApiError::task_failed("reading the models folder", &reason)),
    };
    let name = plan.name.clone();
    if let Some(repo) = &plan.repo {
        gate.downloads.check_removal(repo, &name, &shown(&name))?;
    }
    let loads_held = gate.loads.unloaded_and_held(&name).await?;
    let downloads_held = match &plan.repo {
        Some(repo) => Some(gate.downloads.hold_removal(repo, &name, &shown(&name))?),
        None => None,
    };
    // The holds go with the disk work, so they last as long as it does,
    // also when the caller goes away meanwhile.
    let holds = (loads_held, downloads_held);
    match Arc::clone(library).remove(name.clone(), holds).await {
        Ok(freed) => Ok(Removed {
            removed: shown(&name),
            freed_bytes: freed,
        }),
        Err(Failure::Refused(refusal)) => Err(remove_refused(refusal, shown, cookie)),
        Err(Failure::Delete(path, error)) => {
            let message = format!("could not delete {}: {error}", plain(&path));
            tracing::error!("{message}");
            Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorType::Server,
                crate::http::error::ErrorCode::ModelRemoveError,
                if cookie {
                    message
                } else {
                    hide_paths(&message)
                },
            ))
        }
        Err(Failure::Task(reason)) => {
            Err(ApiError::task_failed("reading the models folder", &reason))
        }
    }
}

/// Whether `repo` is a valid repo name: `name` or `owner/name`, each part
/// as S-17.17's rule.
pub(in crate::library) fn valid_repo(repo: &str) -> bool {
    match repo.split_once('/') {
        Some((owner, name)) => repo_part(owner) && repo_part(name),
        None => repo_part(repo),
    }
}

/// Whether `version` is a valid version name: 1 to 512
/// characters, no control character, no surrounding spaces, no empty, `.`
/// or `..` part between `/`.
pub(in crate::library) fn valid_version(version: &str) -> bool {
    (1..=512).contains(&version.chars().count())
        && !version.chars().any(char::is_control)
        && version.trim() == version
        && version
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A preview body: `repo`, and `version` when it is not blank.
fn preview_body(object: &Map<String, Value>) -> Result<(String, Option<String>), ApiError> {
    const SHAPE: &str = "{\"repo\": \"<org>/<repo>\", \"version\": \"<label>\"}";
    let repo = text(object, "repo", SHAPE)?;
    if !valid_repo(&repo) {
        return Err(ApiError::malformed(format!("Invalid repo: '{repo}'")));
    }
    let version = match object.get("version") {
        None | Some(Value::Null) => None,
        Some(Value::String(version)) if version.trim().is_empty() => None,
        Some(Value::String(version)) if valid_version(version) => Some(version.clone()),
        Some(Value::String(version)) => {
            return Err(ApiError::malformed(format!("Invalid version: '{version}'")));
        }
        Some(_) => {
            return Err(ApiError::malformed(format!(
                "expected {SHAPE}: `version` is not a string"
            )));
        }
    };
    Ok((repo, version))
}

/// `POST /admin/library/remove-preview`.
fn preview(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let previewed = async {
            const SHAPE: &str = "{\"repo\": \"<org>/<repo>\"}";
            let (object, _) = object(request, SHAPE).await?;
            let (repo, version) = preview_body(&object)?;
            let freed = Arc::clone(&gate.library)
                .preview(repo.clone(), version.clone())
                .await
                .map_err(|reason| ApiError::task_failed("reading the models folder", &reason))?;
            Ok::<_, ApiError>(Previewed {
                repo,
                version,
                freed_bytes: freed,
            })
        };
        match previewed.await {
            Ok(body) => answer(
                StatusCode::OK,
                serde_json::to_vec(&body).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

use crate::library::reveal::Asked;
use crate::library::reveal::Blocked;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODEL_PATH: Route = Route {
    method: "GET",
    pattern: "/admin/model-path",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: model_path,
    lists_problems: false,
    doc: Operation {
        id: "get_model_path",
        description: "Gives where a repo, or one version of it, sits on this computer: the repo's folder in the models folder, else its newest snapshot in the Hugging Face cache, or a version's first file. \
            It changes nothing. \
            A repo or version not on the computer gets 404 `model_not_found`. \
            To open the file manager there, use reveal_model instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "The repo, <org>/<repo>, or one version of it, <org>/<repo>:<label>.",
            required: true,
            schema: schema::<String>,
            example: "Qwen/Qwen3-8B-GGUF:Q4_K_M",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Where it sits.",
            content: Content::Json {
                schema: schema::<ModelPath>,
                example: include_str!("examples/get_model_path.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static REVEAL: Route = Route {
    method: "POST",
    pattern: "/admin/reveal",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: reveal,
    lists_problems: false,
    doc: Operation {
        id: "reveal_model",
        description: "Opens this computer's file manager at a local model's file, shown selected, or at its folder: by repo or version, or by the file a listed model outside the Hugging Face cache runs from. \
            It writes and deletes nothing. \
            A network or device path, and another app's private folder, are refused with 403 `not_revealable` before anything is looked at on the disk. \
            To only learn where a model sits, use get_model_path instead.",
        tag: Tag::OnComputer,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<RevealRequest>,
            example: include_str!("examples/reveal_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The file manager was started there.",
            content: Content::Json {
                schema: schema::<Revealed>,
                example: include_str!("examples/reveal_model.json"),
            },
        }],
    },
};

/// `GET /admin/model-path`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ModelPath")]
pub(in crate::library) struct ModelPath {
    /// The place, as found.
    path: String,
    /// Whether it is a folder.
    folder: bool,
}

/// `POST /admin/reveal`'s body, for the OpenAPI document only:
/// the route reads the body itself, so its refusals keep the spec's words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "What to show in the file manager (S-19.31).")]
pub(in crate::library) struct RevealRequest {
    /// By file: the file a listed model runs from.
    pub(in crate::library) path: Option<String>,
    /// By repo, `<org>/<repo>` or `<org>/<repo>:<label>`; by file, the
    /// model's name, to tell apart models sharing the file.
    pub(in crate::library) model: Option<String>,
}

/// `POST /admin/reveal`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Revealed")]
pub(in crate::library) struct Revealed {
    /// The place opened.
    path: String,
}

/// S-19.31's 400 for a body with neither form.
fn required() -> ApiError {
    ApiError::malformed("path or model is required")
}

/// A 403 `not_revealable` with `message`.
fn not_revealable(message: String) -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        ErrorType::Authentication,
        crate::http::error::ErrorCode::NotRevealable,
        message,
    )
}

/// `blocked`'s answer; `not_found` is the 404's code and message.
pub(crate) fn reveal_refused(
    blocked: Blocked,
    not_found: (crate::http::error::ErrorCode, &str),
) -> ApiError {
    let missing = |message: String| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            not_found.0,
            message,
        )
    };
    match blocked {
        Blocked::NoPathOrModel => required(),
        Blocked::BadRepo(repo) => ApiError::malformed(format!("Invalid repo: '{repo}'")),
        Blocked::BadVersion(label) => ApiError::malformed(format!("Invalid version: '{label}'")),
        Blocked::NoVersion(repo, label) if not_found.0 == "model_not_found" => missing(format!(
            "Version {label} not found on the computer for {repo}"
        )),
        Blocked::NoRepo | Blocked::NotFound | Blocked::NoVersion(..) => {
            missing(not_found.1.to_owned())
        }
        Blocked::Network => not_revealable(
            "A network or device path can't be opened: only files on this computer's drives may be (Windows would contact the computer it names).".to_owned(),
        ),
        Blocked::Private(path) => {
            not_revealable(PathPolicy::private_problem("path", &plain(&path)))
        }
        Blocked::Several => ApiError::malformed("Several models share this path; pass its model"),
        Blocked::CannotOpen(reason) => {
            tracing::warn!("cannot open the file manager: {reason}");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorType::Server,
                crate::http::error::ErrorCode::RevealError,
                "Failed to open file manager",
            )
        }
        Blocked::Task(reason) => ApiError::task_failed("reading the disk", &reason),
    }
}

/// `GET /admin/model-path?model=`.
fn model_path(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let model = query_value(parts.uri.query().unwrap_or_default(), "model").unwrap_or_default();
    Box::pin(async move {
        match Arc::clone(&gate.library).model_path(model).await {
            Ok(place) => answer(
                StatusCode::OK,
                serde_json::to_vec(&ModelPath {
                    path: plain(&place.path),
                    folder: place.folder,
                })
                .unwrap_or_default(),
            ),
            Err(blocked) => reveal_refused(
                blocked,
                (
                    crate::http::error::ErrorCode::ModelNotFound,
                    "Model not found on the computer",
                ),
            )
            .into_response(),
        }
    })
}

/// What a reveal body asks: by file when it has a text `path`,
/// else by repo when it has a text `model`.
pub(crate) fn asked(bytes: &[u8]) -> Result<Asked, ApiError> {
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(bytes) else {
        return Err(required());
    };
    let text = |name: &str| match object.get(name) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    match (text("path"), text("model")) {
        (Some(path), model) => Ok(Asked::File(path, model)),
        (None, Some(model)) => Ok(Asked::Repo(model)),
        (None, None) => Err(required()),
    }
}

/// `POST /admin/reveal`.
fn reveal(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let revealed = async {
            let (parts, body) = request.into_parts();
            let bytes = read_json(&parts, body).await?;
            let asked = asked(&bytes)?;
            Arc::clone(&gate.library)
                .reveal(asked)
                .await
                .map_err(|blocked| {
                    reveal_refused(
                        blocked,
                        (
                            crate::http::error::ErrorCode::RevealPathNotFound,
                            "Model not found on the computer",
                        ),
                    )
                })
        };
        match revealed.await {
            Ok(path) => answer(
                StatusCode::OK,
                serde_json::to_vec(&Revealed { path: plain(&path) }).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

#[cfg(test)]
mod routes_tests {
    #[test]
    fn s19_36_refresh_words_any_letter_case() {
        for word in ["1", "true", "YES", "On", "t", "Y"] {
            assert_eq!(super::refresh(Some(word)).ok(), Some(true), "{word}");
        }
        for word in ["0", "False", "no", "OFF", "f", "n"] {
            assert_eq!(super::refresh(Some(word)).ok(), Some(false), "{word}");
        }
        assert_eq!(super::refresh(None).ok(), Some(false));
        for word in ["", "2", "maybe", " 1"] {
            assert!(super::refresh(Some(word)).is_err(), "{word}");
        }
    }

    #[test]
    fn s19_38_key_list_checks() {
        let message = |body: &str| {
            let error = super::clear_keys(body.as_bytes()).unwrap_err();
            assert_eq!(
                error.status(),
                axum::http::StatusCode::BAD_REQUEST,
                "{body}"
            );
            let error = error.object();
            assert_eq!(error["code"], "malformed_request", "{body}");
            error["message"].as_str().unwrap().to_owned()
        };
        let shape = "expected {\"keys\": [\"<key>\", ...]}: ";
        assert!(message("not json").starts_with(shape));
        assert_eq!(
            message("[]"),
            format!("{shape}the body is not a JSON object")
        );
        assert_eq!(message("{}"), format!("{shape}`keys` is missing"));
        for keys in ["\"gateway_runtime\"", "[1]", "[\"uv\", null]", "{}"] {
            assert_eq!(
                message(&format!("{{\"keys\": {keys}}}")),
                format!("{shape}`keys` is not a list of text"),
                "{keys}"
            );
        }
        let many = vec!["\"uv\""; 20].join(", ");
        for keys in ["[]".to_owned(), format!("[{many}]")] {
            assert_eq!(
                message(&format!("{{\"keys\": {keys}}}")),
                "`keys` must name 1 to 19 caches"
            );
        }
        assert_eq!(
            message(r#"{"keys": ["gateway_runtime", "Gateway_Models", "clear"]}"#),
            "Unknown cache key: 'Gateway_Models'"
        );
        // A key named twice counts once, in the order first named.
        let keys =
            super::clear_keys(br#"{"keys": ["hf_hub", "gateway_runtime", "hf_hub"]}"#).unwrap();
        assert_eq!(keys, ["hf_hub", "gateway_runtime"]);
        let all: Vec<String> = super::KEYS.iter().map(|key| format!("\"{key}\"")).collect();
        let keys = super::clear_keys(format!("{{\"keys\": [{}]}}", all.join(",")).as_bytes());
        assert_eq!(keys.unwrap().len(), 19);
        // The documented example is a body the route takes.
        let example = include_str!("examples/clear_caches-request.json");
        let documented: super::ClearRequest = serde_json::from_str(example).unwrap();
        assert_eq!(
            super::clear_keys(example.as_bytes()).unwrap(),
            documented.keys
        );
    }
}

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests_2;
