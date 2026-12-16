use super::build;
use crate::llama::template_check::Kind;
use crate::llama::template_check::Template;
use crate::llama::words::Words;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn body(request: Value) -> Value {
    Value::Object(build(
        &object(request),
        ("the-model", None, None),
        None,
        &Words::fallback(),
    ))
}

#[test]
fn s5_13_only_the_listed_fields_go_through() {
    let request = json!({
        "model": "asked-name",
        "messages": [{"role": "user", "content": "hi"}],
        "stream": true,
        "stream_options": {"include_usage": true},
        "temperature": 0.5, "top_p": 0.9, "top_k": 40, "min_p": 0.05,
        "presence_penalty": 0.1, "frequency_penalty": 0.2,
        "tools": [{"type": "function", "function": {"name": "f", "parameters": {}}}],
        "tool_choice": "auto",
        "response_format": {"type": "json_object"},
        "max_tokens": 100,
        "seed": 7,
        "n": 1, "user": "u", "logprobs": false, "parallel_tool_calls": false,
        "cache_prompt": true, "reasoning_format": "none", "grammar": "x",
        "json_schema": {}, "ignore_eos": true, "n_probs": 2, "typical_p": 1,
        "mirostat": 2, "enable_thinking": true, "preserve_thinking": true,
        "tool_call_retry": true, "trim_context": true, "cancel_token": "c",
        "continue_final_message": true, "add_generation_prompt": false,
        "max_completion_tokens": 50, "made_up": 1,
    });
    let sent = body(request.clone());
    let mut expected = Map::new();
    expected.insert("model".to_owned(), json!("the-model"));
    for key in [
        "messages",
        "stream",
        "temperature",
        "top_p",
        "top_k",
        "min_p",
        "presence_penalty",
        "frequency_penalty",
        "tools",
        "tool_choice",
        "seed",
        "stream_options",
        "parallel_tool_calls",
    ] {
        expected.insert(key.to_owned(), request[key].clone());
    }
    // S-5.14: `max_completion_tokens` wins; S-5.15: a fixed seed; S-5.19:
    // callable tools leave a JSON reply out.
    expected.insert("max_tokens".to_owned(), json!(50));
    expected.insert("cache_prompt".to_owned(), json!(false));
    assert_eq!(sent, Value::Object(expected));
}

#[test]
fn s5_13_several_tool_calls_are_asked_for_unless_the_caller_says_otherwise() {
    // D-116: only with `tools`; the caller's true or false, else true.
    let tools = json!([{"type": "function", "function": {"name": "f", "parameters": {}}}]);
    let parallel = |request: Value| body(request).get("parallel_tool_calls").cloned();
    assert_eq!(parallel(json!({"tools": tools})), Some(json!(true)));
    for (asked, sent) in [
        (json!(true), json!(true)),
        (json!(false), json!(false)),
        (json!(null), json!(true)),
        (json!("no"), json!(true)),
        (json!(0), json!(true)),
    ] {
        assert_eq!(
            parallel(json!({"tools": tools, "parallel_tool_calls": asked})),
            Some(sent),
            "{asked}"
        );
    }
    assert_eq!(parallel(json!({"parallel_tool_calls": true})), None);
    assert_eq!(
        parallel(json!({"tools": null, "parallel_tool_calls": false})),
        None
    );
    assert_eq!(parallel(json!({})), None);
}

#[test]
fn s5_13_the_entry_s_own_parallel_tool_calls_is_used_when_the_caller_says_nothing() {
    // D-141: the caller's true or false, else the entry's own value, else
    // true; still only with `tools`.
    let tools = json!([{"type": "function", "function": {"name": "f", "parameters": {}}}]);
    let parallel = |request: Value, own: Option<bool>| {
        build(&object(request), ("m", own, None), None, &Words::fallback())
            .get("parallel_tool_calls")
            .cloned()
    };
    for (own, sent) in [(Some(false), false), (Some(true), true), (None, true)] {
        assert_eq!(
            parallel(json!({"tools": tools}), own),
            Some(json!(sent)),
            "{own:?}"
        );
        assert_eq!(
            parallel(json!({"tools": tools, "parallel_tool_calls": null}), own),
            Some(json!(sent)),
            "{own:?}"
        );
        // The caller's own value wins.
        for asked in [true, false] {
            assert_eq!(
                parallel(json!({"tools": tools, "parallel_tool_calls": asked}), own),
                Some(json!(asked)),
                "{own:?}"
            );
        }
        assert_eq!(parallel(json!({}), own), None, "{own:?}");
    }
}

#[test]
fn s5_13_nulls_are_left_out_and_stream_options_needs_stream() {
    assert_eq!(
        body(
            json!({"messages": null, "temperature": null, "stream_options": {"include_usage": true}})
        ),
        json!({"model": "the-model", "max_tokens": 32768})
    );
    assert_eq!(
        body(json!({"stream": false, "stream_options": {"include_usage": true}})),
        json!({"model": "the-model", "stream": false, "max_tokens": 32768})
    );
}

#[test]
fn s5_13_stop_repeat_penalty_and_logit_bias() {
    assert_eq!(body(json!({"stop": "END"}))["stop"], json!(["END"]));
    assert_eq!(
        body(json!({"stop": ["a", "", 3, "b"]}))["stop"],
        json!(["a", "b"])
    );
    assert!(body(json!({"stop": ["", 1]})).get("stop").is_none());
    assert!(body(json!({"stop": 5})).get("stop").is_none());
    assert_eq!(
        body(json!({"repetition_penalty": 1.1, "repeat_penalty": 1.3}))["repeat_penalty"],
        json!(1.1)
    );
    assert_eq!(
        body(json!({"repetition_penalty": null, "repeat_penalty": 1.3}))["repeat_penalty"],
        json!(1.3)
    );
    assert!(body(json!({"logit_bias": {}})).get("logit_bias").is_none());
    assert_eq!(
        body(json!({"logit_bias": {"15": -100}}))["logit_bias"],
        json!({"15": -100})
    );
}

#[test]
fn s5_16_keys_inside_fields_keep_the_callers_order() {
    let text = r#"{"model":"m","response_format":{"type":"json_schema","json_schema":{"schema":{"properties":{"reasoning":{"type":"string"},"answer":{"type":"string"},"b":1,"a":2}}}},"tools":[{"type":"function","function":{"name":"f","parameters":{"properties":{"zeta":{},"alpha":{}}}}}],"tool_choice":"none","messages":[{"role":"user","content":"x"}]}"#;
    let request: Value = serde_json::from_str(text).unwrap();
    let sent = serde_json::to_string(&body(request)).unwrap();
    for (first, second) in [
        ("\"reasoning\"", "\"answer\""),
        ("\"b\"", "\"a\""),
        ("\"zeta\"", "\"alpha\""),
    ] {
        assert!(
            sent.find(first).unwrap() < sent.find(second).unwrap(),
            "{first} before {second} in {sent}"
        );
    }
}

#[test]
fn s5_13_s6_15_chat_template_kwargs_are_changed_for_the_template() {
    let qwen3 = Template {
        kind: Kind::OnOffOnly,
        levels: Vec::new(),
        keeps_thinking: false,
        takes_tools: false,
        text: String::new(),
    };
    let request = object(json!({"chat_template_kwargs": {"enable_thinking": false, "x": 1}}));
    let sent = build(
        &request,
        ("m", None, None),
        Some(&qwen3),
        &Words::fallback(),
    );
    assert_eq!(
        sent["chat_template_kwargs"],
        json!({"x": 1, "enable_thinking": false})
    );
}

/// Spec R-7's `float_roundtrip`: every number a caller sends reaches the
/// model server as the same float, written back the same way (here 200,000
/// floats spread over every size).
#[test]
fn numbers_in_a_request_go_through_unchanged() {
    const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut state = SEED;
    // Vocabulary construction is per model, not per numeric sample.
    let words = Words::fallback();
    let mut changed = Vec::new();
    for _ in 0..200_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let number = f64::from_bits(state >> 1);
        if !number.is_finite() {
            continue;
        }
        let text = format!(
            r#"{{"model":"m","temperature":{}}}"#,
            serde_json::to_string(&number).unwrap()
        );
        let request: Value = serde_json::from_str(&text).unwrap();
        let sent = build(&object(request), ("the-model", None, None), None, &words);
        if sent["temperature"].as_f64().map(f64::to_bits) != Some(number.to_bits()) {
            changed.push(text);
        }
    }
    assert!(
        changed.is_empty(),
        "seed={SEED:#x}: {} changed, e.g. {:?}",
        changed.len(),
        changed.first()
    );
}
