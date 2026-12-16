use super::Entry;
use super::HEADER;
use super::Monitor;
use super::Status;
use super::tests::CHAT;
use super::tests::body;
use super::tests::monitor;
use axum::body::Body;
use axum::body::Bytes;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use futures_util::StreamExt as _;
use gateway_platform::Secrets;
use serde_json::Value;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
fn chat() -> serde_json::Map<String, Value> {
    body(json!({"model": "m", "messages": [{"role": "user", "content": "Hi"}]}))
}

fn json_response(status: StatusCode, value: &Value) -> Response {
    let mut response = Response::new(Body::from(value.to_string()));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, "application/json".parse().unwrap());
    response
}

/// An event stream answer giving `pieces`, `pause` before each.
fn stream_response(pieces: Vec<String>, pause: Duration) -> Response {
    let body = futures_util::stream::iter(pieces).then(move |piece| async move {
        tokio::time::sleep(pause).await;
        Ok::<_, Infallible>(Bytes::from(piece))
    });
    let mut response = Response::new(Body::from_stream(body));
    response
        .headers_mut()
        .insert(CONTENT_TYPE, "text/event-stream".parse().unwrap());
    response
}

fn event(value: &Value) -> String {
    format!("data: {value}\n\n")
}

async fn drain(response: Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

/// The row `id` as shown.
fn row(monitor: &Monitor, id: &str) -> Entry {
    monitor.one(id).unwrap().0
}

#[tokio::test]
async fn s21_24_header_on_every_recorded_reply() {
    let monitor = monitor();
    for status in [
        StatusCode::OK,
        StatusCode::NOT_FOUND,
        StatusCode::SERVICE_UNAVAILABLE,
    ] {
        let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
        let id = recording.id();
        let response = recording.reply(json_response(status, &json!({"x": 1})));
        assert_eq!(response.headers()[HEADER], id.as_str(), "{status}");
        assert_eq!(response.status(), status);
        drain(response).await;
    }
}

#[tokio::test]
async fn s21_17_stream_and_whole_reply_gathered_12000() {
    let monitor = monitor();
    // A stream passes unchanged, gathered as it goes.
    let pieces = vec![
        ": keep-alive\n\n".to_owned(),
        event(&json!({"choices": [{"delta": {"content": "Hel"}}]})),
        event(&json!({"choices": [{"delta": {"content": "lo"}, "finish_reason": "stop"}]})),
        "data: [DONE]\n\n".to_owned(),
    ];
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let sent = drain(recording.reply(stream_response(pieces.clone(), Duration::ZERO))).await;
    assert_eq!(sent, pieces.concat().into_bytes());
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!((entry.status, reply.as_str()), (Status::Completed, "Hello"));
    assert_eq!(entry.reply_preview, "Hello");
    assert_eq!(entry.stop_reason.as_deref(), Some("stop"));
    assert!(entry.finished_at.is_some());
    // A whole reply, read when it ends; past 12,000 characters, cut.
    let long = "b".repeat(13_000);
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let answer = json!({"choices": [{"message": {"content": long}, "finish_reason": "length"}],
        "usage": {"prompt_tokens": 2, "completion_tokens": 3}});
    drain(recording.reply(json_response(StatusCode::OK, &answer))).await;
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!(entry.status, Status::Completed);
    assert!(entry.reply_truncated);
    assert_eq!(reply.chars().count(), 12_000);
    assert!(reply.ends_with("bbb..."));
    assert_eq!(entry.reply_preview, format!("{}...", "b".repeat(357)));
    assert_eq!(
        (
            entry.prompt_tokens,
            entry.completion_tokens,
            entry.total_tokens
        ),
        (Some(2), Some(3), Some(5))
    );
    assert_eq!(entry.first_token_ms, None);
}

#[tokio::test]
async fn s21_18_usage_then_timings_first_token_ms() {
    let monitor = monitor();
    let arrived = Instant::now();
    let recording = monitor.start(CHAT, &chat(), true, arrived).unwrap();
    let id = recording.id();
    let pieces = vec![
        event(&json!({"choices": [{"delta": {"role": "assistant"}}]})),
        event(
            &json!({"choices": [{"delta": {"content": "x"}, "finish_reason": "stop"}],
            "timings": {"prompt_n": 5, "cache_n": 1, "predicted_n": 1, "predicted_per_second": 20.0,
                "prompt_per_second": 300.5, "predicted_ms": 50.0}}),
        ),
        "data: [DONE]\n\n".to_owned(),
    ];
    drain(recording.reply(stream_response(pieces, Duration::from_millis(60)))).await;
    let entry = row(&monitor, &id);
    // Two pauses passed before the first text.
    let first = entry.first_token_ms.unwrap();
    assert!((120..10_000).contains(&first), "{first}");
    assert!(entry.duration_ms >= first);
    assert_eq!(
        (
            entry.prompt_tokens,
            entry.completion_tokens,
            entry.total_tokens
        ),
        (Some(6), Some(1), Some(7))
    );
    assert_eq!(entry.tokens_per_second, Some(20.0));
    assert_eq!(entry.prompt_tokens_per_second, Some(300.5));
    assert_eq!(entry.decode_ms, Some(50.0));
}

#[tokio::test]
async fn s21_19_completed_error_cancelled_and_caller_gone() {
    let monitor = monitor();
    let ended = |response: Response| {
        let monitor = Arc::clone(&monitor);
        async move {
            let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
            let id = recording.id();
            drain(recording.reply(response)).await;
            let entry = row(&monitor, &id);
            (entry.status, entry.error)
        }
    };
    let error = |code: &str, message: &str| json!({"error": {"message": message, "type": "x", "code": code}});
    assert_eq!(
        ended(json_response(
            StatusCode::NOT_FOUND,
            &error("model_not_found", "No such model.")
        ))
        .await,
        (Status::Error, Some("No such model.".to_owned()))
    );
    assert_eq!(
        ended(json_response(
            StatusCode::from_u16(499).unwrap(),
            &error("request_cancelled", "Request cancelled")
        ))
        .await,
        (Status::Cancelled, Some("Request cancelled".to_owned()))
    );
    let broken = vec![
        event(&json!({"choices": [{"delta": {"content": "a"}}]})),
        event(&error("upstream_transport", "It broke.")),
    ];
    assert_eq!(
        ended(stream_response(broken, Duration::ZERO)).await,
        (Status::Error, Some("It broke.".to_owned()))
    );
    let stopped = vec![
        event(&error("request_cancelled", "Request cancelled")),
        "data: [DONE]\n\n".to_owned(),
    ];
    assert_eq!(
        ended(stream_response(stopped, Duration::ZERO)).await.0,
        Status::Cancelled
    );
    // A long error is cut at 1,000 characters.
    let (_, long) = ended(json_response(
        StatusCode::BAD_GATEWAY,
        &error("x", &"e".repeat(1500)),
    ))
    .await;
    assert_eq!(long.unwrap(), format!("{}...", "e".repeat(997)));
    // A body that breaks.
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let pieces: Vec<Result<Bytes, std::io::Error>> = vec![
        Ok(Bytes::from_static(b"{\"cho")),
        Err(std::io::Error::other("cut")),
    ];
    let response = recording.reply(Response::new(Body::from_stream(
        futures_util::stream::iter(pieces),
    )));
    assert!(
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .is_err()
    );
    assert_eq!(row(&monitor, &id).status, Status::Error);
    // The caller went away mid-reply: the body was dropped before its end.
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let mut body = recording
        .reply(stream_response(
            vec![event(&json!({"choices": [{"delta": {"content": "a"}}]})); 3],
            Duration::ZERO,
        ))
        .into_body()
        .into_data_stream();
    body.next().await.unwrap().unwrap();
    assert_eq!(row(&monitor, &id).status, Status::Running);
    drop(body);
    assert_eq!(
        (row(&monitor, &id).status, row(&monitor, &id).error),
        (Status::Cancelled, None)
    );
    // Gone before any reply: the recording itself was dropped.
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    drop(recording);
    assert_eq!(row(&monitor, &id).status, Status::Cancelled);
}

#[tokio::test]
async fn s3_15_monitor_hides_keys_by_value_and_leaves_other_text() {
    let secrets = Secrets::default();
    secrets.hide("sk-saved-provider-key-0001");
    let monitor = Arc::new(Monitor::new(true, secrets.clone()));
    let asked = body(
        json!({"messages": [{"role": "user", "content": "my key is sk-saved-provider-key-0001, token: 12"}]}),
    );
    let recording = monitor.start(CHAT, &asked, true, Instant::now()).unwrap();
    let id = recording.id();
    // A key saved after the row was recorded is hidden too.
    secrets.hide("hf_later_saved_token_abc");
    let answer = json!({"choices": [{"message": {"content": "You said sk-saved-provider-key-0001 and hf_later_saved_token_abc"}}]});
    drain(recording.reply(json_response(StatusCode::OK, &answer))).await;
    let (entry, reply, prompt) = monitor.one(&id).unwrap();
    assert_eq!(
        entry.prompt_preview,
        "user: my key is <redacted>, token: 12"
    );
    assert_eq!(reply, "You said <redacted> and <redacted>");
    assert_eq!(entry.reply_preview, reply);
    // The full prompt is hidden by the route that shows it.
    assert!(prompt.is_some());
    let failed = monitor.start(CHAT, &asked, true, Instant::now()).unwrap();
    let id = failed.id();
    let error = json!({"error": {"message": "bad key sk-saved-provider-key-0001"}});
    drain(failed.reply(json_response(StatusCode::UNAUTHORIZED, &error))).await;
    assert_eq!(
        row(&monitor, &id).error.as_deref(),
        Some("bad key <redacted>")
    );
}

#[tokio::test]
async fn s21_19_a_body_of_known_length_ends_at_its_last_byte() {
    // The server stops reading a body once its Content-Length is sent, and
    // drops it without asking for its end: the row still completes.
    let monitor = monitor();
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let text = json!({"choices": [{"message": {"content": "whole"}}]}).to_string();
    let mut response = json_response(StatusCode::OK, &json!({}));
    *response.body_mut() = Body::from(text.clone());
    response
        .headers_mut()
        .insert("content-length", text.len().into());
    let mut body = recording.reply(response).into_body().into_data_stream();
    assert_eq!(body.next().await.unwrap().unwrap(), text.as_bytes());
    drop(body);
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!((entry.status, reply.as_str()), (Status::Completed, "whole"));
}

#[tokio::test]
async fn s21_17_gathering_stops_past_the_shared_cap_and_the_reply_passes_whole() {
    use super::Limits;
    let limits = Limits {
        gathering: 4096,
        ..Limits::SPEC
    };
    let monitor = Arc::new(Monitor::new(true, Secrets::default()).with_limits(limits));
    let piece = event(&json!({"choices": [{"delta": {"content": "w".repeat(900)}}]}));
    let pieces = vec![piece; 10];
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let sent = drain(recording.reply(stream_response(pieces.clone(), Duration::ZERO))).await;
    // The caller gets the whole reply; the row stopped gathering, marked cut.
    assert_eq!(sent, pieces.concat().into_bytes());
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!(entry.status, Status::Completed);
    assert!(entry.reply_truncated);
    assert!(reply.len() < 4096, "{}", reply.len());
    // Everything held for it is given back.
    assert_eq!(monitor.gathering(), 0);
    let small = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = small.id();
    let pieces = vec![event(&json!({"choices": [{"delta": {"content": "ok"}}]}))];
    drain(small.reply(stream_response(pieces, Duration::ZERO))).await;
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!((reply.as_str(), entry.reply_truncated), ("ok", false));
    assert_eq!(monitor.gathering(), 0);
}

#[tokio::test]
async fn s21_15_model_and_stop_reason_capped_and_keys_hidden() {
    let secrets = Secrets::default();
    secrets.hide("sk-saved-provider-key-0002");
    let monitor = Arc::new(Monitor::new(true, secrets));
    let long = format!("sk-saved-provider-key-0002{}", "m".repeat(500));
    let asked = body(json!({"model": long, "messages": []}));
    let recording = monitor.start(CHAT, &asked, true, Instant::now()).unwrap();
    let id = recording.id();
    let answer = json!({"choices": [{"message": {"content": "x"}, "finish_reason": long}]});
    drain(recording.reply(json_response(StatusCode::OK, &answer))).await;
    let entry = row(&monitor, &id);
    for shown in [entry.model.unwrap(), entry.stop_reason.unwrap()] {
        assert_eq!(shown.chars().count(), 256, "{shown}");
        assert!(shown.starts_with("<redacted>mmm"), "{shown}");
        assert!(shown.ends_with("m..."), "{shown}");
    }
}

#[tokio::test]
async fn s21_18_token_sums_saturate() {
    let monitor = monitor();
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let answer = json!({"choices": [{"message": {"content": "x"}}],
        "usage": {"prompt_tokens": u64::MAX, "completion_tokens": 9},
        "timings": {"prompt_n": u64::MAX, "cache_n": 7}});
    drain(recording.reply(json_response(StatusCode::OK, &answer))).await;
    let entry = row(&monitor, &id);
    assert_eq!(entry.total_tokens, Some(u64::MAX));
    let quiet = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = quiet.id();
    let answer = json!({"choices": [{"message": {"content": "x"}}],
        "timings": {"prompt_n": u64::MAX, "cache_n": 7, "predicted_n": u64::MAX}});
    drain(quiet.reply(json_response(StatusCode::OK, &answer))).await;
    let entry = row(&monitor, &id);
    assert_eq!(entry.prompt_tokens, Some(u64::MAX));
    assert_eq!(entry.total_tokens, Some(u64::MAX));
}

#[tokio::test]
async fn s21_19_a_stream_past_done_completes_when_the_caller_leaves() {
    let monitor = monitor();
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let pieces = vec![
        event(&json!({"choices": [{"delta": {"content": "done"}}]})),
        "data: [DONE]\n\n".to_owned(),
        ": after\n\n".to_owned(),
    ];
    let mut body = recording
        .reply(stream_response(pieces, Duration::ZERO))
        .into_body()
        .into_data_stream();
    body.next().await.unwrap().unwrap();
    body.next().await.unwrap().unwrap();
    drop(body);
    let (entry, reply, _) = monitor.one(&id).unwrap();
    assert_eq!((entry.status, reply.as_str()), (Status::Completed, "done"));
}

#[tokio::test]
async fn s21_24_a_wrapped_whole_body_keeps_its_size() {
    // The server then sends Content-Length, not a chunked body (C-4.2).
    use axum::body::HttpBody as _;
    let monitor = monitor();
    for status in [StatusCode::OK, StatusCode::NOT_FOUND] {
        let answer = json!({"choices": [{"message": {"content": "sized"}}]});
        let length = u64::try_from(answer.to_string().len()).unwrap();
        let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
        let id = recording.id();
        let wrapped = recording.reply(json_response(status, &answer));
        assert_eq!(wrapped.body().size_hint().exact(), Some(length), "{status}");
        drain(wrapped).await;
        assert_ne!(row(&monitor, &id).status, Status::Running);
    }
}

#[tokio::test]
async fn s21_19_an_empty_body_ends_its_row_at_once() {
    let monitor = monitor();
    let recording = monitor.start(CHAT, &chat(), true, Instant::now()).unwrap();
    let id = recording.id();
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::BAD_GATEWAY;
    let wrapped = recording.reply(response);
    assert_eq!(row(&monitor, &id).status, Status::Error);
    drop(wrapped);
    assert_eq!(
        row(&monitor, &id).error.as_deref(),
        Some("The reply's status was 502.")
    );
}

#[tokio::test]
async fn outcome_counters_separate_client_disconnected_from_cancelled_even_when_off() {
    use super::OutcomeSnapshot;
    let error = |code: &str, message: &str| json!({"error": {"message": message, "type": "x", "code": code}});

    for enabled in [true, false] {
        let monitor = Arc::new(Monitor::new(enabled, Secrets::default()));

        // 1. Completed stream.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        drain(tracked.reply(stream_response(
            vec![
                event(&json!({"choices": [{"delta": {"content": "ok"}}]})),
                "data: [DONE]\n\n".to_owned(),
            ],
            Duration::ZERO,
        )))
        .await;

        // 2. Explicit request_cancelled error.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        drain(tracked.reply(json_response(
            StatusCode::from_u16(499).unwrap(),
            &error("request_cancelled", "Request cancelled"),
        )))
        .await;

        // 3. Upstream error.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        drain(tracked.reply(json_response(
            StatusCode::BAD_GATEWAY,
            &error("upstream_transport", "It broke."),
        )))
        .await;

        // 4. Client disconnected mid-stream.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        let mut body = tracked
            .reply(stream_response(
                vec![event(&json!({"choices": [{"delta": {"content": "a"}}]})); 3],
                Duration::ZERO,
            ))
            .into_body()
            .into_data_stream();
        body.next().await.unwrap().unwrap();
        drop(body);

        // 5. Client disconnected before response headers.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        drop(tracked);

        // 6. Responses stream ending on response.completed then dropped before TCP EOF.
        let tracked = monitor.track("/v1/responses", &chat(), true, Instant::now());
        let mut body = tracked
            .reply(stream_response(
                vec![
                    event(
                        &json!({"type": "response.completed", "response": {"status": "completed"}}),
                    ),
                    event(&json!({"type": "keepalive"})),
                ],
                Duration::ZERO,
            ))
            .into_body()
            .into_data_stream();
        body.next().await.unwrap().unwrap();
        drop(body);

        // 7. Responses stream ending on response.failed.
        let tracked = monitor.track("/v1/responses", &chat(), true, Instant::now());
        drain(tracked.reply(stream_response(
            vec![event(&json!({
                "type": "response.failed",
                "response": {"status": "failed", "error": {"code": "upstream_transport", "message": "boom"}}
            }))],
            Duration::ZERO,
        )))
        .await;

        // 8. Stream with request_cancelled followed by trailing upstream_transport keeps Cancelled.
        let tracked = monitor.track(CHAT, &chat(), true, Instant::now());
        drain(tracked.reply(stream_response(
            vec![
                event(&error("request_cancelled", "cancelled")),
                event(&error("upstream_transport", "trailing")),
                "data: [DONE]\n\n".to_owned(),
            ],
            Duration::ZERO,
        )))
        .await;

        assert_eq!(
            monitor.outcomes(),
            OutcomeSnapshot {
                completed: 2,
                error: 2,
                cancelled: 2,
                client_disconnected: 2,
            },
            "enabled={enabled}"
        );
        if !enabled {
            assert!(monitor.entries().is_empty());
        }
    }
}
