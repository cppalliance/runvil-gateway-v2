//! Loading the model a request names (S-10.2, S-10.3), before the request
//! is served: with `[local] load_on_request` on, a model that is not
//! `ready` is loaded (or its running load joined) and the request waits;
//! a model whose model server died is started again either way (S-1.17).
//! A streamed request waits inside its early stream (`early`).
//! What this leaves alone is refused by [`super::ready`] (S-10.3).

pub(super) use self::send as send_early;
use crate::chat::limits::Clock;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::llama::loads::Loads;
use crate::llama::models::Found;
use crate::llama::models::Models;
use crate::llama::models::State;
use std::sync::Arc;
/// Whether the request must first start `name`, which is `found` (`None`
/// when the states have not met it) in the library: its model server
/// `died` (S-1.17), or `load_on_request` is on and it is not ready. The
/// start-up profile's load, and its turn still to come, are never joined or
/// started by a request (S-10.3); with the setting off a load is never
/// waited for either (S-10.3).
fn needs_load(found: Option<&Found>, died: bool, load_on_request: bool) -> bool {
    if died {
        return true;
    }
    if !load_on_request {
        return false;
    }
    let Some(found) = found else {
        return true;
    };
    match found.state {
        State::Ready => false,
        State::Loading | State::Downloading => !found.started_up,
        State::Unloaded => !found.waiting,
        State::Failed => true,
    }
}

/// Whether the request must first start `name` (S-1.17, S-10.2): a model
/// server found exited is noticed first.
pub(super) fn needs(gate: &Gate, name: &str) -> bool {
    crate::llama::load::notice_if_exited(&gate.models, name);
    let died = gate.models.has_died(name);
    let on = gate.loads.loading().load_on_request;
    needs_load(gate.models.find(name).as_ref(), died, on)
}

/// Loads `name` for the request by the rules of any load (S-10.2); a failed
/// load is a failed request (S-10.28). The wait is within the first-word
/// limit counted from the request's start (`clock`, S-8.5): when it runs
/// out the answer is the 504, and the wait is dropped, so a load only this
/// request waited for is abandoned (S-1.19).
pub(super) async fn wait(loads: &Arc<Loads>, clock: &Clock, name: &str) -> Result<(), ApiError> {
    let loading = loads.start_for_request(name);
    match clock.first_by() {
        Some(by) => tokio::time::timeout_at(by, loading)
            .await
            .unwrap_or_else(|_| Err(clock.late_headers())),
        None => loading.await,
    }
}

/// The refusal for a start-up model waiting while llama.cpp is installed
/// automatically (S-13.41).
pub(super) fn installing(loads: &Loads, models: &Models, name: &str) -> Result<(), ApiError> {
    if loads.installing()
        && models
            .find(name)
            .is_some_and(|found| found.state == State::Unloaded && found.waiting)
    {
        return Err(crate::llama::loads::installing());
    }
    Ok(())
}

use crate::chat::Ask;
use crate::chat::body;
use crate::chat::completions;
use crate::chat::llama_routes;
use crate::chat::named_as;
use crate::chat::ready;
use crate::chat::stream::Shape;
use crate::chat::upstream;
use crate::library::Library;
use crate::library::hide::public_name;
use crate::llama::models::Upstream;
use crate::llama::words::Words;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
use tokio::time::Instant;
/// A request that streams, owned, so that it can wait inside a future.
#[derive(Debug)]
pub(in crate::chat) enum Held {
    /// A chat.
    Chat(Map<String, Value>),
    /// An old-style completion.
    Completions(Map<String, Value>),
    /// A `POST` to a path, on a route that streams.
    Post(&'static str, Map<String, Value>, Shape),
}

impl Held {
    /// `ask` owned, when it asks for a stream (`"stream": true` on a route
    /// that streams, S-8.2).
    pub(in crate::chat) fn of(ask: Ask<'_>) -> Option<Self> {
        let streams =
            |request: &Map<String, Value>| request.get("stream") == Some(&Value::Bool(true));
        match ask {
            Ask::Chat(request) if streams(request) => Some(Self::Chat(request.clone())),
            Ask::Completions(request) if streams(request) => {
                Some(Self::Completions(request.clone()))
            }
            Ask::Post(path, request, Some(shape)) if streams(request) => {
                Some(Self::Post(path, request.clone(), shape))
            }
            _ => None,
        }
    }

    /// The request, as the routes ask it.
    fn ask(&self) -> Ask<'_> {
        match self {
            Self::Chat(request) => Ask::Chat(request),
            Self::Completions(request) => Ask::Completions(request),
            Self::Post(path, request, shape) => Ask::Post(path, request, Some(*shape)),
        }
    }
}

/// What is sent to `name`'s model server at `upstream` for `ask` (S-4.2,
/// S-5.13): the path, and the body of a `POST`.
pub(in crate::chat) enum Sent {
    /// A `POST`.
    Post(&'static str, Map<String, Value>),
    /// A `GET`.
    Get(&'static str),
}

/// What `ask` sends to `name`'s model server `upstream`.
pub(in crate::chat) fn sent(
    models: &Models,
    name: &str,
    ask: Ask<'_>,
    (upstream, own_parallel): (&Upstream, Option<bool>),
    words: Option<&Words>,
) -> Sent {
    let started_as = crate::llama::server::server_name(name);
    let context = models
        .serving()
        .into_iter()
        .find(|(serving, ..)| serving == name)
        .and_then(|(_, context, _)| context);
    match ask {
        Ask::Chat(request) => Sent::Post(
            "/v1/chat/completions",
            body::build(
                request,
                (&started_as, own_parallel, context),
                upstream.template.as_ref(),
                words.unwrap_or(&Words::fallback()),
            ),
        ),
        Ask::Completions(request) => Sent::Post(
            completions::PATH,
            completions::body(request, &started_as, context),
        ),
        Ask::Post(path, request, _) => {
            let cleaned = body::cleaned(
                path,
                request,
                &started_as,
                words.unwrap_or(&Words::fallback()),
            );
            Sent::Post(
                path,
                cleaned.unwrap_or_else(|| llama_routes::passed(request, &started_as)),
            )
        }
        Ask::Get(path) => Sent::Get(path),
    }
}

/// The control words of the model `name` for `ask` (S-5.23), only a chat
/// (and a Messages or Responses request, S-5.32) needs them: built on the model's first chat from its file and its
/// template, then kept with its server. When the file could not be read in
/// time they are built without it and not kept.
pub(in crate::chat) async fn words_of(
    library: &Arc<Library>,
    name: &str,
    ask: Ask<'_>,
    upstream: &Upstream,
) -> Option<Arc<Words>> {
    let cleaned = matches!(ask, Ask::Post(path, ..) if body::is_cleaned(path));
    if !matches!(ask, Ask::Chat(_)) && !cleaned {
        return None;
    }
    if let Some(words) = upstream.words.get() {
        return Some(words);
    }
    let template = upstream
        .template
        .as_ref()
        .map(|template| template.text.as_str());
    match Arc::clone(library).control_source(name).await {
        Ok(source) => Some(
            upstream
                .words
                .get_or_build(|| Words::of(source.as_ref(), template)),
        ),
        Err(_) => Some(Arc::new(Words::of(None, template))),
    }
}

/// The answer to `held`, which names the model `name` that must first be
/// loaded: an early stream (S-8.2) whose future loads it and then asks its
/// model server. The first-word clock started at `started`; the wait is
/// dropped with the stream, so a load only this request waited for is
/// abandoned (S-1.19).
pub(in crate::chat) async fn send(
    gate: &Gate,
    name: &str,
    held: Held,
    started: Instant,
) -> Result<Response, ApiError> {
    let shown = public_name(name);
    let reach = format!("llama-server for model {shown}");
    let clock = Clock::start(gate.chat.limits(), started);
    let shape = held.ask().shape().unwrap_or(Shape::Chat);
    let (loads, models): (Arc<Loads>, Models) = (Arc::clone(&gate.loads), gate.models.clone());
    let library = Arc::clone(&gate.library);
    let client = gate.chat.client.clone();
    let (owned, waited) = (name.to_owned(), clock.clone());
    let fetching = async move {
        let fetched = async {
            wait(&loads, &waited, &owned).await?;
            self::installing(&loads, &models, &owned)?;
            let (upstream, own_parallel) = ready(&models, &owned)?;
            let words = words_of(&library, &owned, held.ask(), &upstream).await;
            let (request, chat) = match sent(
                &models,
                &owned,
                held.ask(),
                (&upstream, own_parallel),
                words.as_deref(),
            ) {
                Sent::Post(path, body) => (
                    upstream::post_to(&client, &upstream, path, &body),
                    upstream::is_chat(path),
                ),
                Sent::Get(path) => (upstream::get_to(&client, &upstream, path), false),
            };
            let request = request.bearer_auth(&upstream.key);
            upstream::within(upstream::fetch_now(request, shown, chat), waited.clone()).await
        }
        .await;
        fetched.map_err(|error| named_as(error, &owned))
    };
    upstream::relay_reply(fetching, (true, shape), clock, reach).await
}

#[cfg(test)]
#[path = "on_request-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "on_request-early-tests.rs"]
mod early_tests;
