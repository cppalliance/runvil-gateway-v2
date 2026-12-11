//! llama-server's own routes, which the Gateway refuses on purpose
//! (S-4.16): the llama.cpp area signs them up as refused paths. And
//! `GET /admin/llama/options` (S-11.14): the options the model server in
//! use accepts, read from its help (S-11.13), for an editor of extra
//! options; for this computer only (S-3.4), with the key or the sign-in
//! cookie (S-3.6). It never fails because of the model server: when its
//! help cannot be read, the answer says so with `probe_ok`.

use crate::auth::decode;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::REFUSED_PATHS;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::now;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::llama::extra_args::MANAGED;
use crate::llama::extra_args::WINDOWS_COMMAND_BUDGET;
use crate::llama::extra_args::max_bytes;
use crate::llama::help::Help;
use crate::llama::help::default_parallel_slots;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;
/// llama-server's own routes, written as S-4.16 compares them (no `/` at
/// either end, lower case); `slots/{*rest}` is every path under `slots/`.
#[distributed_slice(REFUSED_PATHS)]
#[expect(
    unsafe_code,
    reason = "linkme puts the paths in the linker section the registry reads"
)]
static LLAMA_SERVER_PATHS: &[&str] = &[
    "apply-template",
    "audio/transcriptions",
    "chat/completions",
    "chat/completions/input_tokens",
    "completion",
    "completions",
    "cors-proxy",
    "detokenize",
    "embedding",
    "embeddings",
    "health",
    "infill",
    "lora-adapters",
    "metrics",
    "models",
    "models/load",
    "models/sse",
    "models/unload",
    "props",
    "rerank",
    "reranking",
    "responses",
    "responses/input_tokens",
    "slots",
    "slots/{*rest}",
    "tokenize",
    "tools",
    "v1/chat/completions/control",
    "v1/chat/completions/input_tokens",
    "v1/health",
    "v1/rerank",
    "v1/reranking",
    "v1/responses/input_tokens",
    "v1/stream",
    "v1/streams/lookup",
];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_OPTIONS: Route = Route {
    method: "GET",
    pattern: "/admin/llama/options",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: llama_options,
    lists_problems: false,
    doc: Operation {
        id: "get_llama_options",
        description: "Lists the options the model server in use accepts, read from its `--help`, for an editor of a local model's `extra_args`: every option name (each alias apart) with its description, the names that take no value, and the options the Gateway manages, which `extra_args` may not hold. \
            Also the limits on `extra_args` (`max_bytes`, and on Windows the command-line budget) and the model server's own number of request slots when `parallel` is not set. \
            It never fails because of the model server: when its help cannot be read (no model server, a program that prints none, a time-out), `probe_ok` is false and `flags` and `switch_flags` are empty, so the options are unverified, not unknown. \
            The help is read once per program file. With `managed_only=true` the model server is not asked.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "managed_only",
            description: "`true` to list only what does not need the model server (`flags` empty, `probe_ok` false). Also `1`/`0`, `yes`/`no`, `on`/`off`; default `false`.",
            required: false,
            schema: schema::<bool>,
            example: "true",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The options the model server accepts and the limits on extra options.",
            content: Content::Json {
                schema: schema::<Options>,
                example: include_str!("examples/get_llama_options.json"),
            },
        }],
    },
};

/// The answer of `GET /admin/llama/options` (S-11.14).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "LlamaOptions")]
pub(crate) struct Options {
    /// Every option name the help gives (each alias apart) with its
    /// description; empty when the help was not read.
    flags: BTreeMap<String, String>,
    /// The options a checked `extra_args` list may not hold, sorted.
    managed: Vec<&'static str>,
    /// The names in `flags` that take no value.
    switch_flags: Vec<String>,
    /// The most bytes of UTF-8 an `extra_args` list may hold: 24576 on
    /// Windows, else 32768.
    max_bytes: usize,
    /// The longest an `extra_args` list may be as one Windows command line,
    /// in characters after quoting: 24575 on Windows, else 0.
    windows_command_budget: usize,
    /// The model server's own number of request slots when `parallel` is
    /// not set: 4, or 1 when the help does not list `--kv-unified`.
    default_parallel_slots: u32,
    /// Whether `default_parallel_slots` is 1 because the help does not list
    /// `--kv-unified`.
    parallel_slots_clamped: bool,
    /// Whether the help was read.
    probe_ok: bool,
}

impl Options {
    /// The answer for the help `help` (S-11.14).
    pub(crate) fn of(help: &Help) -> Self {
        let mut managed = MANAGED.to_vec();
        managed.sort_unstable();
        let default_parallel_slots = default_parallel_slots(help);
        Self {
            flags: help.flags().clone(),
            managed,
            switch_flags: help.switch_flags().into_iter().map(str::to_owned).collect(),
            max_bytes: max_bytes(),
            windows_command_budget: if cfg!(windows) {
                WINDOWS_COMMAND_BUDGET
            } else {
                0
            },
            default_parallel_slots,
            parallel_slots_clamped: help.was_read() && default_parallel_slots == 1,
            probe_ok: help.was_read(),
        }
    }
}

/// The query's `managed_only` (S-11.14): exactly one of its words, `false`
/// when left out; else 400 `malformed_request`.
pub(crate) fn managed_only(query: &str) -> Result<bool, ApiError> {
    let given = query.split('&').find_map(|field| {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        (decode(name).as_deref() == Some("managed_only")).then_some(value)
    });
    let Some(value) = given else {
        return Ok(false);
    };
    match decode(value).as_deref() {
        Some("true" | "1" | "yes" | "on") => Ok(true),
        Some("false" | "0" | "no" | "off") => Ok(false),
        _ => Err(ApiError::malformed(
            "managed_only: must be one of true, false, 1, 0, yes, no, on or off",
        )
        .with_param("managed_only")),
    }
}

/// `GET /admin/llama/options` (S-11.14).
fn llama_options(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let managed_only = match managed_only(parts.uri.query().unwrap_or_default()) {
        Ok(managed_only) => managed_only,
        Err(error) => return now(error.into_response()),
    };
    Box::pin(async move {
        let help = if managed_only {
            Arc::new(Help::unread())
        } else {
            gate.loads.help_now().await
        };
        let body = serde_json::to_vec(&Options::of(&help)).unwrap_or_default();
        json(StatusCode::OK, body)
    })
}

use crate::auth::query_value;
use crate::http::error::json as answer;
use crate::llama::loads::idle::name_problem;
/// S-15.40's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "EmbeddingModelState")]
pub(crate) struct EmbeddingState {
    /// The embedding model in effect.
    pub(crate) embedding_model: String,
    /// Its GGUF repo.
    pub(crate) gguf_repo: String,
    /// The built-in default.
    pub(crate) default_model: String,
    /// The built-in default's GGUF repo.
    pub(crate) default_gguf_repo: String,
    /// Whether `[local] embedding_model` names another model.
    pub(crate) custom: bool,
    /// Whether the model that answers for it is running and ready.
    pub(crate) loaded: bool,
    /// Whether that model or the helper the Gateway added is running.
    pub(crate) helper_loaded: bool,
    /// `auto`, `cpu` or `gpu`.
    pub(crate) device: &'static str,
}

/// S-15.41's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "EmbeddingModelChoice")]
pub(crate) struct Resolved {
    /// The name as given.
    pub(crate) model: String,
    /// The GGUF repo.
    pub(crate) repo: Option<String>,
    /// The files' paths in the repo.
    pub(crate) files: Option<Vec<String>>,
    /// Whether all are on the computer already.
    pub(crate) on_disk: bool,
    /// Their total size; `null` when all are on disk.
    pub(crate) size_bytes: Option<u64>,
    /// Why the files cannot be planned.
    pub(crate) error: Option<String>,
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static STATE: Route = Route {
    method: "GET",
    pattern: "/admin/embedding-model",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: state,
    lists_problems: false,
    doc: Operation {
        id: "get_embedding_model",
        description: "Tells which model answers embeddings by default and whether it runs: the embedding model in effect and its GGUF repo, the built-in default, whether `[local] embedding_model` names another model, whether the model that answers for it is running and ready, whether it or the helper the Gateway added is running, and the device setting. \
            To change them, edit `[local] embedding_model` and `[local] embedding_device` in the settings. \
            This call changes nothing.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The embedding model's state.",
            content: Content::Json {
                schema: schema::<EmbeddingState>,
                example: include_str!("examples/get_embedding_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static RESOLVE: Route = Route {
    method: "GET",
    pattern: "/admin/embedding-model/resolve",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: resolve,
    lists_problems: false,
    doc: Operation {
        id: "resolve_embedding_model",
        description: "Tells, without downloading anything, what choosing a model as the embedding model would download: the GGUF repo, the files, whether they are on the computer and their size. \
            When the files cannot be planned (no such repo, no file for the quant, no network), `error` says why. \
            It changes nothing.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "The model, `org/repo` or `org/repo:QUANT`.",
            required: true,
            schema: schema::<String>,
            example: "unsloth/bge-small-en-v1.5",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What the choice would download, or why it cannot be planned.",
            content: Content::Json {
                schema: schema::<Resolved>,
                example: include_str!("examples/resolve_embedding_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static UNLOAD: Route = Route {
    method: "POST",
    pattern: "/admin/embedding-model/unload",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: unload,
    lists_problems: false,
    doc: Operation {
        id: "unload_embedding_helper",
        description: "Unloads the embedding helper the Gateway added, even mid-reply; the next request that needs it starts it again. \
            A configured model that answers for the setting is not touched (unload_model unloads it). \
            It changes no setting and deletes no file.",
        tag: Tag::Loading,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The embedding model's state after the unload.",
            content: Content::Json {
                schema: schema::<EmbeddingState>,
                example: include_str!("examples/get_embedding_model.json"),
            },
        }],
    },
};

/// `value` as a JSON answer with 200.
fn ok(value: &impl Serialize) -> Response {
    answer(
        StatusCode::OK,
        serde_json::to_vec(value).unwrap_or_default(),
    )
}

/// `GET /admin/embedding-model` (S-15.40).
fn state(gate: Arc<Gate>, _request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { ok(&gate.loads.embedding_state()) })
}

/// `POST /admin/embedding-model/unload` (S-15.42).
fn unload(gate: Arc<Gate>, _request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match gate.loads.unload_helper().await {
            Ok(()) => ok(&gate.loads.embedding_state()),
            Err(error) => error.into_response(),
        }
    })
}

/// `GET /admin/embedding-model/resolve?model=` (S-15.41).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn resolve(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let model = query_value(request.uri().query().unwrap_or_default(), "model");
    Box::pin(async move {
        let model = model.unwrap_or_default();
        if let Some(message) = name_problem(&model) {
            return ApiError::malformed(message).into_response();
        }
        ok(&gate.loads.resolve(&model).await)
    })
}

use crate::http::body::read_json;
use crate::http::error::ErrorType;
use crate::http::registry::operation::RequestBody;
use crate::settings::TEMPLATE_LIMIT;
use serde::Deserialize;
use serde_json::Value;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static VALIDATE_CHAT_TEMPLATE: Route = Route {
    method: "POST",
    pattern: "/admin/validate-chat-template",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: validate_chat_template,
    lists_problems: false,
    doc: Operation {
        id: "check_chat_template",
        description: "Says whether a chat template, given as text, can be used as a local model's chat_template, without running it, loading anything or saving anything. \
            A blank or missing template passes. Otherwise it must parse as a Jinja template and use only the statements llama-server's template engine knows; the first problem is given as `Line <n>: ...`. \
            Templates above 524,288 bytes are refused.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<CheckRequest>,
            example: include_str!("examples/validate_chat_template-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "Whether the template can be used, and if not, why.",
            content: Content::Json {
                schema: schema::<Checked>,
                example: include_str!("examples/validate_chat_template.json"),
            },
        }],
    },
};

/// The check's body (S-11.22), for the OpenAPI document only: [`checked`]
/// reads the body itself, so its refusals keep the spec's words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The chat template to check (S-11.22).")]
pub(crate) struct CheckRequest {
    /// The template, as text; missing or null passes.
    #[serde(default)]
    pub(crate) template: Option<String>,
}

/// The check's answer (S-11.22).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "ChatTemplateCheck")]
pub(crate) struct Checked {
    /// Whether the template can be used.
    valid: bool,
    /// Why not, as `Line <n>: <message>`; null when it can.
    error: Option<String>,
}

/// The answer to the body `bytes`: the template checked by S-11.20, or
/// the refusal of a body that gives none (S-11.22).
pub(crate) async fn checked(bytes: &[u8]) -> Result<Checked, ApiError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| ApiError::malformed(error.to_string()))?;
    let Value::Object(mut object) = value else {
        return Err(ApiError::malformed("the body is not a JSON object"));
    };
    let template = match object.remove("template") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text,
        Some(_) => return Err(ApiError::malformed("`template` must be a string")),
    };
    if template.len() > TEMPLATE_LIMIT {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            ErrorType::InvalidRequest,
            "chat_template_too_large",
            "Chat template exceeds the 524288-byte limit.",
        ));
    }
    let result =
        tokio::task::spawn_blocking(move || crate::llama::template_check::check(&template))
            .await
            .map_err(|error| {
                ApiError::task_failed("checking the chat template", &error.to_string())
            })?;
    Ok(Checked {
        valid: result.is_ok(),
        error: result.err(),
    })
}

/// `POST /admin/validate-chat-template` (S-11.22).
fn validate_chat_template(_gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let answered = match read_json(&parts, body).await {
            Ok(bytes) => checked(&bytes).await,
            Err(error) => Err(error),
        };
        match answered {
            Ok(checked) => answer(
                StatusCode::OK,
                serde_json::to_vec(&checked).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "routes-helper-tests.rs"]
mod helper_tests;

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod template_check_tests;
