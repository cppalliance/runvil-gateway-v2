//! The routes the loads sign up: `POST /admin/load-model`,
//! `POST /admin/unload-model` and `GET /admin/load-progress`,
//! for holders of the key or the sign-in cookie, from
//! other computers too. Programs holding the key are shown a model
//! named by its location as its location code, and no paths in a load's
//! error.

use crate::chat::online::not_local;
use crate::hf::TOKEN_PARAMETER;
use crate::hf::Whose;
use crate::http::AppState;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::registry::Access;
use crate::http::registry::Credential;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::library::hide::hide_paths;
use crate::llama::loads::LoadRequest;
use crate::llama::loads::Loads;
use crate::llama::loads::UnloadRequest;
use crate::llama::loads::ValidateRequest;
use crate::llama::loads::Validated;
use crate::llama::loads::parse;
use crate::llama::loads::read as read_body;
use crate::llama::loads::settings;
use crate::llama::models::LoadProgress;
use crate::llama::models::State;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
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
static LOAD_MODEL: Route = Route {
    method: "POST",
    pattern: "/admin/load-model",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: load_model,
    lists_problems: false,
    doc: Operation {
        id: "load_model",
        description: "Loads a local model so it can answer chats, and answers once it is ready. \
            Other models may be unloaded to make room (the least recently used idle one first, as `[local] max_loaded_models` and `co_residency` say; `keep_loaded` and `allow_partial_fit` shape that; 503 model_busy when every one is answering), its files are downloaded first if needed, and its model server is started; this can take minutes. \
            A model already ready is left as it is unless `reload` is true or this call's settings would start it differently, when it is started again (409 model_busy while it answers chats); load settings in the body (gpu_layers, cache_type_k, cache_type_v, n_batch, n_ubatch, ctx_checkpoints, cache_ram, memory_mapping, chat_template) replace the model's own and are kept for its later loads until a call gives others or fails, every call deciding gpu_layers (left out is \"auto\"), and a call with any refused is answered 400 invalid_load_settings with nothing stopped or loaded. \
            A download it makes uses the Hugging Face token sent in the `X-Runvil-HF-Token` header, never kept; without it, only the Settings page signed in with its cookie uses the Gateway's saved token. \
            To follow the load while it runs, use get_load_progress; to free its memory later, use unload_model.",
        tag: Tag::Loading,
        marks: Marks::AT_ONCE,
        path: &[],
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: Some(RequestBody {
            schema: schema::<LoadRequest>,
            example: include_str!("examples/load_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model is ready.",
            content: Content::Json {
                schema: schema::<Loaded>,
                example: include_str!("examples/load_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static UNLOAD_MODEL: Route = Route {
    method: "POST",
    pattern: "/admin/unload-model",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: unload_model,
    lists_problems: false,
    doc: Operation {
        id: "unload_model",
        description: "Unloads a local model, or cancels its load in progress, stopping its model server and freeing its memory; its files stay on the disk. \
            Without `force` it is refused while the model has a chat in progress; with `force` those chats are cut off. \
            Unloading a model that is not loaded succeeds, and every unload deletes the model's kept saved conversations. \
            To delete the model's files, use remove_model_files instead.",
        tag: Tag::Loading,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<UnloadRequest>,
            example: include_str!("examples/unload_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model is unloaded.",
            content: Content::Json {
                schema: schema::<Unloaded>,
                example: include_str!("examples/unload_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LOAD_PROGRESS: Route = Route {
    method: "GET",
    pattern: "/admin/load-progress",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: load_progress,
    lists_problems: false,
    doc: Operation {
        id: "get_load_progress",
        description: "Reports one local model's load progress, for polling while load_model runs: its phase, the bytes loaded and the share done. \
            While the model downloads, the numbers are the download's; while its model server starts, `bytes_loaded` is the memory it uses and can pass `bytes_total`. \
            It changes nothing. \
            `model` may be left out when only one local model is known.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "model",
            description: "The model's name, as list_library gives it.",
            required: false,
            schema: schema::<String>,
            example: "Qwen/Qwen3-8B-GGUF:Q4_K_M",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The model's load progress.",
            content: Content::Json {
                schema: schema::<Progress>,
                example: include_str!("examples/get_load_progress.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static VALIDATE_MODEL: Route = Route {
    method: "POST",
    pattern: "/admin/validate-model",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: validate_model,
    lists_problems: false,
    doc: Operation {
        id: "validate_model",
        description: "Checks that a local model would load, without loading, downloading or unloading anything: its file is read for its details (vision, embedding, native context, layer counts, quantization and, when asked for, its chat template), and the steps a load takes to make room are worked out and not done (`would_unload` names the models that would give way, `busy` is true when a load now would be refused 503 model_busy because every model is answering). \
            A model not downloaded yet is valid, with the file's details null. `fits` and `estimate` are null in this version, and the load settings in the body are not read. \
            It changes nothing. \
            To load it, use load_model.",
        tag: Tag::Loading,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<ValidateRequest>,
            example: include_str!("examples/validate_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model is valid.",
            content: Content::Json {
                schema: schema::<Validated>,
                example: include_str!("examples/validate_model.json"),
            },
        }],
    },
};

/// `POST /admin/load-model`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "LoadedModel")]
pub(crate) struct Loaded {
    /// Always `loaded`.
    status: &'static str,
    /// The model, as the caller may see it.
    model: String,
    /// The models unloaded to make room.
    evicted: Vec<String>,
    /// The context its model server runs with.
    context: Option<u32>,
    /// Always null in this version.
    max_context: Option<u32>,
    /// The load report's warning: in this version the note on a
    /// model found on disk whose own limit is below the 32,768 tokens
    /// Workshop's chat needs, then, when the load read its public
    /// model without a token Hugging Face refused, S-17.7's notice, one
    /// space between; else null.
    memory_warning: Option<String>,
    /// Why it runs on the processor after its graphics driver crashed
    /// while it started: `vulkan_startup_crash` in this version
    /// (`vulkan_startup_stall` and `vulkan_no_device` come with the Vulkan
    /// reading, S-12.5); else null.
    cpu_fallback: Option<&'static str>,
}

/// `POST /admin/unload-model`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "UnloadedModel")]
pub(crate) struct Unloaded {
    /// Always `unloaded`.
    status: &'static str,
    /// The model, as the caller may see it.
    model: String,
    /// Whether it was loaded.
    was_loaded: bool,
}

/// `GET /admin/load-progress`'s answer.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "LoadProgress")]
pub(crate) struct Progress {
    /// The model, as the caller may see it.
    model: String,
    /// Its state: `unloaded`, `downloading`, `loading`, `ready` or `failed`.
    phase: &'static str,
    /// The bytes loaded so far.
    bytes_loaded: u64,
    /// The bytes to load, or 0 when not known.
    bytes_total: u64,
    /// The share loaded, from 0 to 1, when known.
    fraction: Option<f64>,
    /// Why the load failed, when it did.
    error: Option<String>,
}

/// The request's body, and whether it came with the sign-in cookie.
pub(super) async fn read(request: Request) -> Result<(Vec<u8>, bool), ApiError> {
    let cookie = request.extensions().get::<Credential>() == Some(&Credential::Cookie);
    let (parts, body) = request.into_parts();
    Ok((read_json(&parts, body).await?, cookie))
}

/// Whose Hugging Face token a load's download uses: the
/// caller's header, checked before anything starts, else as S-3.8 says.
pub(super) fn whose(request: &Request) -> Result<Whose, ApiError> {
    Whose::of(request.headers(), request.extensions().get::<Credential>())
}

/// `value` as a JSON answer with 200.
pub(super) fn ok(value: &impl Serialize) -> Response {
    json(
        StatusCode::OK,
        serde_json::to_vec(value).unwrap_or_default(),
    )
}

/// `POST /admin/load-model`.
fn load_model(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let loads: &Arc<Loads> = &gate.loads;
        let loaded = async {
            let whose = whose(&request)?;
            let (bytes, cookie) = read(request).await?;
            let (model, flags, object) =
                read_body(&bytes, &["reload", "keep_loaded", "allow_partial_fit"])?;
            if gate.chat.providers.has(&model) {
                return Err(not_local(&model, true));
            }
            let flag = |at: usize| flags.get(at).copied().unwrap_or_default();
            let call = settings(&object);
            let loaded = loads
                .load_calling(&model, (flag(0), whose), (call, flag(1)))
                .await?;
            Ok::<_, ApiError>(Loaded {
                status: "loaded",
                model: loads.shown(&loaded.name, cookie),
                evicted: loaded.evicted,
                context: loaded.context,
                max_context: None,
                memory_warning: loaded.memory_warning,
                cpu_fallback: loaded.cpu_fallback,
            })
        };
        match loaded.await {
            Ok(body) => ok(&body),
            Err(error) => error.into_response(),
        }
    })
}

/// `POST /admin/unload-model`.
fn unload_model(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let loads: &Arc<Loads> = &gate.loads;
        let unloaded = async {
            let (bytes, cookie) = read(request).await?;
            let (model, flags) = parse(&bytes, &["force"])?;
            if gate.chat.providers.has(&model) {
                return Err(not_local(&model, true));
            }
            let force = flags.first().copied().unwrap_or_default();
            let (name, was_loaded) = loads.unload(&model, force).await?;
            Ok::<_, ApiError>(Unloaded {
                status: "unloaded",
                model: loads.shown(&name, cookie),
                was_loaded,
            })
        };
        match unloaded.await {
            Ok(body) => ok(&body),
            Err(error) => error.into_response(),
        }
    })
}

/// `fraction`: 1.0 when ready; else the share of the total
/// loaded, at most 1.0, when the total is known.
pub(crate) fn fraction(progress: &LoadProgress) -> Option<f64> {
    if progress.state == State::Ready {
        return Some(1.0);
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a share of the bytes needs no more precision than f64 has"
    )]
    let share = (progress.total > 0).then(|| progress.loaded as f64 / progress.total as f64);
    share.map(|share| share.min(1.0))
}

/// `GET /admin/load-progress?model=`.
fn load_progress(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let paths = parts.extensions.get::<Credential>() == Some(&Credential::Cookie);
    let given = query_value(parts.uri.query().unwrap_or_default(), "model")
        .filter(|model| !model.is_empty());
    Box::pin(async move {
        if let Some(model) = given
            .as_deref()
            .filter(|model| gate.chat.providers.has(model))
        {
            return not_local(model, false).into_response();
        }
        let loads: &Arc<Loads> = &gate.loads;
        match loads.progress(given.as_deref()).await {
            Ok((name, progress)) => {
                let progress = progress.unwrap_or(LoadProgress {
                    state: State::Unloaded,
                    error: None,
                    loaded: 0,
                    total: 0,
                });
                let error = if paths {
                    progress.error.clone()
                } else {
                    progress.error.as_deref().map(hide_paths)
                };
                ok(&Progress {
                    model: loads.shown(&name, paths),
                    phase: progress.state.name(),
                    bytes_loaded: progress.loaded,
                    bytes_total: progress.total,
                    fraction: fraction(&progress),
                    error,
                })
            }
            Err(error) => error.into_response(),
        }
    })
}

use crate::http::error::json;
use crate::llama::loads::idle::Done;
use crate::llama::loads::idle::RouterLoadRequest;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ROUTER_LOAD: Route = Route {
    method: "POST",
    pattern: "/models/load",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: router_load,
    lists_problems: false,
    doc: Operation {
        id: "router_load_model",
        description: "Loads a local model as llama-server's model router does for apps such as Open WebUI, and answers once it is ready with `success` and the model's public name. \
            It loads exactly as load_model does with only `model` given: other models may be unloaded to make room, its files are downloaded first if needed (with the token in the `X-Runvil-HF-Token` header, never kept), and this can take minutes; every other field is ignored. \
            To load with settings, use load_model instead; to follow the load, use get_load_progress.",
        tag: Tag::Serving,
        marks: Marks::AT_ONCE,
        path: &[],
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: Some(RequestBody {
            schema: schema::<RouterLoadRequest>,
            example: include_str!("examples/router_load_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model is ready.",
            content: Content::Json {
                schema: schema::<Done>,
                example: include_str!("examples/router_load_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static ROUTER_UNLOAD: Route = Route {
    method: "POST",
    pattern: "/models/unload",
    access: Access::KeyOrCookie,
    scope: Scope::Admin,
    handler: router_unload,
    lists_problems: false,
    doc: Operation {
        id: "router_unload_model",
        description: "Unloads a local model, or cancels its load in progress, as llama-server's model router does, and answers with `success` and the model's public name. \
            It unloads exactly as unload_model does: without `force` it is refused while the model has a chat in progress; with `force` those chats are cut off; a model not loaded is unloaded at once. \
            Prefer unload_model, which also says whether a model server was stopped.",
        tag: Tag::Serving,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<UnloadRequest>,
            example: include_str!("examples/router_unload_model-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The model is unloaded.",
            content: Content::Json {
                schema: schema::<Done>,
                example: include_str!("examples/router_unload_model.json"),
            },
        }],
    },
};

/// `answered` as a JSON answer with 200, or its error.
fn router_answer(answered: Result<Done, ApiError>) -> Response {
    match answered {
        Ok(done) => json(
            StatusCode::OK,
            serde_json::to_vec(&done).unwrap_or_default(),
        ),
        Err(error) => error.into_response(),
    }
}

/// `POST /admin/validate-model`.
fn validate_model(state: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let validated = async {
            let (bytes, cookie) = read(request).await?;
            let (model, flags, _) = crate::llama::loads::read(
                &bytes,
                &["keep_loaded", "allow_partial_fit", "return_chat_template"],
            )?;
            let flag = |at: usize| flags.get(at).copied().unwrap_or_default();
            state
                .loads
                .validate_local(&model, state.as_ref(), (flag(0), flag(2)), cookie)
                .await
        };
        match validated.await {
            Ok(body) => ok(&body),
            Err(error) => error.into_response(),
        }
    })
}

/// `POST /models/load`.
fn router_load(state: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let result = async {
            let whose = whose(&request)?;
            let (bytes, _) = read(request).await?;
            let (model, _) = crate::llama::loads::parse(&bytes, &[])?;
            state.loads.load_local(&model, state.as_ref(), whose).await
        }
        .await;
        router_answer(result)
    })
}

/// `POST /models/unload`.
fn router_unload(state: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let result = async {
            let (bytes, _) = read(request).await?;
            let (model, flags) = crate::llama::loads::parse(&bytes, &["force"])?;
            let force = flags.first().copied().unwrap_or_default();
            state
                .loads
                .unload_local(&model, state.as_ref(), force)
                .await
        }
        .await;
        router_answer(result)
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;
