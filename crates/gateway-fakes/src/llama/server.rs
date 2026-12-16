//! The fake llama-server's routes.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header;
use axum::response::Response;
use serde_json::json;
use tokio::sync::mpsc;

use super::args::Args;
use super::control::Start;
use super::formats::Format;
use super::{LOAD_RELEASE_FILE, RELEASE_FILE};
use super::{chat, routes};
use crate::http::{Received, json, say, say_err};

/// What one serving start was given.
#[derive(Debug)]
pub(super) struct Setup {
    /// Its command line.
    pub(super) args: Args,
    /// How it behaves.
    pub(super) start: Start,
    /// The `LLAMA_API_KEY` it was given.
    pub(super) api_key: Option<String>,
    /// The state folder.
    pub(super) state_dir: PathBuf,
    /// Its start number.
    pub(super) run: usize,
}

/// What the routes share.
#[derive(Debug)]
pub(super) struct Shared {
    pub(super) setup: Setup,
    /// The port it listens on.
    pub(super) port: u16,
    /// When it becomes ready; never when `None`.
    ready_at: Option<Instant>,
    /// Whether a load held until released has been released (or was never
    /// held).
    load_released: AtomicBool,
    /// Asks the program to exit at once with the code sent.
    crash: mpsc::UnboundedSender<u8>,
    /// The tokens its chats read and wrote, for `/metrics`.
    pub(super) counts: Counts,
}

/// What `/metrics` counts: the prompt tokens read and the tokens written by
/// the chats answered so far (one decode call per token written).
#[derive(Debug, Default)]
pub(super) struct Counts {
    prompt: AtomicU64,
    predicted: AtomicU64,
}

impl Counts {
    /// A chat read `prompt` tokens and wrote `predicted`.
    pub(super) fn add(&self, prompt: u64, predicted: u64) {
        self.prompt.fetch_add(prompt, Ordering::Relaxed);
        self.predicted.fetch_add(predicted, Ordering::Relaxed);
    }
}

impl Shared {
    fn ready(&self) -> bool {
        if self.load_released.load(Ordering::Relaxed) {
            return self.ready_at.is_some_and(|at| Instant::now() >= at);
        }
        let released = !self.setup.start.load_until_released
            || self.setup.state_dir.join(LOAD_RELEASE_FILE).exists();
        if released {
            self.load_released.store(true, Ordering::Relaxed);
        }
        released && self.ready_at.is_some_and(|at| Instant::now() >= at)
    }

    /// Waits until the test creates the release file.
    pub(super) async fn wait_for_release(&self) {
        let release = self.setup.state_dir.join(RELEASE_FILE);
        while !release.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Makes the program exit with `code`, breaking every connection, and
    /// never returns.
    pub(super) async fn crash(&self, code: u8) {
        // Let what was already sent go out first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        say_err("fake-llama-server: crashing in the middle of a reply, as told");
        let _ = self.crash.send(code);
        std::future::pending::<()>().await;
    }
}

/// Serves until a crash is asked for or listening fails; returns the exit
/// code.
pub(super) async fn serve(setup: Setup) -> u8 {
    let host = setup
        .args
        .host
        .clone()
        .unwrap_or_else(|| "127.0.0.1".to_owned());
    let port = setup.args.port.unwrap_or(8080);
    let listener = match tokio::net::TcpListener::bind((host.as_str(), port)).await {
        Ok(listener) => listener,
        Err(error) => {
            say_err(&format!(
                "start: couldn't bind HTTP server socket, hostname: {host}, port: {port}: {error}"
            ));
            return 1;
        }
    };
    let port = listener.local_addr().map_or(port, |address| address.port());
    let ready_at = (!setup.start.never_ready)
        .then(|| Instant::now() + Duration::from_millis(setup.start.load_ms));
    let quiet = setup.start.quiet_load;
    let (crash, mut crashed) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        setup,
        port,
        ready_at,
        load_released: AtomicBool::new(false),
        crash,
        counts: Counts::default(),
    });
    tokio::spawn(report_loading(Arc::clone(&shared), host, quiet));
    if let Some(ms) = shared.setup.start.exit_after_ready_ms {
        tokio::spawn(exit_after_ready(Arc::clone(&shared), ms));
    }
    let app = Router::new().fallback(route).with_state(shared);
    tokio::select! {
        served = axum::serve(listener, app) => {
            if let Err(error) = served {
                say_err(&format!("fake-llama-server: {error}"));
            }
            1
        }
        code = crashed.recv() => code.unwrap_or(1),
    }
}

/// Prints a progress line every 100 ms while loading (unless quiet), then
/// the real program's "listening" line once ready.
async fn report_loading(shared: Arc<Shared>, host: String, quiet: bool) {
    let mut tick = 0u64;
    while !shared.ready() {
        if !quiet {
            say(&format!("load_tensors: loading model tensors, step {tick}"));
        }
        tick += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    say(&format!(
        "main: server is listening on http://{host}:{} - starting the main loop",
        shared.port
    ));
}

/// Waits until ready, then `ms` milliseconds, then exits with
/// [`super::CRASH_CODE`] (a model server that dies while ready).
async fn exit_after_ready(shared: Arc<Shared>, ms: u64) {
    while !shared.ready() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(ms)).await;
    say_err("fake-llama-server: exiting while ready, as told");
    let _ = shared.crash.send(super::CRASH_CODE);
}

/// llama-server's error body.
fn error(status: u16, kind: &str, message: &str) -> Response {
    json(
        status,
        &json!({"error": {"code": status, "message": message, "type": kind}}),
    )
}

/// Every request: recorded first, then answered.
async fn route(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let received = Received::read(request).await;
    received.record(&shared.setup.state_dir, shared.port, Some(shared.setup.run));
    let path = received.path.trim_end_matches('/').to_owned();
    if matches!(path.as_str(), "/health" | "/v1/health") {
        return if shared.ready() {
            json(200, &json!({"status": "ok"}))
        } else {
            error(503, "unavailable_error", "Loading model")
        };
    }
    if let Some(key) = &shared.setup.api_key {
        let expected = format!("Bearer {key}");
        if received.header(header::AUTHORIZATION) != Some(expected.as_str()) {
            return error(401, "authentication_error", "Invalid API Key");
        }
    }
    if !shared.ready() {
        return error(503, "unavailable_error", "Loading model");
    }
    if let Some(told) = shared.setup.start.errors.get(&path) {
        return json(told.status, &json!({"error": told.error}));
    }
    match (received.method.as_str(), path.as_str()) {
        ("GET", "/props") if shared.setup.start.props_error => {
            error(500, "server_error", "props failed, as told")
        }
        ("GET", "/props") => props(&shared),
        ("GET", "/metrics") => metrics(&shared),
        ("POST", "/apply-template") => routes::apply_template(&shared, &received),
        ("POST", "/tokenize") => routes::tokenize(&received),
        ("POST", "/detokenize") => routes::detokenize(&received),
        ("GET", "/slots") => slots(&shared),
        ("GET", "/v1/models" | "/models") => models(&shared),
        ("POST", "/v1/chat/completions" | "/chat/completions") => {
            chat::answer_chat(&shared, &received, Format::Chat).await
        }
        ("POST", "/v1/completions" | "/completions") => {
            chat::answer_chat(&shared, &received, Format::Completion).await
        }
        ("POST", "/v1/responses" | "/responses") => {
            chat::answer_chat(&shared, &received, Format::Responses).await
        }
        ("POST", "/v1/messages") => chat::answer_chat(&shared, &received, Format::Messages).await,
        ("POST", "/v1/embeddings") => routes::embeddings(&shared, &received),
        ("POST", "/v1/rerank") => routes::rerank(&shared, &received),
        ("POST", "/v1/messages/count_tokens") => routes::count_messages(&received),
        _ => error(404, "not_found_error", "File Not Found"),
    }
}

/// The context size: `-c` when given, else the control file's.
pub(super) fn context(shared: &Shared) -> u32 {
    shared
        .setup
        .args
        .ctx_size
        .filter(|size| *size > 0)
        .unwrap_or(shared.setup.start.context)
}

/// `/props`; a context of 0 leaves `n_ctx` out.
fn props(shared: &Shared) -> Response {
    let args = &shared.setup.args;
    let settings = match context(shared) {
        0 => json!({"params": {}}),
        n_ctx => json!({"n_ctx": n_ctx, "params": {}}),
    };
    json(
        200,
        &json!({
            "default_generation_settings": settings,
            "total_slots": args.parallel.unwrap_or(1),
            "model_alias": args.model_name(),
            "model_path": args.model.clone().unwrap_or_default(),
            "chat_template": shared.setup.start.chat_template,
            "modalities": {"vision": false, "audio": false},
            "build_info": "b1-fake",
            "ui": {"theme": "fake"},
            "cors_proxy_enabled": false,
            "endpoint_props": true,
            "endpoint_slots": true,
            "endpoint_metrics": true,
        }),
    )
}

fn models(shared: &Shared) -> Response {
    json(
        200,
        &json!({
            "object": "list",
            "data": [{
                "id": shared.setup.args.model_name(),
                "object": "model",
                "created": 0,
                "owned_by": "llamacpp",
                "meta": {"n_ctx_train": context(shared)},
            }],
        }),
    )
}

/// `/metrics` as llama-server writes it: nothing ever runs or
/// waits between two chats, and each word written counts as one decode call.
fn metrics(shared: &Shared) -> Response {
    let prompt = shared.counts.prompt.load(Ordering::Relaxed);
    let predicted = shared.counts.predicted.load(Ordering::Relaxed);
    let text = format!(
        "# HELP llamacpp:prompt_tokens_total Number of prompt tokens processed.
         # TYPE llamacpp:prompt_tokens_total counter
         llamacpp:prompt_tokens_total {prompt}
         llamacpp:tokens_predicted_total {predicted}
         llamacpp:n_decode_total {predicted}
         llamacpp:requests_processing 0
         llamacpp:requests_deferred 0
"
    );
    Response::builder()
        .status(200)
        .header(header::CONTENT_TYPE, "text/plain; version=0.0.4")
        .body(axum::body::Body::from(text))
        .unwrap_or_default()
}

/// `/slots`: every slot idle.
fn slots(shared: &Shared) -> Response {
    let count = shared.setup.args.parallel.unwrap_or(1);
    let slots: Vec<_> = (0..count)
        .map(|id| json!({"id": id, "is_processing": false, "next_token": [{"n_decoded": 0}]}))
        .collect();
    json(200, &json!(slots))
}
