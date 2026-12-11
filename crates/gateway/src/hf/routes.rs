//! The routes the Hugging Face area signs up: `GET /admin/hf/search`
//! (S-17.13), `GET /admin/hf/model/{owner}/{name}` and `.../readme`
//! (S-17.14) and `GET /admin/hf/model/{owner}/{name}/versions` (S-17.17), for this
//! computer only (C-10.4), with the key or the sign-in cookie (S-3.6).

use crate::download::hub::Hub;
use crate::download::hub::Retry;
use crate::download::hub::encode_part;
use crate::download::list;
use crate::download::list::Advice;
use crate::download::list::ListError;
use crate::download::record::Copies;
use crate::hf as readme;
use crate::hf::Hf;
use crate::hf::TOKEN_PARAMETER;
use crate::hf::search as names;
use crate::hf::search;
use crate::hf::search as versions;
use crate::hf::search::VersionList;
use crate::hf::upstream::MAX_BODY;
use crate::hf::upstream::Purpose;
use crate::hf::upstream::pass_on;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::http::error::json;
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
use crate::http::registry::operation::Tag;
use crate::http::registry::operation::piece;
use crate::http::registry::operation::schema;
use crate::library::WAIT;
use crate::library::shared::Outcome;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
/// The words for a Hugging Face repo's path (E-2.2).
const REPO_PATH: &[Parameter] = &[
    piece(
        "owner",
        "The Hugging Face repo's owner: the part of `owner/repo` before the `/`.",
        "Qwen",
    ),
    piece(
        "name",
        "The Hugging Face repo's name: the part of `owner/repo` after the `/`.",
        "Qwen3-8B-GGUF",
    ),
];

/// The search's query fields (S-17.13), each optional.
const SEARCH_QUERY: &[Parameter] = &[
    Parameter {
        name: "q",
        description: "Words to look for in model names.",
        required: false,
        schema: schema::<String>,
        example: "qwen3",
    },
    Parameter {
        name: "filter",
        description: "Only `gguf`: models with GGUF files.",
        required: false,
        schema: schema::<String>,
        example: "gguf",
    },
    Parameter {
        name: "sort",
        description: "`downloads`, `trendingScore` or `lastModified`.",
        required: false,
        schema: schema::<String>,
        example: "downloads",
    },
    Parameter {
        name: "direction",
        description: "Only `-1`: largest first.",
        required: false,
        schema: schema::<String>,
        example: "-1",
    },
    Parameter {
        name: "limit",
        description: "How many models, from 1 through 100.",
        required: false,
        schema: schema::<u8>,
        example: "20",
    },
    Parameter {
        name: "full",
        description: "Only `true`: each model's file list too.",
        required: false,
        schema: schema::<String>,
        example: "true",
    },
    Parameter {
        name: "pipeline_tag",
        description: "A task, such as `text-generation`.",
        required: false,
        schema: schema::<String>,
        example: "text-generation",
    },
];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SEARCH: Route = Route {
    method: "GET",
    pattern: "/admin/hf/search",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: hf_search,
    lists_problems: false,
    doc: Operation {
        id: "search_hugging_face",
        description: "Searches Hugging Face's models and passes back its answer, a JSON list of models in Hugging Face's own shape. \
            It changes nothing on this computer. \
            Fields outside the known set are ignored, and a known field with a value outside its set is refused before anything is sent. \
            For one repo's downloadable versions, use list_model_versions instead.",
        tag: Tag::Finding,
        marks: Marks::READ,
        path: &[],
        query: SEARCH_QUERY,
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Hugging Face's list of models, passed back.",
            content: Content::Json {
                schema: schema::<Vec<Map<String, Value>>>,
                example: include_str!("examples/search_hugging_face.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MODEL: Route = Route {
    method: "GET",
    pattern: "/admin/hf/model/{owner}/{name}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: model_page,
    lists_problems: false,
    doc: Operation {
        id: "get_hugging_face_model",
        description: "Gives a Hugging Face repo's model page, with its files' sizes, in Hugging Face's own shape, passed back. \
            It changes nothing on this computer. \
            For the versions the Gateway can download from it, use list_model_versions instead; for its model card, use get_model_readme.",
        tag: Tag::Finding,
        marks: Marks::READ,
        path: REPO_PATH,
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Hugging Face's model page, passed back.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: include_str!("examples/get_hugging_face_model.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static VERSIONS: Route = Route {
    method: "GET",
    pattern: "/admin/hf/model/{owner}/{name}/versions",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: version_list,
    lists_problems: false,
    doc: Operation {
        id: "list_model_versions",
        description: "Lists the versions of a Hugging Face repo the Gateway can download, one per quantization, with their sizes and what is already on this computer. \
            It changes nothing on this computer, and asks Hugging Face for the repo's file list. \
            To download a version, pass `owner/repo:QUANT` to start_download.",
        tag: Tag::Finding,
        marks: Marks::READ,
        path: REPO_PATH,
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The repo's versions.",
            content: Content::Json {
                schema: schema::<VersionList>,
                example: include_str!("examples/list_model_versions.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static README: Route = Route {
    method: "GET",
    pattern: "/admin/hf/model/{owner}/{name}/readme",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: model_card,
    lists_problems: false,
    doc: Operation {
        id: "get_model_readme",
        description: "Gives a Hugging Face repo's model card, its README, as Markdown cut at 1 MiB. \
            It changes nothing on this computer. \
            A repo with no model card gets 404 with an empty body. \
            For the repo's files and sizes, use get_hugging_face_model instead.",
        tag: Tag::Finding,
        marks: Marks::READ,
        path: REPO_PATH,
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The model card.",
            content: Content::Text {
                media: "text/markdown",
                example: "# Qwen3-8B-GGUF\n",
            },
        }],
    },
};

/// Hugging Face with the token the request uses (S-17.5), through the
/// shared client, or S-17.5's 400.
fn hub_for(hf: &Hf, parts: &Parts) -> Result<Hub, ApiError> {
    let token = hf.token(&parts.headers, parts.extensions.get::<Credential>())?;
    Ok(hf.hub(token.as_deref()))
}

/// The route's `owner` and `name`, as they appear in the path.
fn owner_and_name(parts: &Parts) -> (String, String) {
    let params = parts.extensions.get::<Params>();
    let piece = |name: &str| {
        params
            .and_then(|params| params.get(name))
            .unwrap_or_default()
            .to_owned()
    };
    (piece("owner"), piece("name"))
}

/// `GET /admin/hf/search`: Hugging Face's search, passed back (S-17.13).
fn hf_search(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let query = search::hub_query(parts.uri.query().unwrap_or_default());
    let hub = query.and_then(|query| Ok((query, hub_for(&gate.hf, &parts)?)));
    Box::pin(async move {
        let (query, hub) = match hub {
            Ok(found) => found,
            Err(error) => return error.into_response(),
        };
        let mut url = format!("{}/api/models", hub.base());
        if !query.is_empty() {
            url = format!("{url}?{query}");
        }
        pass_on(&hub, &url, gate.hf.limit, MAX_BODY, Purpose::Search).await
    })
}

/// `GET /admin/hf/model/{owner}/{name}`: Hugging Face's model page with
/// its files' sizes, passed back (S-17.14).
fn model_page(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let (owner, name) = owner_and_name(&parts);
    let hub = names::model_page(&owner, &name).and_then(|()| hub_for(&gate.hf, &parts));
    Box::pin(async move {
        let hub = match hub {
            Ok(hub) => hub,
            Err(error) => return error.into_response(),
        };
        let url = format!(
            "{}/api/models/{}/{}?blobs=true",
            hub.base(),
            encode_part(&owner),
            encode_part(&name)
        );
        pass_on(&hub, &url, gate.hf.limit, MAX_BODY, Purpose::ModelPage).await
    })
}

/// `GET /admin/hf/model/{owner}/{name}/readme`: the repo's model card
/// (S-17.14).
fn model_card(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let (owner, name) = owner_and_name(&parts);
    let hub = names::model_page(&owner, &name).and_then(|()| hub_for(&gate.hf, &parts));
    Box::pin(async move {
        let hub = match hub {
            Ok(hub) => hub,
            Err(error) => return error.into_response(),
        };
        let url = format!(
            "{}/{}/{}/raw/main/README.md",
            hub.base(),
            encode_part(&owner),
            encode_part(&name)
        );
        readme::card(&hub, &url, gate.hf.limit, readme::MAX_CARD).await
    })
}

/// `GET /admin/hf/model/{owner}/{name}/versions`: the repo's versions
/// (S-17.17).
fn version_list(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let (owner, name) = owner_and_name(&parts);
    // A refused token is read again without it (S-17.6).
    let hub = names::version_list(&owner, &name)
        .and_then(|()| hub_for(&gate.hf, &parts))
        .map(|hub| hub.retrying(Retry::Load));
    Box::pin(async move {
        let hub = match hub {
            Ok(hub) => hub,
            Err(error) => return error.into_response(),
        };
        let repo = format!("{owner}/{name}");
        // S-17.3's limits: 15 seconds to connect, 60 for each read.
        let files = match list::list(&hub, &owner, &name).await {
            Ok(files) => files,
            Err(error) => return list_refused(&repo, &error).into_response(),
        };
        if let Err(reason) = versions::within_bounds(&repo, &files) {
            return lookup_failed(&repo, &reason).into_response();
        }
        let repo_dir = gate.hf.models_dir.join(&owner).join(&name);
        let key = (repo.to_ascii_lowercase(), files.clone());
        let work_repo = repo.clone();
        let cache = gate.hf.cache.clone();
        let outcome = gate
            .hf
            .disk
            .run(key, WAIT, move || {
                let copies = Copies::read(&repo_dir).with_cache(cache.as_deref(), &owner, &name);
                versions::versions(&work_repo, &files, &copies)
            })
            .await;
        match outcome {
            Outcome::Done(listed) => json(
                StatusCode::OK,
                serde_json::to_vec(&listed).unwrap_or_default(),
            ),
            Outcome::Failed(reason) => disk_failed(&repo, &reason),
            Outcome::TimedOut => disk_failed(
                &repo,
                &format!(
                    "the models folder did not answer within {} seconds",
                    WAIT.as_secs()
                ),
            ),
        }
    })
}

/// 502 `model_lookup_failed` for `repo` with `reason` (S-17.17).
fn lookup_failed(repo: &str, reason: &str) -> ApiError {
    tracing::warn!("Could not list the versions of {repo}: {reason}");
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "model_lookup_failed",
        format!("Could not list the versions of {repo}: {reason}"),
    )
}

/// 500 `blocking_task_failed`: the models folder could not be looked at.
fn disk_failed(repo: &str, reason: &str) -> Response {
    ApiError::task_failed(
        &format!("looking for the versions of {repo} on the computer"),
        reason,
    )
    .into_response()
}

/// S-17.17's answer when the file list of `repo` could not be read,
/// reading Hugging Face's refusal as its own client does.
pub(super) fn list_refused(repo: &str, error: &ListError) -> ApiError {
    let ListError::Refused {
        status,
        error_code,
        error_message,
    } = error
    else {
        return lookup_failed(repo, &error.text(repo, Advice::Settings));
    };
    let code = error_code.as_deref();
    let message = format!("Hugging Face answered {} for {repo}", status.as_u16());
    let not_found = || {
        ApiError::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            "model_not_found",
            message.clone(),
        )
    };
    let denied = || {
        ApiError::new(
            StatusCode::FORBIDDEN,
            ErrorType::InvalidRequest,
            "model_access_denied",
            message.clone(),
        )
    };
    let refused_token =
        error_message.as_deref() == Some("Invalid credentials in Authorization header");
    match status.as_u16() {
        _ if matches!(code, Some("RevisionNotFound" | "EntryNotFound")) => not_found(),
        _ if code == Some("GatedRepo") => denied(),
        _ if code == Some("RepoNotFound") => not_found(),
        401 if !refused_token => not_found(),
        403 => denied(),
        client @ 400..=499 => ApiError::new(
            StatusCode::from_u16(client).unwrap_or(StatusCode::BAD_REQUEST),
            ErrorType::InvalidRequest,
            "upstream_client_error",
            message,
        ),
        _ => lookup_failed(repo, &error.text(repo, Advice::Settings)),
    }
}

use crate::download::hub::Unreached;
use crate::hf::relay::link_host;
use crate::hf::relay::passed_on;
use crate::hf::relay::path_allowed;
use crate::hf::relay::target;
use axum::body::Body;
use axum::http::HeaderValue;
use axum::http::header::ACCEPT;
use axum::http::header::HOST;
use reqwest::Method;
use reqwest::Url;
use std::time::Duration;
/// The words for the relay's path (E-2.2).
const RELAY_RELAY_PATH: &[Parameter] = &[
    piece(
        "tag",
        "This start's tag of the Hugging Face address in use: the last part of `hf_relay` in check_health's answer.",
        "3f2a9c0d41b7",
    ),
    piece(
        "path",
        "The rest of the path, the address on Hugging Face to fetch; it may hold `/`.",
        "api/models/Qwen/Qwen3-8B-GGUF",
    ),
];

/// The route's pieces, in the OpenAPI document.
const RELAY_DESCRIPTION: &str = "Fetches <path>?<query> from the Hugging Face address in use (Hugging Face or the mirror in hf.base_url) and streams its answer back as it came, any status included, marked X-Runvil-HF-Upstream: 1. \
    The tag is this start's tag of the address; a tag that is not current is 409 hf_address_changed, so reload to learn the new one. \
    It changes nothing on this computer; only Hugging Face's own content headers are passed on, and the answer is cut off after 30 seconds. \
    For searching or a model page, use search_hugging_face or get_hugging_face_model instead.";

/// The request headers it reads beyond sign-in.
const RELAY_HEADERS: &[Parameter] = &[TOKEN_PARAMETER];

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static RELAY_RELAY_GET: Route = Route {
    method: "GET",
    pattern: "/admin/hf/relay/{tag}/{*path}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: relay,
    lists_problems: false,
    doc: Operation {
        id: "relay_hugging_face",
        description: RELAY_DESCRIPTION,
        tag: Tag::Finding,
        marks: Marks::READ,
        path: RELAY_RELAY_PATH,
        query: &[],
        headers: RELAY_HEADERS,
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Hugging Face's answer, passed on with its own status and content type.",
            // Whatever Hugging Face sent: JSON, Markdown, a file.
            content: Content::Text {
                media: "*/*",
                example: include_str!("examples/relay_hugging_face.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static RELAY_RELAY_HEAD: Route = Route {
    method: "HEAD",
    pattern: "/admin/hf/relay/{tag}/{*path}",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: relay,
    lists_problems: false,
    doc: Operation {
        id: "relay_hugging_face_head",
        description: RELAY_DESCRIPTION,
        tag: Tag::Finding,
        marks: Marks::READ,
        path: RELAY_RELAY_PATH,
        query: &[],
        headers: RELAY_HEADERS,
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Hugging Face's answer's head, passed on with its own status.",
            content: Content::Empty,
        }],
    },
};

/// A checked relay request, ready to send.
struct Call {
    hub: Hub,
    method: Method,
    url: Url,
    accept: Vec<HeaderValue>,
    /// `http://<Host>/admin/hf/relay/<tag>`, for `Link`; none without a
    /// plain `Host`.
    link_prefix: Option<String>,
    /// The Hugging Face address's own path.
    base_path: String,
}

/// `GET` or `HEAD /admin/hf/relay/{tag}/{path}` (S-17.11).
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the state by value"
)]
fn relay(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    // The caller's body is never read, nor sent.
    let (parts, _) = request.into_parts();
    let call = checked(&gate.hf, &parts);
    let limit = gate.hf.relay.limit;
    Box::pin(async move {
        match call {
            Ok(call) => forward(call, limit).await,
            Err(error) => error.into_response(),
        }
    })
}

/// The request to send for `parts`, after S-17.11's checks in order; else
/// the refusal.
fn checked(hf: &Hf, parts: &Parts) -> Result<Call, ApiError> {
    let params = parts.extensions.get::<Params>();
    let piece = |name: &str| {
        params
            .and_then(|params| params.get(name))
            .unwrap_or_default()
    };
    if !hf.relay.is_current(piece("tag")) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            ErrorType::InvalidRequest,
            "hf_address_changed",
            "The Hugging Face address changed. Reload to browse it.",
        ));
    }
    let path = piece("path");
    if !path_allowed(path) {
        return Err(invalid_path());
    }
    let token = hf.token(&parts.headers, parts.extensions.get::<Credential>())?;
    let hub = Hub::with_client(hf.relay.client.clone(), &hf.base_url, token.as_deref());
    let url = target(&hub, path, parts.uri.query()).ok_or_else(invalid_path)?;
    let method = if parts.method.as_str() == "HEAD" {
        Method::HEAD
    } else {
        Method::GET
    };
    let host = parts
        .headers
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        .map(str::to_owned)
        .or_else(|| parts.uri.authority().map(ToString::to_string))
        .filter(|host| link_host(host));
    Ok(Call {
        base_path: Url::parse(hub.base())
            .map_or_else(|_| String::new(), |base| base.path().to_owned()),
        hub,
        method,
        url,
        accept: parts.headers.get_all(ACCEPT).iter().cloned().collect(),
        link_prefix: host.map(|host| format!("http://{host}/admin/hf/relay/{}", hf.relay.tag)),
    })
}

/// 400 `malformed_request`, `Invalid path.` (S-17.11).
fn invalid_path() -> ApiError {
    ApiError::malformed("Invalid path.")
}

/// 502 `upstream_connect` for `kind` (S-17.11).
fn unreached(kind: Unreached) -> Response {
    tracing::warn!(
        "relaying from Hugging Face failed: no answer ({})",
        kind.kind()
    );
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "upstream_connect",
        format!(
            "The Hugging Face address could not be reached ({}).",
            kind.kind()
        ),
    )
    .into_response()
}

/// One message from the task reading Hugging Face's answer.
enum Piece<B> {
    /// The next bytes.
    Bytes(B),
    /// The whole answer has come.
    End,
}

/// Sends `call` and streams Hugging Face's answer back (S-17.12), all of it
/// within `limit`. A task of its own reads the answer, one piece ahead of
/// the caller, and stops at the limit whether or not the caller reads:
/// Hugging Face's connection is then closed and the caller's answer ends
/// in an error, never as a whole one.
async fn forward(call: Call, limit: Duration) -> Response {
    let deadline = tokio::time::Instant::now() + limit;
    let answered = tokio::time::timeout_at(
        deadline,
        call.hub.send_following(call.method, call.url, &call.accept),
    )
    .await;
    let mut upstream = match answered {
        Ok(Ok(upstream)) => upstream,
        Ok(Err(kind)) => return unreached(kind),
        Err(_) => return unreached(Unreached::ReadTimeout),
    };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let headers = passed_on(
        upstream.headers(),
        call.link_prefix.as_deref(),
        &call.base_path,
        upstream.url(),
    );
    let (send, receive) = tokio::sync::mpsc::channel(1);
    tokio::spawn(async move {
        let reading = async {
            loop {
                match upstream.chunk().await {
                    Ok(Some(bytes)) => {
                        if send.send(Piece::Bytes(bytes)).await.is_err() {
                            // The caller has gone.
                            return;
                        }
                    }
                    Ok(None) => {
                        let _ = send.send(Piece::End).await;
                        return;
                    }
                    Err(error) => {
                        let kind = Unreached::of(&error).kind();
                        tracing::warn!("a relayed Hugging Face answer was cut off: {kind}");
                        return;
                    }
                }
            }
        };
        if tokio::time::timeout_at(deadline, reading).await.is_err() {
            tracing::warn!(
                "a relayed Hugging Face answer was cut off: no whole answer within {} seconds",
                limit.as_secs()
            );
        }
        // Hugging Face's answer, and its connection, end here.
        drop(upstream);
    });
    let pieces = futures_util::stream::unfold(Some(receive), |receive| async move {
        let mut receive = receive?;
        match receive.recv().await {
            Some(Piece::Bytes(bytes)) => Some((Ok(bytes), Some(receive))),
            Some(Piece::End) => None,
            // Stopped before the end: the caller's answer is cut off.
            None => Some((
                Err(std::io::Error::other("the relayed answer was cut off")),
                None,
            )),
        }
    });
    let mut answer = Response::new(Body::from_stream(pieces));
    *answer.status_mut() = status;
    *answer.headers_mut() = headers;
    answer
}

use crate::hf::token::TokenAnswer;
use crate::hf::token::TokenRequest;
use crate::hf::token::TokenResult;
use crate::hf::token::TokenStaged;
use crate::hf::token::answer;
use crate::hf::token::sent_token;
use crate::http::body::read_json;
use crate::http::error::ErrorItem;
use crate::http::registry::operation::Applies;
use crate::http::registry::operation::RequestBody;
use crate::settings::resources::asked;
use crate::settings::resources::body_of;
use crate::settings::resources::current;
use crate::settings::resources::set_at;
use crate::settings::revision;
use crate::settings::stage as dry_run;
use crate::settings::stage::Asked;
use crate::settings::stage::DryRunAnswer;
use crate::settings::stage::document as refusals;
use crate::settings::stage::review::By;
use crate::settings::stage::routes::Done;
use crate::settings::stage::routes::late;
use crate::settings::stage::routes::not_set_up;
use crate::settings::stage::routes::ok;
use crate::settings::stage::routes::server_error;
use crate::settings::stage::routes::staging_write;
use crate::settings::stage::routes::texts;
use crate::settings::view as config;
use crate::settings::view::Staging;
use crate::settings::view::View;
/// How long a read may take, waiting for an edit included.
const TOKEN_DISK_WAIT: Duration = Duration::from_secs(10);

/// Where the token sits in a document `PUT /admin/config` takes, and so in
/// a refusal's pointers before they are moved to the body sent (E-1.5).
const TOKEN_POINTER: &str = "/config/hf";

/// The token's place in the settings.
const TOKEN_PATH: [&str; 2] = ["hf", "token"];

/// What the writes stage: the token, used from the next request after the
/// apply.
const TOKEN_WRITE_MARKS: Marks = Marks {
    applies: Applies::Staged,
    restart: false,
    destructive: false,
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static TOKEN_GET: Route = Route {
    method: "GET",
    pattern: "/admin/hf/token",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: get_token,
    lists_problems: true,
    doc: Operation {
        id: "get_hf_token",
        description: "Says whether a Hugging Face token is in use and where it comes from, never the token itself. \
            Its status (set, missing or reenter) and hint describe the token in use, and stored is the saved token's own status. \
            Its source is file (gateway.toml), environment (HF_TOKEN, which wins over a saved token), stored (saved from the Settings page), or null when there is none. \
            It also gives the settings' revision (also in ETag), which a write sends back, and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "Where the token in use comes from.",
            content: Content::Json {
                schema: schema::<TokenAnswer>,
                example: include_str!("examples/get_hf_token.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static TOKEN_PUT: Route = Route {
    method: "PUT",
    pattern: "/admin/hf/token",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: put_token,
    lists_problems: true,
    doc: Operation {
        id: "set_hf_token",
        description: "Stages a new Hugging Face token, saved encrypted at the apply and used from the next request to Hugging Face after it; on top of the staged edit when there is one. \
            Surrounding spaces and quotes are removed; what is left must be 1 to 512 characters. Text holding a ${...} reference can only be added by editing gateway.toml. \
            Refused with 422 set_by_environment while HF_TOKEN decides the token. \
            Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show.",
        tag: Tag::Settings,
        marks: TOKEN_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: Some(RequestBody {
            schema: schema::<TokenRequest>,
            example: include_str!("examples/set_hf_token-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The staged files and the revision, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<TokenResult>,
                example: include_str!("examples/set_hf_token.json"),
            },
        }],
    },
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static TOKEN_DELETE: Route = Route {
    method: "DELETE",
    pattern: "/admin/hf/token",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Admin,
    handler: delete_token,
    lists_problems: true,
    doc: Operation {
        id: "remove_hf_token",
        description: "Stages the removal of the Hugging Face token written in gateway.toml and of the one saved from the Settings page; HF_TOKEN is never changed. \
            Nothing changes until the apply. \
            Send the revision you read (?revision= or If-Match); with ?dry_run=true it stages nothing and answers the changes the review would then show.",
        tag: Tag::Settings,
        marks: TOKEN_WRITE_MARKS,
        path: &[],
        query: &[revision::QUERY, dry_run::QUERY],
        headers: &[revision::HEADER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The staged files and the revision, or, for a dry run, what the review would then show.",
            content: Content::Json {
                schema: schema::<TokenResult>,
                example: include_str!("examples/remove_hf_token.json"),
            },
        }],
    },
};

/// `GET /admin/hf/token` (S-17.8).
fn get_token(gate: Arc<Gate>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let view = Arc::clone(&gate.view);
        let Some(staging) = view.staging().cloned() else {
            return not_set_up();
        };
        let work = {
            let view = Arc::clone(&view);
            move || {
                view.notice_hand_edits();
                answer(&view, &staging)
            }
        };
        match view.edits().run(TOKEN_DISK_WAIT, work).await {
            Ok(Ok(found)) => {
                let tag = found.revision.clone();
                revision::with_etag(ok(&found), &tag)
            }
            Ok(Err(reason)) => server_error(
                "config_read_error",
                &format!("the Hugging Face token cannot be read: {reason}"),
                "the settings cannot be read; the Gateway's log says why",
            ),
            Err(why) => late("reading the Hugging Face token", &why),
        }
    })
}

/// `PUT /admin/hf/token` (S-17.8).
fn put_token(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, body) = request.into_parts();
        let asked = match asked(&parts) {
            Ok(asked) => asked,
            Err(error) => return error.structured().into_response(),
        };
        let token = match read_json(&parts, body).await {
            Ok(bytes) => sent_token(&bytes),
            Err(error) => Err(error),
        };
        match token {
            Ok(token) => stage(&gate, &parts, asked, Some(token)).await,
            Err(error) => error.structured().into_response(),
        }
    })
}

/// `DELETE /admin/hf/token` (S-17.8).
fn delete_token(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let (parts, _) = request.into_parts();
        match asked(&parts) {
            Ok(asked) => stage(&gate, &parts, asked, None).await,
            Err(error) => error.structured().into_response(),
        }
    })
}

/// S-17.8's refusal of a `PUT` while `HF_TOKEN` decides the token.
fn set_by_environment() -> ApiError {
    let message = "The Hugging Face token is set by the environment variable HF_TOKEN.";
    ApiError::new(
        axum::http::StatusCode::UNPROCESSABLE_ENTITY,
        ErrorType::InvalidRequest,
        "set_by_environment",
        message,
    )
    .with_errors(vec![ErrorItem::new(
        "/token".to_owned(),
        message.to_owned(),
        None,
    )])
}

/// The settings as they are now, for a token write.
fn settings_now(
    view: &View,
    staging: &Staging,
) -> Result<serde_json::Map<String, Value>, ApiError> {
    current(view.settings_file(), &staging.store).map_err(|reason| {
        tracing::error!("the settings cannot be read for a Hugging Face token write: {reason}");
        ApiError::new(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            "config_read_error",
            "the settings file cannot be read; the Gateway's log says why",
        )
    })
}

/// Stages `token` as `[hf] token` (a new key), or its removal for `None`,
/// on the settings as they are now, as every staging write does. Any
/// `PUT`, even of `"***"`, is refused while `HF_TOKEN` decides (S-17.8),
/// judged by `gateway.toml` as it is on disk (S-2.2).
async fn stage(gate: &Arc<Gate>, parts: &Parts, asked: Asked, token: Option<String>) -> Response {
    let caller = By::of(&parts.extensions);
    let make = move |view: &View, staging: &Staging| {
        if token.is_some() {
            let var = |name: &str| std::env::var(name).ok();
            let decides = config::read_text(view.settings_file())
                .is_ok_and(|(_, disk)| refusals::token_set_by(&disk, &var));
            if decides {
                return Err(set_by_environment());
            }
        }
        let mut doc = settings_now(view, staging)?;
        set_at(&mut doc, &TOKEN_PATH, token.map(Value::String));
        Ok(body_of(&doc))
    };
    match staging_write(gate, (asked, caller), make, |_, _, _| ()).await {
        Ok(Done {
            outcome: crate::settings::stage::routes::Outcome::Staged(staged, _),
            revision,
            ..
        }) => {
            tracing::info!("staged a change to the Hugging Face token");
            ok(&TokenStaged {
                staged: texts(staged),
                revision,
            })
        }
        Ok(Done {
            outcome: crate::settings::stage::routes::Outcome::DryRun(run),
            revision,
            ..
        }) => ok(&DryRunAnswer {
            dry_run: true,
            revision,
            changes: run.changes,
            restart_required: run.restart_required,
            imported: None,
        }),
        Err(failed) => failed.repointed(TOKEN_POINTER).into_response(),
    }
}

use crate::hf::validate::Checked;
use axum::extract::ConnectInfo;
use std::net::IpAddr;
use std::net::Ipv6Addr;
use std::net::SocketAddr;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static VALIDATE_VALIDATE: Route = Route {
    method: "POST",
    pattern: "/admin/hf/token/validate",
    access: Access::ThisComputerKeyOrCookie,
    scope: Scope::Read,
    handler: validate,
    lists_problems: false,
    doc: Operation {
        id: "check_hf_token",
        description: "Says whether Hugging Face accepts a token: the X-Runvil-HF-Token header, else for the Settings page the Gateway's own token, else none (missing). \
            The status is missing, valid, invalid (Hugging Face refused it), rate_limited (with retry_after_seconds when known) or unavailable (no usable answer within 10 seconds). \
            Answers are remembered for a while, and each caller may reach Hugging Face 3 times an hour. It takes no body and changes nothing.",
        tag: Tag::Settings,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[TOKEN_PARAMETER],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "What Hugging Face says of the token.",
            content: Content::Json {
                schema: schema::<Checked>,
                example: include_str!("examples/check_hf_token.json"),
            },
        }],
    },
};

/// `POST /admin/hf/token/validate` (S-17.9).
fn validate(gate: Arc<Gate>, request: Request) -> BoxFuture<'static, Response> {
    let (parts, _) = request.into_parts();
    let token = gate
        .hf
        .token(&parts.headers, parts.extensions.get::<Credential>());
    // Routes for this computer only always know their peer.
    let caller = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V6(Ipv6Addr::UNSPECIFIED), |ConnectInfo(peer)| {
            peer.ip().to_canonical()
        });
    Box::pin(async move {
        let token = match token {
            Ok(token) => token,
            Err(error) => return error.into_response(),
        };
        let hf = &gate.hf;
        let answer = hf
            .checks
            .check(&hf.client, &hf.base_url, token, caller)
            .await;
        json(
            StatusCode::OK,
            serde_json::to_vec(&answer).unwrap_or_default(),
        )
    })
}

#[cfg(test)]
#[path = "routes-routes-tests.rs"]
mod routes_tests;
