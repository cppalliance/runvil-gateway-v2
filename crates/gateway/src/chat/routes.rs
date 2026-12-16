//! The routes the chat area signs up: `POST /v1/chat/completions`, its
//! token count, and the model server's own routes.
//! Old-style completions and Responses sign up in `completions/routes.rs`
//! and `responses/routes.rs`.

use crate::http::AppState;
use crate::http::registry::Access;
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
use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use gateway_secrets::Scope;
use linkme::distributed_slice;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static COMPLETIONS: Route = Route {
    method: "POST",
    pattern: "/v1/chat/completions",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: completions,
    lists_problems: false,
    doc: Operation {
        id: "create_chat_completion",
        description: "Sends a chat to a local model in OpenAI's chat completions shape and gives its reply, whole or, with `stream` true, as server-sent events. \
            The model named in `model` must be loaded and ready; this call never loads one, and a model still loading gets a refusal. \
            The request and reply are OpenAI's shapes, cleaned up for the model server, so only their main fields are described here. \
            To load a model first, use load_model.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: include_str!("examples/create_chat_completion-request.json"),
        }),
        answers: &[
            Answer {
                status: 200,
                description: "The model's reply, whole.",
                content: Content::Json {
                    schema: schema::<Map<String, Value>>,
                    example: include_str!("examples/create_chat_completion.json"),
                },
            },
            Answer {
                status: 200,
                description: "The model's reply as server-sent events, when `stream` is true.",
                content: Content::Text {
                    media: "text/event-stream",
                    example: "data: {\"object\":\"chat.completion.chunk\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hello.\"}}]}\n\ndata: [DONE]\n\n",
                },
            },
        ],
    },
};

/// `POST /v1/chat/completions`: reads the body and relays it to a model
/// server ([`super::completions()`]).
fn completions(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::completions(&gate, request).await })
}

/// The `model` query parameter of `/props`, `/metrics` and `/slots`.
const MODEL_QUERY: Parameter = Parameter {
    name: "model",
    description: "The model, by its exact or public name; without it, the only model a request could name, else the only one loaded.",
    required: false,
    schema: schema::<String>,
    example: "qwen3-8b",
};

/// What `/props` answers.
const PROPS_ANSWERS: &[Answer] = &[Answer {
    status: 200,
    description: "The model server's details, changed for the Gateway: the model's name in place of its file, the Gateway's version as `build_info`.",
    content: Content::Json {
        schema: schema::<Map<String, Value>>,
        example: r#"{"default_generation_settings": {"n_ctx": 32768}, "total_slots": 1, "model_path": "qwen3-8b", "chat_template": "", "endpoint_props": false, "endpoint_slots": true, "endpoint_metrics": true, "build_info": "runvil-gateway/0.1.0"}"#,
    },
}];

/// What `/metrics` answers.
const METRICS_ANSWERS: &[Answer] = &[Answer {
    status: 200,
    description: "The model server's statistics, as it gives them.",
    content: Content::Text {
        media: "text/plain",
        example: "llamacpp:prompt_tokens_total 120\nllamacpp:tokens_predicted_total 48\n",
    },
}];

/// What `/slots` answers.
const SLOTS_ANSWERS: &[Answer] = &[Answer {
    status: 200,
    description: "The model server's request slots, as it gives them.",
    content: Content::Json {
        schema: schema::<Value>,
        example: r#"[{"id": 0, "is_processing": false}]"#,
    },
}];

/// A read of the model server's own with `id`, `description`, the
/// `model` query parameter and `answers`.
const fn read(
    id: &'static str,
    description: &'static str,
    answers: &'static [Answer],
) -> Operation {
    Operation {
        id,
        description,
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[MODEL_QUERY],
        headers: &[],
        body: None,
        answers,
    }
}

/// A body route of the model server's own with `id`, `description`, its
/// body's example and `answers`.
const fn posted(
    id: &'static str,
    description: &'static str,
    example: &'static str,
    answers: &'static [Answer],
) -> Operation {
    Operation {
        id,
        description,
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example,
        }),
        answers,
    }
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static COUNT_TOKENS: Route = Route {
    method: "POST",
    pattern: "/v1/chat/completions/count_tokens",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: count_tokens,
    lists_problems: false,
    doc: posted(
        "count_chat_tokens",
        "Counts the prompt tokens an OpenAI-style chat would use on a loaded local model, with that model's own chat template and tokenizer. \
            It loads, switches and queues nothing: the model named in `model` when it is loaded, else the only one loaded. \
            Chats holding pictures, sound or video cannot be counted. It changes nothing.",
        r#"{"model": "qwen3-8b", "messages": [{"role": "user", "content": "Hello"}]}"#,
        &[Answer {
            status: 200,
            description: "The number of prompt tokens, and the model that counted them.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"input_tokens": 9, "model": "qwen3-8b"}"#,
            },
        }],
    ),
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static TOKENIZE: Route = Route {
    method: "POST",
    pattern: "/tokenize",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: tokenize,
    lists_problems: false,
    doc: posted(
        "tokenize",
        "Turns text into a local model's tokens with its model server's own tokenizer, in llama-server's shapes. \
            The model is the one named in `model`, else the only one a request could name; it must be loaded. It changes nothing.",
        r#"{"model": "qwen3-8b", "content": "hello"}"#,
        &[Answer {
            status: 200,
            description: "The tokens, as the model server gives them.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"tokens": [14990]}"#,
            },
        }],
    ),
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static DETOKENIZE: Route = Route {
    method: "POST",
    pattern: "/detokenize",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: detokenize,
    lists_problems: false,
    doc: posted(
        "detokenize",
        "Turns a local model's tokens back into text with its model server's own tokenizer, in llama-server's shapes. \
            The model is chosen as for tokenize. It changes nothing.",
        r#"{"model": "qwen3-8b", "tokens": [14990]}"#,
        &[Answer {
            status: 200,
            description: "The text, as the model server gives it.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"content": "hello"}"#,
            },
        }],
    ),
};

/// `/props`' description.
const PROPS_TEXT: &str = "Gives a local model's details from its model server, in llama-server's shape, changed for the Gateway: no file path, nothing of the model server's own page. \
    The model must be loaded. It changes nothing.";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PROPS: Route = Route {
    method: "GET",
    pattern: "/props",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: props,
    lists_problems: false,
    doc: read("get_props", PROPS_TEXT, PROPS_ANSWERS),
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static PROPS_SLASH: Route = Route {
    method: "GET",
    pattern: "/props/",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: props,
    lists_problems: false,
    doc: read(
        "get_props_with_slash",
        "The same as get_props, for callers that add a trailing slash. It changes nothing. Prefer get_props.",
        PROPS_ANSWERS,
    ),
};

/// `/metrics`' description.
const METRICS_TEXT: &str = "Gives a loaded local model's statistics from its model server, in Prometheus text, as it gives them. \
    The model is the loaded one named in `model` (also by alias), else the only one loaded; none is ever loaded for it. It changes nothing.";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static METRICS: Route = Route {
    method: "GET",
    pattern: "/metrics",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: metrics,
    lists_problems: false,
    doc: read("get_metrics", METRICS_TEXT, METRICS_ANSWERS),
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static METRICS_SLASH: Route = Route {
    method: "GET",
    pattern: "/metrics/",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: metrics,
    lists_problems: false,
    doc: read(
        "get_metrics_with_slash",
        "The same as get_metrics, for callers that add a trailing slash. It changes nothing. Prefer get_metrics.",
        METRICS_ANSWERS,
    ),
};

/// `/slots`' description.
const SLOTS_TEXT: &str = "Gives a loaded local model's request slots from its model server, in llama-server's shape, as it gives them. \
    The model is chosen as for get_metrics; none is ever loaded for it. It changes nothing.";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SLOTS: Route = Route {
    method: "GET",
    pattern: "/slots",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: slots,
    lists_problems: false,
    doc: read("get_slots", SLOTS_TEXT, SLOTS_ANSWERS),
};

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static SLOTS_SLASH: Route = Route {
    method: "GET",
    pattern: "/slots/",
    access: Access::KeyOrCookie,
    scope: Scope::Read,
    handler: slots,
    lists_problems: false,
    doc: read(
        "get_slots_with_slash",
        "The same as get_slots, for callers that add a trailing slash. It changes nothing. Prefer get_slots.",
        SLOTS_ANSWERS,
    ),
};

/// `POST /v1/chat/completions/count_tokens` ([`super::count`]).
fn count_tokens(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::count::count_tokens(&gate, request).await })
}

/// `POST /tokenize` ([`super::llama_routes`]).
fn tokenize(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        crate::chat::llama_routes::tokenizer(&gate, request, crate::chat::llama_routes::TOKENIZE)
            .await
    })
}

/// `POST /detokenize` ([`super::llama_routes`]).
fn detokenize(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(
        async move { crate::chat::llama_routes::tokenizer(&gate, request, "/detokenize").await },
    )
}

/// `GET /props` ([`super::llama_props`]).
fn props(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::llama_props::props(&gate, request).await })
}

/// `GET /metrics` ([`super::llama_routes`]).
fn metrics(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::llama_routes::statistics(&gate, request, "/metrics").await })
}

/// `GET /slots` ([`super::llama_routes`]).
fn slots(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::llama_routes::statistics(&gate, request, "/slots").await })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static OLD_COMPLETIONS: Route = Route {
    method: "POST",
    pattern: "/v1/completions",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: old_completions,
    lists_problems: false,
    doc: Operation {
        id: "create_completion",
        description: "Sends a prompt to a model in OpenAI's old-style completions shape and gives the text it writes, whole or, with `stream` true, as server-sent events. \
            A local model named in `model` must be loaded and ready; this call never loads one. Without `max_tokens`, the reply may run to the model's whole context. \
            The request and reply are OpenAI's shapes, so only their main fields are described here.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "qwen3-8b", "prompt": "Once upon a time", "max_tokens": 32}"#,
        }),
        answers: &[
            Answer {
                status: 200,
                description: "The text the model wrote, whole.",
                content: Content::Json {
                    schema: schema::<Map<String, Value>>,
                    example: r#"{"id": "cmpl-1", "object": "text_completion", "model": "qwen3-8b", "choices": [{"index": 0, "text": " there was a fox.", "finish_reason": "stop"}]}"#,
                },
            },
            Answer {
                status: 200,
                description: "The text as server-sent events, when `stream` is true.",
                content: Content::Text {
                    media: "text/event-stream",
                    example: "data: {\"id\":\"cmpl-1\",\"object\":\"text_completion\",\"choices\":[{\"index\":0,\"text\":\" there\"}]}\n\ndata: [DONE]\n\n",
                },
            },
        ],
    },
};

/// `POST /v1/completions` ([`super::answer`], through the request monitor).
fn old_completions(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        crate::chat::monitored(&gate, request, crate::chat::Round::Completions).await
    })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static EMBEDDINGS: Route = Route {
    method: "POST",
    pattern: "/v1/embeddings",
    access: Access::KeyOrCookie,
    // A model request: a read key may make it.
    scope: Scope::Read,
    handler: embeddings,
    lists_problems: false,
    doc: Operation {
        id: "create_embeddings",
        description: "Turns text into vectors in OpenAI's embeddings shape. Only models that make embeddings answer: name one in `model`, or leave it out for the first loaded embedding model. \
            `input` is a text, a list of texts or token lists; `encoding_format` is `float` (the default) or `base64`; `dimensions`, when given, must be the width the model makes. \
            Needs the key or the sign-in cookie.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "bge-small-en-v1.5", "input": ["first text", "second text"]}"#,
        }),
        answers: &[Answer {
            status: 200,
            description: "One vector for each input, in order.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"object": "list", "model": "bge-small-en-v1.5", "data": [{"object": "embedding", "index": 0, "embedding": [0.01, -0.02, 0.03]}], "usage": {"prompt_tokens": 2, "total_tokens": 2}}"#,
            },
        }],
    },
};

/// `POST /v1/embeddings` (`super::handle`).
fn embeddings(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::embeddings::handle(&gate, request).await })
}

/// The route's path.
pub(in crate::chat) const PATH: &str = "/v1/messages";

/// The token count's path.
pub(in crate::chat) const COUNT_PATH: &str = "/v1/messages/count_tokens";

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static MESSAGES: Route = Route {
    method: "POST",
    pattern: "/v1/messages",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: messages,
    lists_problems: false,
    doc: Operation {
        id: "create_message",
        description: "Sends a request to a model in Anthropic's Messages shape (the one Claude Code uses) and gives its message, whole or, with `stream` true, as server-sent events. \
            A local model named in `model` must be loaded and ready; this call never loads one. Errors come in Anthropic's shape. \
            The request and reply are Anthropic's shapes, so only their main fields are described here.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "qwen3-8b", "max_tokens": 256, "messages": [{"role": "user", "content": "Hello"}]}"#,
        }),
        answers: &[
            Answer {
                status: 200,
                description: "The model's message, whole.",
                content: Content::Json {
                    schema: schema::<Map<String, Value>>,
                    example: r#"{"id": "msg_1", "type": "message", "role": "assistant", "model": "qwen3-8b", "content": [{"type": "text", "text": "Hello."}], "stop_reason": "end_turn"}"#,
                },
            },
            Answer {
                status: 200,
                description: "The message as server-sent events, when `stream` is true.",
                content: Content::Text {
                    media: "text/event-stream",
                    example: "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello.\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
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
static MESSAGES_COUNT_TOKENS: Route = Route {
    method: "POST",
    pattern: "/v1/messages/count_tokens",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: messages_count_tokens,
    lists_problems: false,
    doc: Operation {
        id: "count_message_tokens",
        description: "Counts the input tokens an Anthropic Messages request would use, with the model's own counting. \
            A local model named in `model` must be loaded and ready; this call never loads one, and picture links are never fetched. It changes nothing.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "qwen3-8b", "messages": [{"role": "user", "content": "Hello"}]}"#,
        }),
        answers: &[Answer {
            status: 200,
            description: "The number of input tokens.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"input_tokens": 9}"#,
            },
        }],
    },
};

/// `POST /v1/messages` ([`super::answer`], through the request monitor).
fn messages(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(
        async move { crate::chat::monitored(&gate, request, crate::chat::Round::Messages).await },
    )
}

/// `POST /v1/messages/count_tokens` (`super::count_tokens`).
fn messages_count_tokens(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::messages::count_tokens(&gate, request).await })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static RERANK: Route = Route {
    method: "POST",
    pattern: "/v1/rerank",
    access: Access::KeyOrCookie,
    // A model request: a read key may make it.
    scope: Scope::Read,
    handler: rerank,
    lists_problems: false,
    doc: Operation {
        id: "create_rerank",
        description: "Scores documents against a query in the rerank shape of llama-server, Jina and Cohere. Only models of kind `classifier` answer. \
            `model`, `query` and `documents` (a list of texts) are needed; `top_n`, when given, is a whole number from 0 up. Other fields go to the model unchanged. \
            Needs the key or the sign-in cookie.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "bge-reranker-v2-m3", "query": "which is a fruit?", "documents": ["a car", "an apple", "a road"], "top_n": 2}"#,
        }),
        answers: &[Answer {
            status: 200,
            description: "The results, each with its document's `index` and `relevance_score`, as the model server ordered them.",
            content: Content::Json {
                schema: schema::<Map<String, Value>>,
                example: r#"{"model": "bge-reranker-v2-m3", "results": [{"index": 1, "relevance_score": 0.97}, {"index": 0, "relevance_score": 0.02}], "usage": {"prompt_tokens": 20, "total_tokens": 20}}"#,
            },
        }],
    },
};

/// `POST /v1/rerank` (`super::handle`).
fn rerank(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::rerank::handle(&gate, request).await })
}

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static RESPONSES: Route = Route {
    method: "POST",
    pattern: "/v1/responses",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: responses,
    lists_problems: false,
    doc: Operation {
        id: "create_response",
        description: "Sends a request to a model in OpenAI's Responses shape (the one Codex uses) and gives its response, whole or, with `stream` true, as server-sent events. \
            A local model named in `model` must be loaded and ready; this call never loads one. The whole conversation goes in `input`: earlier responses are not kept. \
            The request and reply are OpenAI's shapes, so only their main fields are described here.",
        tag: Tag::Serving,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<Map<String, Value>>,
            example: r#"{"model": "qwen3-8b", "input": "Hello", "store": false}"#,
        }),
        answers: &[
            Answer {
                status: 200,
                description: "The model's response, whole.",
                content: Content::Json {
                    schema: schema::<Map<String, Value>>,
                    example: r#"{"id": "resp_1", "object": "response", "status": "completed", "model": "qwen3-8b", "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Hello."}]}]}"#,
                },
            },
            Answer {
                status: 200,
                description: "The response as server-sent events, when `stream` is true.",
                content: Content::Text {
                    media: "text/event-stream",
                    example: "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello.\"}\n\nevent: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\"}}\n\n",
                },
            },
        ],
    },
};

/// `POST /v1/responses` ([`super::answer`], through the request monitor).
fn responses(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(
        async move { crate::chat::monitored(&gate, request, crate::chat::Round::Responses).await },
    )
}

use gateway_providers::SearchReply as Reply;
use schemars::JsonSchema;
use serde::Deserialize;

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static WEB_SEARCH: Route = Route {
    method: "POST",
    pattern: "/v1/tools/web_search",
    access: Access::KeyOrLoopbackTrust,
    scope: Scope::None,
    handler: web_search,
    lists_problems: false,
    doc: Operation {
        id: "web_search",
        description: "Searches the web through the search provider set up in `[tools.web_search]` (Brave Search) and gives back its results, cleaned: markup and tracking parameters removed, broken links dropped, at most a few results per site. \
            Options left out take the configured defaults; `count` is held to the configured most. \
            Without a `[tools.web_search]` section it answers 404 `not_found`, and with no key for the provider 503 `upstream_unavailable`. \
            Each call asks the provider once and uses the owner's search quota; it is given up after 25 seconds.",
        tag: Tag::Search,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: Some(RequestBody {
            schema: schema::<SearchRequest>,
            example: include_str!("examples/web_search-request.json"),
        }),
        answers: &[Answer {
            status: 200,
            description: "The cleaned results.",
            content: Content::Json {
                schema: schema::<Reply>,
                example: include_str!("examples/web_search.json"),
            },
        }],
    },
};

/// A search, for the OpenAPI document only: the route checks the
/// body itself (`super::request`), so its refusals keep the spec's words.
#[derive(Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "only its shape is used; the route reads the body itself"
)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "WebSearchRequest", description = "A web search (C-6.1).")]
pub(in crate::chat) struct SearchRequest {
    /// What to search for: 1 to 512 characters once trimmed.
    pub(in crate::chat) query: String,
    /// How many results; left out, the configured default; held to 1 to
    /// the configured most.
    pub(in crate::chat) count: Option<f64>,
    /// How recent: `pd`, `pw`, `pm`, `py` or `YYYY-MM-DDtoYYYY-MM-DD`.
    pub(in crate::chat) freshness: Option<String>,
    /// A country, two letters.
    pub(in crate::chat) country: Option<String>,
    /// A language, two or three letters.
    pub(in crate::chat) search_lang: Option<String>,
    /// `off`, `moderate` or `strict`.
    pub(in crate::chat) safesearch: Option<String>,
    /// Only results from these domains or their subdomains.
    pub(in crate::chat) include_domains: Option<Vec<String>>,
    /// No results from these domains or their subdomains.
    pub(in crate::chat) exclude_domains: Option<Vec<String>>,
}

/// `POST /v1/tools/web_search` (`super::route::search`).
fn web_search(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move { crate::chat::web_search::search(&gate.chat.search, request).await })
}

#[cfg(test)]
mod routes_tests {
    use super::SearchRequest;

    #[test]
    fn c6_1_the_documented_example_is_a_search_request() {
        let example: SearchRequest =
            serde_json::from_str(include_str!("examples/web_search-request.json")).unwrap();
        assert_eq!(example.query, "rust release notes");
    }
}
