//! The routes the local models sign up: `GET /v1/models`, the same list
//! with a trailing `/` (S-9.1), one model of it, `GET /v1/models/{id}`
//! (S-9.6), and llama-server's router list, `GET /models`, also with a
//! trailing `/` (S-4.13, S-3.2).

use crate::auth::decode;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::Params;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::piece;
use crate::http::registry::operation::schema;
use crate::llama::models::One;
use crate::llama::models::list::AnyListEntry;
use crate::llama::models::list::List;
use crate::llama::models::list::RouterList;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use std::sync::Arc;
/// The words for one model's path (E-2.2).
const ID_PATH: &[Parameter] = &[piece(
    "id",
    "The rest of the path, the model's name as list_models shows it; it may hold `/` (org/repo:QUANT).",
    "Qwen/Qwen3-8B-GGUF:Q4_K_M",
)];

/// The list's answer when it works.
const LISTED: &[Answer] = &[Answer {
    status: 200,
    description: "The models that can answer now.",
    content: Content::Json {
        schema: schema::<List<'static>>,
        example: include_str!("examples/list_models.json"),
    },
}];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODELS: Route = Route {
    method: "GET",
    pattern: "/v1/models",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: models,
    lists_problems: false,
    doc: Operation {
        id: "list_models",
        description: "Lists the models that can answer now, local models first, then online models, in the OpenAI list shape, with each model's kind, description, context size, thinking support and capabilities. \
            A model loaded from a file found on disk is listed by its short public name, never its path; a Hugging Face repo's preferred quant also appears under the repo's plain name (org/repo), and each alias as a copy of its model's entry with alias_for; quant and native_context appear when its file names them, and max_output and default_temperature only when the model's settings set them. \
            It changes nothing, starts no model and reads no file. \
            A model still loading is not listed: to follow a load, use get_status or get_load_progress instead.",
        tag: Tag::ModelList,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: LISTED,
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODELS_SLASH: Route = Route {
    method: "GET",
    pattern: "/v1/models/",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: models,
    lists_problems: false,
    doc: Operation {
        id: "list_models_with_slash",
        description: "The same list as list_models, for callers that add a trailing slash. \
            It changes nothing and starts no model. \
            Prefer list_models.",
        tag: Tag::ModelList,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: LISTED,
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ONE_MODEL: Route = Route {
    method: "GET",
    pattern: "/v1/models/{*id}",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: one_model,
    lists_problems: false,
    doc: Operation {
        id: "get_model",
        description: "Gives one model of list_models, exactly the entry the list shows for it: an alias gives its alias entry. \
            The id may hold slashes (org/repo:QUANT); it is an exact name, an alias (any letter case) or the public name the list shows, never a shortened or differently cased name. \
            It changes nothing, starts no model and reads no file. \
            A model the Gateway knows that cannot answer now gets 404 model_not_found saying it is not ready; to load it, use load_model.",
        tag: Tag::ModelList,
        marks: Marks::READ,
        path: ID_PATH,
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The model's entry.",
            content: Content::Json {
                schema: schema::<AnyListEntry<'static>>,
                example: include_str!("examples/get_model.json"),
            },
        }],
    },
};

/// The router list's answer (S-4.13).
const ROUTER_LISTED: &[Answer] = &[Answer {
    status: 200,
    description: "Every local model with its state.",
    content: Content::Json {
        schema: schema::<RouterList>,
        example: include_str!("examples/list_router_models.json"),
    },
}];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ROUTER_MODELS: Route = Route {
    method: "GET",
    pattern: "/models",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: router_models,
    lists_problems: false,
    doc: Operation {
        id: "list_router_models",
        description: "Lists every local model the Gateway knows, loaded or not, as llama-server's model router does for apps such as Open WebUI: each by its public name with its state (loaded, loading, failed or unloaded). \
            Online models are not listed. It changes nothing, starts no model and reads no file. \
            To list only the models that can answer now, with their details, use list_models instead.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: ROUTER_LISTED,
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ROUTER_MODELS_SLASH: Route = Route {
    method: "GET",
    pattern: "/models/",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: router_models,
    lists_problems: false,
    doc: Operation {
        id: "list_router_models_with_slash",
        description: "The same list as list_router_models, for callers that add a trailing slash. \
            It changes nothing and starts no model. \
            Prefer list_router_models.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: ROUTER_LISTED,
    },
};

/// `GET /models`: every local model with its state (S-4.13), read
/// without the disk.
fn router_models(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let list = gate.models.router_list(&gate.library.order());
        json(
            StatusCode::OK,
            serde_json::to_vec(&list).unwrap_or_default(),
        )
    })
}

/// `GET /v1/models`: the models that can answer now (C-5.1, S-9.1), in the
/// library's order, read without the disk.
fn models(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let online = gate.chat.providers.get();
        let order = gate.library.order();
        let aliases = gate.library.aliases();
        let speech = gate.speech.listed();
        answer(
            gate.models
                .list_with(&online.models, &order, &aliases, &speech),
        )
    })
}

/// The model `{id}` names in a path: one trailing `/` dropped (decision
/// 509), then each `%XX` decoded, `+` kept as it is; as it came when that
/// is not UTF-8.
pub(super) fn id_of(raw: &str) -> String {
    let raw = raw.strip_suffix('/').unwrap_or(raw);
    decode(&raw.replace('+', "%2B")).unwrap_or_else(|| raw.to_owned())
}

/// `GET /v1/models/{id}`: one model of the list (S-9.6).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn one_model(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let raw = request
        .extensions()
        .get::<Params>()
        .and_then(|params| params.get("id"))
        .unwrap_or_default()
        .to_owned();
    Box::pin(async move {
        let given = id_of(&raw);
        let online = gate.chat.providers.get();
        let order = gate.library.order();
        let aliases = gate.library.aliases();
        let not_found = |message: String| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "model_not_found",
                message,
            )
            .into_response()
        };
        let speech = gate.speech.listed();
        match (gate.models).one(&given, &online.models, &order, &aliases, &speech) {
            Ok(One::Entry(body)) => json(StatusCode::OK, body),
            Ok(One::Unknown(name)) => not_found(format!("The model `{name}` does not exist.")),
            Ok(One::NotReady(name)) => {
                not_found(format!("The model `{name}` is not ready to answer now."))
            }
            Err(reason) => answer(Err(reason)),
        }
    })
}

/// The list `built`, or 500 `blocking_task_failed` saying why it could not
/// be built, never an empty body in its place (S-9.1, decision 507).
pub(super) fn answer(built: Result<Vec<u8>, String>) -> Response {
    match built {
        Ok(body) => json(StatusCode::OK, body),
        Err(reason) => ApiError::task_failed("listing models", &reason).into_response(),
    }
}
