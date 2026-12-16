//! The fake online provider (`fake-provider`): an OpenAI-style server that
//! the Gateway reaches through an `[[endpoint]]`.
//!
//! Started by a test with `--root <folder> [--port <port>]`. The settings
//! file `<folder>/fake-provider.json` ([`ProviderConfig`]), read at every
//! request, chooses the reply. `POST <any>/chat/completions` answers a chat
//! completion whose `model` is the request's and whose text is `reply`;
//! with `"stream": true`, an event stream of one chunk and `data: [DONE]`.
//! The answer waits `delay_ms` first. With `redirect_elsewhere`, the first
//! address answers 307 to the same path on a second port (another place),
//! which answers normally. [`Rule`]s give any other status, such as a rate
//! limit with `Retry-After`. Every request is recorded in
//! `<folder>/requests.jsonl`, with its port, before it is answered.
//!
//! `POST <any>/completions` and `POST <any>/responses` answer in OpenAI's
//! old-style completions and Responses shapes (`provider/openai.rs`).
//!
//! `POST <any>/messages` answers as Anthropic does ([`AnthropicConfig`],
//! chosen by `anthropic` in the settings file), and
//! `POST <any>/messages/count_tokens` with `{"input_tokens": <its
//! input_tokens>}`.
//!
//! `POST <any>/models/<model>:generateContent` and
//! `:streamGenerateContent` answer as Google's Gemini API does
//! ([`GeminiConfig`], chosen by `gemini` in the settings file).
//!
//! `GET <any>/web/search` answers as Brave Search does, with the results
//! chosen by `search` ([`SearchConfig`]), and refuses a `count` above 20.

mod anthropic;
mod gemini;
mod openai;
mod pacing;
mod search;

pub use anthropic::{AnthropicConfig, FakeToolUse};
pub use gemini::GeminiConfig;
pub use search::{SearchConfig, brave_result};

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::FakeError;
use crate::http::{Received, WebArgs, answer, json as json_answer, rule_answer};
use crate::rule::{Rule, RuleCounts};

/// The settings file's name, in the root folder.
pub const CONFIG_FILE: &str = "fake-provider.json";

/// The fake provider's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderConfig {
    /// The reply's text; `Hello.` when empty.
    pub reply: String,
    /// Wait this long before answering.
    pub delay_ms: u64,
    /// Answer on the first address with a 307 to the second.
    pub redirect_elsewhere: bool,
    /// Chosen answers, checked before anything else, in order.
    pub rules: Vec<Rule>,
    /// Send the chosen answers' bodies in pieces, with no `Content-Length`.
    pub rules_unsized: bool,
    /// What `POST <any>/messages` answers (Anthropic's format).
    pub anthropic: AnthropicConfig,
    /// What Gemini's `generateContent` addresses answer.
    pub gemini: GeminiConfig,
    /// What `GET <any>/web/search` answers (Brave Search's shape).
    pub search: SearchConfig,
}

/// What the routes share.
#[derive(Debug)]
struct Shared {
    root: PathBuf,
    port: u16,
    other_port: u16,
    rules: RuleCounts,
}

/// The program's entry point; `args` is its command line without its name.
pub fn main(args: impl Iterator<Item = OsString>) -> ExitCode {
    crate::http::run_web("fake-provider", args, app)
}

/// Writes the settings file in `root`.
///
/// # Errors
///
/// When it cannot be written.
pub fn write_config(root: &Path, config: &ProviderConfig) -> Result<(), FakeError> {
    crate::write_json(&root.join(CONFIG_FILE), config)
}

fn app(args: WebArgs) -> (Router, Router) {
    let shared = Arc::new(Shared {
        root: args.root,
        port: args.port,
        other_port: args.file_port,
        rules: RuleCounts::default(),
    });
    let first = Arc::clone(&shared);
    (
        Router::new().fallback(move |request: Request| route(first, request, true)),
        Router::new().fallback(other).with_state(shared),
    )
}

async fn other(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    route(shared, request, false).await
}

async fn route(shared: Arc<Shared>, request: Request, first: bool) -> Response {
    let received = Received::read(request).await;
    let port = if first {
        shared.port
    } else {
        shared.other_port
    };
    received.record(&shared.root, port, None);
    let config: ProviderConfig = match crate::read_json_or_default(&shared.root.join(CONFIG_FILE)) {
        Ok(config) => config,
        Err(error) => return answer(500, &[], format!("fake-provider: {error}")),
    };
    if config.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(config.delay_ms)).await;
    }
    if first && config.redirect_elsewhere {
        let location = format!("http://127.0.0.1:{}{}", shared.other_port, received.path);
        return answer(307, &[("location", &location)], "");
    }
    if let Some(rule) = shared
        .rules
        .pick(&config.rules, &received.method, &received.path)
    {
        if config.rules_unsized {
            return crate::http::unsized_answer(&rule);
        }
        return rule_answer(&rule);
    }
    if search::asked(&received) {
        return search::answer(&config.search, &received);
    }
    if gemini::asked(&received) {
        return gemini::answer_content(&config.gemini, &received);
    }
    if received.method == "POST" && received.path.ends_with("/messages/count_tokens") {
        return json_answer(200, &json!({"input_tokens": config.anthropic.input_tokens}));
    }
    if received.method == "POST" && received.path.ends_with("/messages") {
        let body: Value = serde_json::from_slice(&received.body).unwrap_or(Value::Null);
        return anthropic::answer_messages(&config.anthropic, &body);
    }
    let body: Value = serde_json::from_slice(&received.body).unwrap_or(Value::Null);
    let reply = if config.reply.is_empty() {
        "Hello.".to_owned()
    } else {
        config.reply
    };
    if let Some(route) = openai::Route::of(&received.path).filter(|_| received.method == "POST") {
        return openai::answer_route(route, &body, &reply);
    }
    if received.method != "POST" || !received.path.ends_with("/chat/completions") {
        return answer(404, &[], "not found");
    }
    let model = body.get("model").cloned().unwrap_or(Value::Null);
    if body.get("stream") == Some(&Value::Bool(true)) {
        let chunk = json!({"id": "fake-1", "object": "chat.completion.chunk", "model": model,
            "choices": [{"index": 0, "delta": {"content": reply}, "finish_reason": "stop"}]});
        return answer(
            200,
            &[
                ("content-type", "text/event-stream"),
                ("x-provider-own", "1"),
            ],
            format!("data: {chunk}\n\ndata: [DONE]\n\n"),
        );
    }
    let mut response = json_answer(
        200,
        &json!({"id": "fake-1", "object": "chat.completion", "created": 1, "model": model,
            "choices": [{"index": 0, "message": {"role": "assistant", "content": reply},
                "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}}),
    );
    response
        .headers_mut()
        .insert("x-provider-own", axum::http::HeaderValue::from_static("1"));
    response
}
