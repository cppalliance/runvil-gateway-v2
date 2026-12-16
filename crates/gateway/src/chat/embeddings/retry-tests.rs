//! S-15.34: inputs too long are shortened and sent again. The model server
//! is a stand-in that counts a text's tokens as its characters plus two
//! (a start token 1000 and an end token 1001) and a list's as its length.

use crate::chat::fake_server::Answer;
use crate::chat::fake_server::Log;
use crate::chat::fake_server::SERVER_KEY;
use crate::chat::fake_server::Seen;
use crate::chat::fake_server::asked;
use crate::chat::fake_server::gate_with;
use crate::chat::fake_server::json_reply;
use crate::chat::fake_server::model_server;
use crate::chat::fake_server::text;
use crate::http::AppState;
use crate::http::tests::call;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::ModelKind;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
const START: u64 = 1000;
const END: u64 = 1001;

/// The items of an `input` as the model server sees them.
fn items(input: &Value) -> Vec<Value> {
    match input {
        Value::Array(list) if list.iter().all(Value::is_number) => vec![input.clone()],
        Value::Array(list) => list.clone(),
        other => vec![other.clone()],
    }
}

fn count(item: &Value) -> usize {
    match item {
        Value::String(text) => text.chars().count() + 2,
        Value::Array(tokens) => tokens.len(),
        _ => 0,
    }
}

/// The stand-in's `/tokenize`.
fn tokenize(body: &Value) -> axum::response::Response {
    let mut tokens: Vec<u64> = body["content"]
        .as_str()
        .unwrap()
        .chars()
        .map(|c| u64::from(u32::from(c)))
        .collect();
    if body["add_special"] == true {
        tokens.insert(0, START);
        tokens.push(END);
    }
    json_reply(200, &json!({"tokens": tokens}))
}

/// A model server that refuses a request with `refuse(call, longest)`
/// (status and message) and answers 200 when it gives `None`; `/tokenize`
/// is the stand-in's own unless `tokenizer` answers.
async fn server(
    refuse: impl Fn(usize, usize) -> Option<(u16, String)> + Send + Sync + 'static,
    tokenizer: Option<Answer>,
) -> (u16, Log) {
    let calls = AtomicUsize::new(0);
    let answer: Answer = Arc::new(move |_, path, body| {
        if path == "/tokenize" {
            return match &tokenizer {
                Some(own) => own("POST", path, body),
                None => tokenize(body),
            };
        }
        let call = calls.fetch_add(1, Ordering::SeqCst);
        let all = items(&body["input"]);
        let longest = all.iter().map(count).max().unwrap_or(0);
        if let Some((status, message)) = refuse(call, longest) {
            json_reply(
                status,
                &json!({"error": {"code": status, "message": message, "type": "invalid_request_error"}}),
            )
        } else {
            let data: Vec<Value> = all
                    .iter()
                    .enumerate()
                    .map(|(index, _)| json!({"object": "embedding", "index": index, "embedding": [0.1, 0.2, 0.3]}))
                    .collect();
            json_reply(
                200,
                &json!({"object": "list", "data": data, "usage": {"prompt_tokens": longest, "total_tokens": longest}}),
            )
        }
    });
    model_server(answer).await
}

fn batch(n: usize, limit: usize) -> String {
    format!(
        "input ({n} tokens) is too large to process. increase the physical batch size (current batch size: {limit})"
    )
}

fn context(n: usize, limit: usize) -> String {
    format!("input ({n} tokens) is larger than the max context size ({limit} tokens)")
}

fn available(n: usize, limit: usize) -> String {
    format!("request ({n} tokens) exceeds the available context size ({limit} tokens)")
}

fn gate_on(port: u16) -> Arc<AppState> {
    let gate = gate_with(&[("emb", Some(port))], &[], &[]);
    let listing = Listing {
        context: Some(512),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields {
            kind: ModelKind::Embedding,
            ..Fields::default()
        },
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port,
        key: SERVER_KEY.to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(gate.models.ready("emb", listing, upstream));
    gate
}

async fn ask(gate: &Arc<AppState>, body: &Value) -> (u16, Value) {
    let mut body = body.clone();
    body["model"] = json!("emb");
    let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
    let answer = call(gate, request).await;
    let status = answer.status().as_u16();
    (status, serde_json::from_str(&text(answer).await).unwrap())
}

/// What `log` holds for the route and for `/tokenize`.
fn split(log: &Log) -> (Vec<Seen>, Vec<Seen>) {
    let all = log.lock().unwrap().clone();
    let (tokenized, embedded): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|seen| seen.target == "/tokenize");
    (embedded, tokenized)
}

/// The tokens of `text` as the stand-in makes them, between the specials.
fn cut(text: &str, kept: usize) -> Value {
    let mut tokens = vec![json!(START)];
    tokens.extend(text.chars().take(kept).map(|c| json!(u32::from(c))));
    tokens.push(json!(END));
    json!(tokens)
}

const LONG: &str = "héllo wörld and more";

#[tokio::test]
async fn s15_34_text_too_long_is_tokenized_cut_to_the_limit_and_sent_again() {
    let (port, log) = server(|call, n| (call == 0).then(|| (400, batch(n, 10))), None).await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG, "truncate": true})).await;
    assert_eq!(status, 200, "{body}");
    let (embedded, tokenized) = split(&log);
    assert_eq!(embedded.len(), 2);
    // The retry holds the special tokens around the first 8 plain ones, as
    // one item of tokens, and not the Gateway's `truncate`.
    assert_eq!(embedded[1].json()["input"], cut(LONG, 8));
    assert!(embedded[1].json().get("truncate").is_none());
    assert_eq!(embedded[0].json()["input"], json!(LONG));
    // Tokenized with the special tokens, then without.
    let asked: Vec<Value> = tokenized.iter().map(Seen::json).collect();
    assert_eq!(
        asked,
        [
            json!({"content": LONG, "add_special": true}),
            json!({"content": LONG, "add_special": false})
        ]
    );
    // The answer's usage is the last try's.
    assert_eq!(body["usage"]["prompt_tokens"], 10);
}

#[tokio::test]
async fn s15_34_the_default_is_to_shorten_and_a_missing_truncate_counts_as_true() {
    let (port, log) = server(|call, n| (call == 0).then(|| (400, batch(n, 10))), None).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 200);
    assert_eq!(split(&log).0.len(), 2);
}

#[tokio::test]
async fn s15_34_short_ascii_text_and_token_lists_are_kept_and_only_the_long_item_is_cut() {
    let (port, log) = server(|call, n| (call == 0).then(|| (400, context(n, 20))), None).await;
    let gate = gate_on(port);
    let input = json!(["short", LONG, [1, 2, 3]]);
    let (status, body) = ask(&gate, &json!({"input": input})).await;
    assert_eq!(status, 200, "{body}");
    let (embedded, tokenized) = split(&log);
    assert_eq!(
        embedded[1].json()["input"],
        json!(["short", cut(LONG, 18), [1, 2, 3]])
    );
    // "short" (5 + 8 is at most 20) was never tokenized.
    assert_eq!(tokenized.len(), 2);
}

#[tokio::test]
async fn s15_34_ascii_text_longer_than_the_limit_less_eight_is_tokenized_too() {
    let text = "abcdefghijklmnopqrstuvwxyz";
    let (port, log) = server(|call, n| (call == 0).then(|| (400, batch(n, 10))), None).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": text})).await;
    assert_eq!(status, 200);
    let (embedded, tokenized) = split(&log);
    assert_eq!(embedded[1].json()["input"], cut(text, 8));
    assert_eq!(tokenized.len(), 2);
}

#[tokio::test]
async fn s15_34_text_within_the_limit_once_tokenized_is_kept_as_text() {
    // 4 characters are 6 tokens with the specials; the limit is 6, so the
    // text is tokenized (4 + 8 is over 6) and kept as it was.
    let (port, log) = server(|call, _| (call == 0).then(|| (500, batch(99, 6))), None).await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": ["abcd", LONG]})).await;
    assert_eq!(status, 200, "{body}");
    let (embedded, _) = split(&log);
    assert_eq!(embedded[1].json()["input"], json!(["abcd", cut(LONG, 4)]));
}

#[tokio::test]
async fn s15_34_a_refusal_with_status_500_is_shortened_too() {
    let (port, log) = server(|call, n| (call == 0).then(|| (500, available(n, 11))), None).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 200);
    // `available` gives the limit less one: 10, so 8 plain tokens.
    assert_eq!(split(&log).0[1].json()["input"], cut(LONG, 8));
}

#[tokio::test]
async fn s15_34_each_retry_uses_the_smallest_limit_seen_and_tokenizing_is_remembered() {
    let (port, log) = server(
        |call, n| match call {
            0 => Some((400, context(n, 20))),
            1 => Some((400, available(n, 12))),
            _ => None,
        },
        None,
    )
    .await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 200, "{body}");
    let (embedded, tokenized) = split(&log);
    assert_eq!(embedded.len(), 3);
    // Cut from the original text each time: 20, then min(20, 12 - 1).
    assert_eq!(embedded[1].json()["input"], cut(LONG, 18));
    assert_eq!(embedded[2].json()["input"], cut(LONG, 9));
    assert_eq!(tokenized.len(), 2, "remembered across retries");
}

#[tokio::test]
async fn s15_34_at_most_two_retries_then_the_refusal_comes_as_it_came() {
    let (port, log) = server(|_, n| Some((400, context(n, 20))), None).await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 400);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("larger than the max context size (20 tokens)")
    );
    assert_eq!(split(&log).0.len(), 3);
}

#[tokio::test]
async fn s15_34_with_truncate_false_the_refusal_comes_as_it_came() {
    let (port, log) = server(|_, n| Some((400, batch(n, 10))), None).await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG, "truncate": false})).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["message"], batch(22, 10));
    let (embedded, tokenized) = split(&log);
    assert_eq!(embedded.len(), 1);
    assert!(tokenized.is_empty());
}

#[tokio::test]
async fn s15_34_when_nothing_can_be_cut_the_refusal_comes_as_it_came() {
    let (port, log) = server(|_, n| Some((400, batch(n, 5))), None).await;
    let gate = gate_on(port);
    // Token lists are kept, and a refusal of another kind is no reason.
    for input in [
        json!([1, 2, 3, 4, 5, 6, 7, 8]),
        json!([[1, 2, 3, 4, 5, 6, 7]]),
    ] {
        let (status, _) = ask(&gate, &json!({"input": input})).await;
        assert_eq!(status, 400);
    }
    let (embedded, tokenized) = split(&log);
    assert_eq!((embedded.len(), tokenized.len()), (2, 0));
    // A refusal the Gateway does not know is passed on, nothing tokenized.
    let (port, log) = server(
        |_, _| Some((400, "something else is wrong".to_owned())),
        None,
    )
    .await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(
        (status, body["error"]["message"].as_str()),
        (400, Some("something else is wrong"))
    );
    assert_eq!(split(&log).0.len(), 1);
}

#[tokio::test]
async fn s15_34_a_failed_tokenize_call_leaves_the_refusal_as_it_came() {
    let tokenizer: Answer = Arc::new(|_, _, _| json_reply(500, &json!({"error": "no"})));
    let (port, log) = server(|_, n| Some((400, batch(n, 10))), Some(tokenizer)).await;
    let gate = gate_on(port);
    let (status, body) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["message"], batch(22, 10));
    assert_eq!(split(&log).0.len(), 1);
}

#[tokio::test]
async fn s15_34_plain_tokens_not_found_among_the_full_ones_or_no_room_beside_the_specials_cut_nothing()
 {
    // The plain tokens are not inside the full ones.
    let tokenizer: Answer = Arc::new(|_, _, body| {
        let tokens: Vec<u64> = if body["add_special"] == true {
            (1..=12).collect()
        } else {
            vec![99]
        };
        json_reply(200, &json!({"tokens": tokens}))
    });
    let (port, log) = server(|_, n| Some((400, batch(n, 10))), Some(tokenizer)).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 400);
    assert_eq!(split(&log).0.len(), 1);
    // The limit is not larger than the number of special tokens.
    let (port, log) = server(|_, n| Some((400, batch(n, 2))), None).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 400);
    assert_eq!(split(&log).0.len(), 1);
}

#[tokio::test]
async fn s15_34_a_request_counts_in_progress_until_its_last_retry_ends() {
    let (port, _) = server(|call, n| (call == 0).then(|| (400, batch(n, 10))), None).await;
    let gate = gate_on(port);
    let (status, _) = ask(&gate, &json!({"input": LONG})).await;
    assert_eq!(status, 200);
    assert_eq!(gate.models.answering(), 0);
}
