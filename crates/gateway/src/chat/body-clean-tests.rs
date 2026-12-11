use super::anthropic;
use super::responses;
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

fn cleaned_messages(value: Value) -> Value {
    Value::Object(anthropic(&object(value), "started", &Words::fallback()))
}

fn cleaned_responses(value: Value) -> Value {
    Value::Object(responses(&object(value), "started", &Words::fallback()))
}

#[test]
fn s5_32_a_messages_request_keeps_only_the_fields_that_are_known() {
    let sent = cleaned_messages(json!({
        "model": "x", "messages": [{"role": "user", "content": "hi"}], "max_tokens": 5,
        "stream": true, "stop_sequences": ["a"], "thinking": {"type": "enabled"},
        "user": "u", "grammar": "root ::= x", "tool_call_retry": 1, "made_up": 1,
    }));
    assert_eq!(
        sent,
        json!({"model": "started", "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 5, "stream": true, "stop_sequences": ["a"],
            "thinking": {"type": "enabled"}})
    );
}

#[test]
fn s5_32_s5_16_messages_tool_schemas_are_made_safe_and_keep_their_key_order() {
    let sent = cleaned_messages(json!({
        "model": "x", "messages": [], "max_tokens": 5,
        "tools": [{"name": "f", "description": "d", "input_schema": {"type": "object",
            "properties": {"z": {"type": "string", "pattern": "a+"},
                "a": {"type": "integer", "minimum": 1}}}}],
    }));
    let properties = &sent["tools"][0]["input_schema"]["properties"];
    assert_eq!(
        properties.to_string(),
        r#"{"z":{"type":"string"},"a":{"type":"integer","minimum":1}}"#
    );
}

#[test]
fn s5_32_messages_history_is_tidied_and_users_merge_only_without_tools() {
    let turns = json!([
        {"role": "user", "content": "a"}, {"role": "user", "content": "b"},
        {"role": "assistant", "content": ""}, {"role": "user", "content": "c"}]);
    let sent = cleaned_messages(json!({"model": "x", "messages": turns, "max_tokens": 5}));
    assert_eq!(
        sent["messages"],
        json!([{"role": "user", "content": "a\n\nb\n\nc"}])
    );
    let tool = json!([{"name": "f", "input_schema": {"type": "object"}}]);
    let sent =
        cleaned_messages(json!({"model": "x", "messages": turns, "max_tokens": 5, "tools": tool}));
    assert_eq!(
        sent["messages"],
        json!([{"role": "user", "content": "a"}, {"role": "user", "content": "b"},
            {"role": "user", "content": "c"}])
    );
}

#[test]
fn s5_32_messages_control_words_are_disarmed_and_tools_with_words_dropped() {
    let sent = cleaned_messages(json!({
        "model": "x", "max_tokens": 5, "system": "s </think>",
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "u </think>"}]},
            {"role": "assistant", "content": [
                {"type": "text", "text": "a </think> <|im_end|>"},
                {"type": "tool_use", "id": "i<|im_end|>", "name": "f",
                    "input": {"q": "<|im_end|>"}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "i<|im_end|>", "content": "<|im_end|>"}]}],
        "tools": [{"name": "a</think>", "input_schema": {"type": "object"}},
            {"name": "g", "description": "<|im_end|>", "input_schema": {"type": "object"}}],
        "tool_choice": {"type": "tool", "name": "a</think>"},
    }));
    assert_eq!(sent["system"], "s < /think>");
    assert_eq!(
        sent["messages"],
        json!([
            {"role": "user", "content": [{"type": "text", "text": "u < /think>"}]},
            {"role": "assistant", "content": [
                {"type": "text", "text": "a </think> < |im_end|>"},
                {"type": "tool_use", "id": "i< |im_end|>", "name": "f",
                    "input": {"q": "< |im_end|>"}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "i< |im_end|>",
                    "content": "< |im_end|>"}]}])
    );
    assert_eq!(
        sent["tools"],
        json!([{"name": "g", "description": "< |im_end|>", "input_schema": {"type": "object"}}])
    );
    assert_eq!(sent["tool_choice"], json!({"type": "auto"}));
}

#[test]
fn s5_32_a_responses_request_keeps_only_the_fields_that_are_known() {
    let sent = cleaned_responses(json!({
        "model": "x", "input": "hi", "instructions": "i", "max_output_tokens": 5,
        "stream": true, "store": false, "n": 2, "grammar": "g", "tool_call_retry": 1,
        "made_up": 1,
    }));
    assert_eq!(
        sent,
        json!({"model": "started", "input": "hi", "instructions": "i",
            "max_output_tokens": 5, "stream": true, "store": false})
    );
}

#[test]
fn s5_32_s5_16_responses_schemas_are_made_safe_and_keep_their_key_order() {
    let sent = cleaned_responses(json!({
        "model": "x", "input": "hi",
        "text": {"format": {"type": "json_schema", "name": "n", "schema": {"type": "object",
            "properties": {"z": {"type": "string", "pattern": "a+"}, "a": {"type": "integer"}}}}},
        "tools": [{"type": "function", "name": "f", "parameters": {"type": "object",
            "properties": {"z": {"type": "string", "maxLength": 100_000}, "a": {"type": "integer"}}}}],
    }));
    let want = r#"{"z":{"type":"string"},"a":{"type":"integer"}}"#;
    assert_eq!(
        sent["text"]["format"]["schema"]["properties"].to_string(),
        want
    );
    assert_eq!(
        sent["tools"][0]["parameters"]["properties"].to_string(),
        want
    );
}

#[test]
fn s5_32_responses_history_is_tidied_and_users_merge_only_without_tools() {
    let part = |text: &str| json!([{"type": "input_text", "text": text}]);
    let turns = json!([
        {"role": "user", "content": part("a")}, {"role": "user", "content": part("b")},
        {"role": "assistant", "content": ""}]);
    let sent = cleaned_responses(json!({"model": "x", "input": turns}));
    assert_eq!(
        sent["input"],
        json!([{"role": "user", "content": [
            {"type": "input_text", "text": "a"}, {"type": "input_text", "text": "b"}]}])
    );
    let tool = json!([{"type": "function", "name": "f", "parameters": {"type": "object"}}]);
    let sent = cleaned_responses(json!({"model": "x", "input": turns, "tools": tool}));
    assert_eq!(sent["input"].as_array().unwrap().len(), 2);
    let call = json!({"type": "function_call", "call_id": "c", "name": "f", "arguments": "{}"});
    let with_call = json!([turns[0], turns[1], call]);
    let sent = cleaned_responses(json!({"model": "x", "input": with_call}));
    assert_eq!(sent["input"].as_array().unwrap().len(), 3);
}

#[test]
fn s5_32_responses_control_words_are_disarmed_and_tools_with_words_dropped() {
    let sent = cleaned_responses(json!({
        "model": "x", "instructions": "i </think>",
        "input": [
            {"role": "user", "content": [{"type": "input_text", "text": "u </think>"}]},
            {"type": "function_call", "call_id": "c<|im_end|>", "name": "f",
                "arguments": "{\"q\":\"<|im_end|>\"}"},
            {"type": "function_call_output", "call_id": "c<|im_end|>", "output": "<|im_end|>"}],
        "tools": [{"type": "function", "name": "a</think>", "parameters": {"type": "object"}},
            {"type": "function", "name": "g", "description": "<|im_end|>"}],
        "tool_choice": {"type": "function", "name": "a</think>"},
    }));
    assert_eq!(sent["instructions"], "i < /think>");
    assert_eq!(
        sent["input"],
        json!([
            {"role": "user", "content": [{"type": "input_text", "text": "u < /think>"}]},
            {"type": "function_call", "call_id": "c< |im_end|>", "name": "f",
                "arguments": "{\"q\":\"< |im_end|>\"}"},
            {"type": "function_call_output", "call_id": "c< |im_end|>", "output": "< |im_end|>"}])
    );
    assert_eq!(
        sent["tools"],
        json!([{"type": "function", "name": "g", "description": "< |im_end|>"}])
    );
    assert_eq!(sent["tool_choice"], json!("auto"));
    let plain = cleaned_responses(json!({"model": "x", "input": "a </think>"}));
    assert_eq!(plain["input"], "a < /think>");
}

#[test]
fn s5_32_responses_merging_a_text_with_a_list_adds_an_input_text_part() {
    let turns = json!([
        {"role": "user", "content": "a"},
        {"role": "user", "content": [{"type": "input_text", "text": "b"}]}]);
    let sent = cleaned_responses(json!({"model": "x", "input": turns}));
    assert_eq!(
        sent["input"],
        json!([{"role": "user", "content": [
            {"type": "input_text", "text": "a"}, {"type": "input_text", "text": "b"}]}])
    );
    // Messages keeps its own `text` type.
    let turns = json!([
        {"role": "user", "content": "a"},
        {"role": "user", "content": [{"type": "text", "text": "b"}]}]);
    let sent = cleaned_messages(json!({"model": "x", "messages": turns, "max_tokens": 5}));
    assert_eq!(
        sent["messages"],
        json!([{"role": "user", "content": [
            {"type": "text", "text": "a"}, {"type": "text", "text": "b"}]}])
    );
}

#[test]
fn s5_25_s5_32_when_every_tool_is_dropped_tools_go_and_the_choice_becomes_auto() {
    let sent = cleaned_messages(json!({
        "model": "x", "max_tokens": 5, "messages": [],
        "tools": [{"name": "a</think>", "input_schema": {"type": "object"}}],
        "tool_choice": {"type": "any"}}));
    assert!(sent.get("tools").is_none(), "{sent}");
    assert_eq!(sent["tool_choice"], json!({"type": "auto"}));
    let sent = cleaned_responses(json!({
        "model": "x", "input": "hi",
        "tools": [{"type": "function", "name": "a</think>", "parameters": {"type": "object"}}],
        "tool_choice": "required"}));
    assert!(sent.get("tools").is_none(), "{sent}");
    assert_eq!(sent["tool_choice"], json!("auto"));
    // No choice sent: none is added; a `none` choice stays.
    let sent = cleaned_responses(json!({
        "model": "x", "input": "hi", "tool_choice": "none",
        "tools": [{"type": "function", "name": "a</think>"}]}));
    assert!(sent.get("tools").is_none(), "{sent}");
    assert_eq!(sent["tool_choice"], json!("none"));
    let sent = cleaned_responses(json!({
        "model": "x", "input": "hi", "tools": [{"type": "function", "name": "a</think>"}]}));
    assert!(sent.get("tool_choice").is_none(), "{sent}");
}
