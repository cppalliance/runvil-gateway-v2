//! The routes the llama.cpp side signs up: `GET /admin/llama/update`
//! (S-13.24), `GET /admin/llama/backend` (S-13.31),
//! `POST /admin/llama/install` (S-13.42), `POST /admin/llama/update`
//! (S-13.25), `POST /admin/llama/backend` (S-13.32) and
//! `GET /admin/llama/release-notes` (S-13.28), for this computer
//! only (S-3.4), with the key or the sign-in cookie (S-3.6). The routes
//! that change the install take the llama.cpp job here and run the change
//! on a thread that may block.

use crate::auth::query_value;
use crate::http::Gate;
use crate::http::body::read_json;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
use crate::http::registry::Access;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::Scope;
use crate::http::registry::now;
use crate::http::registry::operation::Answer;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Marks;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::RequestBody;
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::schema;
use crate::llama::manage::Builds;
use crate::llama::manage::Check;
use crate::llama::manage::install_route;
use crate::llama::manage::install_route::InstallRequest;
use crate::llama::manage::install_route::Started;
use crate::llama::manage::notes as query;
use crate::llama::manage::notes::Notes;
use crate::llama::manage::switch;
use crate::llama::manage::switch::SwitchRequest;
use crate::llama::manage::switch::Switched;

use crate::llama::manage::update::{self, UpdateRequest};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_UPDATE: Route = Route {
    method: "GET",
    pattern: "/admin/llama/update",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: update,
    lists_problems: false,
    doc: Operation {
        id: "get_llama_update",
        description: "Reports whether the Gateway's own llama.cpp install is out of date: the installed release and build, the latest official release, whether it is newer, how old the install is and the download size of an update, with the llama.cpp job (an install, update or switch) and its progress. \
            It installs nothing. \
            Only the Gateway's own install can be updated; for a llama-server named in the settings, by RUNVIL_LLAMA_SERVER or found on PATH, `supported` is false and `reason` says why. \
            The latest release is asked of GitHub at most once a day unless `force_refresh` is true.",
        tag: Tag::Llama,
        marks: Marks::READ,
        path: &[],
        query: &[Parameter {
            name: "force_refresh",
            description: "`true` to ask GitHub again instead of using the answer kept for a day (not while GitHub is rate limiting).",
            required: false,
            schema: schema::<bool>,
            example: "true",
        }],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The install, the latest release and the job.",
            content: Content::Json {
                schema: schema::<Check>,
                example: include_str!("examples/get_llama_update.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_BACKEND: Route = Route {
    method: "GET",
    pattern: "/admin/llama/backend",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: backend,
    lists_problems: false,
    doc: Operation {
        id: "get_llama_backend",
        description: "Lists the llama.cpp builds this computer can use: one option per backend (cpu, cuda, rocm, vulkan, metal), each saying whether the latest official release has a build of it for this computer, its file and download size, or why not. \
            It also gives the installed build, the automatic choice for this computer, the remembered choice and whether it is the one installed, with the llama.cpp job and its progress. \
            It installs nothing. \
            Only the Gateway's own install is managed: for a llama-server named in the settings, by RUNVIL_LLAMA_SERVER or found on PATH, or none, `supported` is false and `reason` says why. \
            The options are listed for the Gateway's own install, a llama-server found on PATH or none (the Install button's choice); they are empty for one named in the settings or by RUNVIL_LLAMA_SERVER, or when the latest release cannot be read.",
        tag: Tag::Llama,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The builds, the install and the job.",
            content: Content::Json {
                schema: schema::<Builds>,
                example: include_str!("examples/get_llama_backend.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_INSTALL: Route = Route {
    method: "POST",
    pattern: "/admin/llama/install",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: install,
    lists_problems: false,
    doc: Operation {
        id: "install_llama_cpp",
        description: "Installs the latest official llama.cpp release into the Gateway's own llama.cpp folder and uses it from then on, when the Gateway has no install of its own (its llama-server is found on PATH, or none is found). \
            It answers once the install has started; follow it with the job in get_llama_backend or get_llama_update. \
            A build over 1 GB needs `confirm_large`; a folder holding files that are not the Gateway's own install is replaced only with `replace`. \
            Nothing is unloaded: a model already running keeps running and uses the new install the next time it loads.",
        tag: Tag::Llama,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<InstallRequest>,
            example: include_str!("examples/install_llama_cpp-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The install has started.",
            content: Content::Json {
                schema: schema::<Started>,
                example: include_str!("examples/install_llama_cpp.json"),
            },
        }],
    },
};

/// `GET /admin/llama/backend` (S-13.31).
fn backend(gate: Arc<Gate>, _request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let builds = gate.llama.builds().await;
        json(
            StatusCode::OK,
            serde_json::to_vec(&builds).unwrap_or_default(),
        )
    })
}

/// `POST /admin/llama/install` (S-13.42): the job is taken here, and the
/// install runs on a thread that may block.
fn install(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let started = async {
            let (parts, body) = request.into_parts();
            let asked = install_route::parse(&read_json(&parts, body).await?)?;
            let job = gate.llama.start_install(&asked).await?;
            let background = Arc::clone(&gate);
            tokio::task::spawn_blocking(move || {
                let gate = background;
                gate.llama.run_install(
                    &asked,
                    &gate.progress,
                    || !gate.models.running().is_empty(),
                    |program| {
                        gate.system.use_program(program.as_ref().ok().cloned());
                        gate.loads.program_found(program);
                    },
                );
            });
            Ok::<_, ApiError>(Started { started: true, job })
        };
        match started.await {
            Ok(started) => json(
                StatusCode::OK,
                serde_json::to_vec(&started).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

/// `force_refresh` from `query`: `true` or `false`, `false` when left out.
fn force_refresh(query: &str) -> Result<bool, ApiError> {
    match query_value(query, "force_refresh").as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ApiError::malformed("`force_refresh` must be true or false")),
    }
}

/// `GET /admin/llama/update` (S-13.24).
fn update(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let force = match force_refresh(parts.uri.query().unwrap_or_default()) {
        Ok(force) => force,
        Err(error) => return now(error.into_response()),
    };
    Box::pin(async move {
        let update = gate.llama.update_check(force).await;
        json(
            StatusCode::OK,
            serde_json::to_vec(&update).unwrap_or_default(),
        )
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_UPDATE_RUN: Route = Route {
    method: "POST",
    pattern: "/admin/llama/update",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: run_update,
    lists_problems: false,
    doc: Operation {
        id: "update_llama_cpp",
        description: "Installs the latest official llama.cpp release into the Gateway's own llama.cpp folder while the Gateway runs, and uses it from then on. \
            It refuses while a local model is answering requests unless `force` is true; otherwise it refuses new loads of local models (503 model_busy until the update ends), unloads every local model (with `force`, cutting off replies in progress), and answers. \
            The install then runs in the background; follow it with the job in get_llama_update or get_llama_backend, and load your model again once it has ended. \
            `backend` picks the build (left out: the one chosen before); a build over 1 GB needs `confirm_large`. \
            Only the Gateway's own install can be updated, and if the update fails the installed build is kept.",
        tag: Tag::Llama,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<UpdateRequest>,
            example: include_str!("examples/update_llama_cpp-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The models are unloaded and the update has started.",
            content: Content::Json {
                schema: schema::<update::Started>,
                example: include_str!("examples/update_llama_cpp.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_SWITCH: Route = Route {
    method: "POST",
    pattern: "/admin/llama/backend",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: run_switch,
    lists_problems: false,
    doc: Operation {
        id: "switch_llama_backend",
        description: "Switches the Gateway's own llama.cpp to another build of the installed release (for example from the Vulkan build to the processor-only one, or back with `auto`), and remembers the choice. \
            It always answers 200: `started` says whether the switch began, and otherwise `reason` and `message` say why not (another llama.cpp job running, a llama-server the Gateway does not manage, the latest release unknown, no such build for this computer, or the build already chosen). \
            A switch is not refused while a model answers: once its checks have passed, it refuses new loads of local models until it ends and unloads every local model, cutting off replies in progress. \
            Follow it with the job in get_llama_backend or get_llama_update; a build over 1 GB needs `confirm_large`, and if the switch fails the old build stays.",
        tag: Tag::Llama,
        marks: Marks::DESTRUCTIVE,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<SwitchRequest>,
            example: include_str!("examples/switch_llama_backend-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "Whether the switch started, why not, and the job.",
            content: Content::Json {
                schema: schema::<Switched>,
                example: include_str!("examples/switch_llama_backend.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static LLAMA_RELEASE_NOTES: Route = Route {
    method: "GET",
    pattern: "/admin/llama/release-notes",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: release_notes,
    lists_problems: false,
    doc: Operation {
        id: "get_llama_release_notes",
        description: "Shows what the newest official llama.cpp release changes over the Gateway's own install, before updating: one change per build release published after the installed one, newest first, at most 50 (`total_changes` counts them all), each with its first line of notes as plain text and its GitHub links. \
            GitHub's text is only ever returned as JSON text, and only links to https://github.com/ are kept as links. \
            Only the Gateway's own install is looked at; otherwise, or when the install is up to date, the answer says nothing more. \
            The newest release is the latest one the update check keeps for a day, or `latest_tag` when the query also gives the installed release as `installed_tag`. \
            Each read of the releases is kept for a day; `force_refresh` reads them again at most every 30 seconds, never while GitHub is rate limiting.",
        tag: Tag::Llama,
        marks: Marks::READ,
        path: &[],
        query: &[
            Parameter {
                name: "force_refresh",
                description: "`true` to read the releases from GitHub again instead of using the copy kept for a day (at most every 30 seconds, not while GitHub is rate limiting). Also `1`/`0`, `yes`/`no`, `on`/`off`, `t`/`f`, `y`/`n`, in any letter case.",
                required: false,
                schema: schema::<bool>,
                example: "true",
            },
            Parameter {
                name: "installed_tag",
                description: "The installed release as the caller knows it, at most 200 characters; used only with `latest_tag`, and only when it is the installed release.",
                required: false,
                schema: schema::<String>,
                example: "b12503",
            },
            Parameter {
                name: "latest_tag",
                description: "The newest release to list up to, at most 200 characters; used only when `installed_tag` is the installed release.",
                required: false,
                schema: schema::<String>,
                example: "b12510",
            },
        ],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The changes between the installed release and the newest one.",
            content: Content::Json {
                schema: schema::<Notes>,
                example: include_str!("examples/get_llama_release_notes.json"),
            },
        }],
    },
};

/// `GET /admin/llama/release-notes` (S-13.28): the query is checked first.
fn release_notes(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let asked = match query::parse(parts.uri.query().unwrap_or_default()) {
        Ok(asked) => asked,
        Err(error) => return now(error.into_response()),
    };
    Box::pin(async move {
        let notes = gate.llama.release_notes(&asked).await;
        written(&notes)
    })
}

/// 200 with `value` as JSON; a 500 `internal_error` if it cannot be
/// written.
fn written(value: &impl serde::Serialize) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => json(StatusCode::OK, body),
        Err(error) => {
            let message = format!("the answer cannot be written as JSON ({error})");
            tracing::error!("{message}");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorType::Server,
                "internal_error",
                message,
            )
            .into_response()
        }
    }
}

/// `POST /admin/llama/update` (S-13.25): the job is taken and the models
/// unloaded here; the install runs on a thread that may block.
fn run_update(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let started = async {
            let (parts, body) = request.into_parts();
            let asked = update::parse(&read_json(&parts, body).await?)?;
            let job = gate.llama.begin_update(&asked, &gate.loads).await?;
            let background = Arc::clone(&gate);
            tokio::task::spawn_blocking(move || {
                let gate = background;
                gate.llama.run_update(&asked, &gate.progress, |program| {
                    gate.system.use_program(program.as_ref().ok().cloned());
                    gate.loads.program_found(program);
                });
            });
            Ok::<_, ApiError>(update::Started { started: true, job })
        };
        match started.await {
            Ok(started) => json(
                StatusCode::OK,
                serde_json::to_vec(&started).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

/// `POST /admin/llama/backend` (S-13.32): the steps run here; once
/// started, the switch runs on a thread that may block (S-13.33).
fn run_switch(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let answered = async {
            let (parts, body) = request.into_parts();
            let asked = switch::parse(&read_json(&parts, body).await?)?;
            let answer = gate.llama.start_switch(&asked).await;
            if answer.started {
                let background = Arc::clone(&gate);
                tokio::task::spawn_blocking(move || {
                    let gate = background;
                    gate.llama
                        .run_switch(&asked, &gate.loads, &gate.progress, |program| {
                            gate.system.use_program(program.as_ref().ok().cloned());
                            gate.loads.program_found(program);
                        });
                });
            }
            Ok::<_, ApiError>(answer)
        };
        match answered.await {
            Ok(answer) => json(
                StatusCode::OK,
                serde_json::to_vec(&answer).unwrap_or_default(),
            ),
            Err(error) => error.into_response(),
        }
    })
}

#[cfg(test)]
#[path = "routes-tests.rs"]
mod tests;
