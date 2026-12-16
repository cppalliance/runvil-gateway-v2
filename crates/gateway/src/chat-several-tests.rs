//! Several answers through the real route table (S-5.27 to S-5.29).

use super::combine;
use super::fake_server::asked;
use super::fake_server::error;
use super::fake_server::gate_with;
use super::fake_server::json_reply;
use super::fake_server::model_server;
use super::fake_server::text;
use super::seed_of;
use crate::http::tests::call;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
#[test]
fn s5_28_answer_seeds_count_up_modulo_the_random_value() {
    let seeds = |seed: Value| -> Vec<Value> { (0..3).map(|i| seed_of(&seed, i)).collect() };
    assert_eq!(seeds(json!(7)), [json!(7), json!(8), json!(9)]);
    assert_eq!(
        seeds(json!(-5)),
        [
            json!(-5),
            json!(4_294_967_292_u64),
            json!(4_294_967_293_u64)
        ]
    );
    // "Random" stays random for every answer.
    assert_eq!(seeds(json!(-1)), [json!(-1), json!(-1), json!(-1)]);
    let max = json!(4_294_967_295_u64);
    assert_eq!(seeds(max.clone()), [max.clone(), max.clone(), max]);
    // A whole float is read as its number; the value wraps at 4294967295.
    assert_eq!(seed_of(&json!(4_294_967_294_u64), 1), json!(0));
}

fn one(content: &str, prompt: u64, completion: u64) -> Value {
    json!({"id": "c1", "object": "chat.completion", "model": "m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content},
            "finish_reason": "stop"}],
        "usage": {"prompt_tokens": prompt, "completion_tokens": completion,
            "total_tokens": prompt + completion, "prompt_tokens_details": {"cached_tokens": 3}},
        "timings": {"predicted_n": completion}})
}

#[test]
fn s5_29_the_combined_reply_joins_choices_and_adds_usage() {
    let joined = combine(&[one("a", 10, 2), one("b", 10, 3), one("c", 0, 4)]).unwrap();
    let choices = joined["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 3);
    for (i, choice) in choices.iter().enumerate() {
        assert_eq!(choice["index"], i);
    }
    assert_eq!(choices[2]["message"]["content"], "c");
    assert_eq!(
        joined["usage"],
        json!({"prompt_tokens": 10, "completion_tokens": 9, "total_tokens": 19,
            "prompt_tokens_details": {"cached_tokens": 3}})
    );
    assert!(joined.get("timings").is_none());
    assert_eq!(joined["id"], "c1");
    // An answer without a choice cannot be joined.
    assert!(combine(&[one("a", 1, 1), json!({"choices": []})]).is_none());
}

fn chat(extra: &Value) -> String {
    let mut body = json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]});
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    body.to_string()
}

#[tokio::test]
async fn s5_27_s5_28_s5_29_n_answers_are_asked_one_by_one_and_joined() {
    let (port, log) = model_server(Arc::new(|_, _, body| {
        let seed = body["seed"].as_i64().unwrap_or(0);
        json_reply(200, &one(&format!("answer {seed}"), 5, 2))
    }))
    .await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = chat(&json!({"n": 3, "seed": 7}));
    let answer = call(
        &gate,
        asked("POST", "/v1/chat/completions", Some(&body), true),
    )
    .await;
    assert_eq!(answer.status(), 200);
    let reply: Value = serde_json::from_str(&text(answer).await).unwrap();
    let said: Vec<&str> = reply["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["message"]["content"].as_str().unwrap())
        .collect();
    assert_eq!(said, ["answer 7", "answer 8", "answer 9"]);
    assert_eq!(reply["usage"]["completion_tokens"], 6);
    assert_eq!(reply["usage"]["prompt_tokens"], 5);
    let seen: Vec<Value> = log
        .lock()
        .unwrap()
        .iter()
        .map(super::fake_server::Seen::json)
        .collect();
    assert_eq!(seen.len(), 3);
    for (i, sent) in seen.iter().enumerate() {
        assert!(sent.get("n").is_none(), "{sent}");
        assert_eq!(sent["seed"], 7 + i64::try_from(i).unwrap());
        assert_eq!(sent["cache_prompt"], false);
    }
    assert_eq!(gate.models.answering(), 0);
}

#[tokio::test]
async fn s5_27_n_of_one_is_one_ordinary_request_and_no_seed_stays_none() {
    let (port, log) = model_server(Arc::new(|_, _, _| json_reply(200, &one("x", 1, 1)))).await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    for n in [json!(1), json!(2)] {
        let body = chat(&json!({"n": n}));
        let answer = call(
            &gate,
            asked("POST", "/v1/chat/completions", Some(&body), true),
        )
        .await;
        assert_eq!(answer.status(), 200);
    }
    let seen = log.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|s| s.json().get("seed").is_none()));
}

#[tokio::test]
async fn s5_30_an_error_to_a_later_answer_is_the_whole_reply() {
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (port, log) = model_server(Arc::new(move |_, _, _| {
        if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            json_reply(
                500,
                &json!({"error": {"code": 500, "message": "boom", "type": "server_error"}}),
            )
        } else {
            json_reply(200, &one("x", 1, 1))
        }
    }))
    .await;
    let gate = gate_with(&[("m", Some(port))], &[], &[]);
    let body = chat(&json!({"n": 4}));
    let answer = call(
        &gate,
        asked("POST", "/v1/chat/completions", Some(&body), true),
    )
    .await;
    assert_eq!(error(answer).await.0, 500);
    // No further answer was asked for after the error.
    assert_eq!(log.lock().unwrap().len(), 2);
    assert_eq!(gate.models.answering(), 0);
}
