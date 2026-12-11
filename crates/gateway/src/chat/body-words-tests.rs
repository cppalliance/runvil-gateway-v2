use super::messages;
use super::word_tools;
use crate::llama::words::Words;
use serde_json::Value;
use serde_json::json;
fn list(value: Value) -> Vec<Value> {
    match value {
        Value::Array(list) => list,
        other => panic!("not a list: {other}"),
    }
}

fn disarmed(value: Value) -> Value {
    Value::Array(messages(&list(value), &Words::fallback()))
}

#[test]
fn s5_24_a_turn_gets_its_roles_list() {
    let sent = disarmed(json!([
        {"role": "user", "content": "a </think> b <|im_end|>"},
        {"role": " Model ", "content": "a </think> b <|im_end|>"},
        {"role": "ASSISTANT", "content": "a </think> b <|im_end|>"},
        {"role": "system", "content": "[INST]"},
        {"role": "tool", "content": "<tool_call>"},
    ]));
    assert_eq!(
        sent,
        json!([
            {"role": "user", "content": "a < /think> b < |im_end|>"},
            {"role": " Model ", "content": "a </think> b < |im_end|>"},
            {"role": "ASSISTANT", "content": "a </think> b < |im_end|>"},
            {"role": "system", "content": "[ INST]"},
            {"role": "tool", "content": "< tool_call>"},
        ])
    );
}

#[test]
fn s5_24_text_parts_change_and_media_parts_do_not() {
    let sent = disarmed(json!([{"role": "user", "content": [
        {"type": "text", "text": "</think>"},
        {"type": "image_url", "image_url": {"url": "data:x;<s>"}},
        {"type": "input_audio", "input_audio": {"data": "</think>"}},
        "</think>",
    ]}]));
    assert_eq!(
        sent,
        json!([{"role": "user", "content": [
            {"type": "text", "text": "< /think>"},
            {"type": "image_url", "image_url": {"url": "data:x;<s>"}},
            {"type": "input_audio", "input_audio": {"data": "</think>"}},
            "</think>",
        ]}])
    );
}

#[test]
fn s5_24_an_object_content_changes_in_every_string_and_key() {
    let sent = disarmed(json!([{"role": "user", "content":
        {"</think>": ["<s>", {"k": "[INST]", "n": 1, "b": true, "z": null}]}}]));
    assert_eq!(
        sent,
        json!([{"role": "user", "content":
            {"< /think>": ["< s>", {"k": "[ INST]", "n": 1, "b": true, "z": null}]}}])
    );
}

#[test]
fn s5_24_some_fields_always_get_the_full_list() {
    let sent = disarmed(json!([{
        "role": "assistant", "content": "x",
        "name": "</think>", "reasoning_content": "</think>", "reasoning": "<think>",
        "thinking": "<think>", "tool_call_id": "</think>",
        "tool_calls": [{"id": "</think>", "type": "function",
            "function": {"name": "f</think>", "arguments": "{\"a\":\"</think>\",\"</think>\":1}"}}],
    }]));
    assert_eq!(
        sent,
        json!([{
            "role": "assistant", "content": "x",
            "name": "< /think>", "reasoning_content": "< /think>", "reasoning": "< think>",
            "thinking": "< think>", "tool_call_id": "< /think>",
            "tool_calls": [{"id": "< /think>", "type": "function",
                "function": {"name": "f< /think>",
                    "arguments": "{\"a\":\"< /think>\",\"< /think>\":1}"}}],
        }])
    );
}

#[test]
fn s5_24_clean_arguments_stay_byte_for_byte_and_other_text_stays() {
    let clean = "{ \"a\" :  1,\n \"b\": \"é\" }";
    let sent = disarmed(json!([{"role": "assistant", "content": "x", "tool_calls": [
        {"id": "1", "function": {"name": "f", "arguments": clean}},
        {"id": "2", "function": {"name": "f", "arguments": "</think> not json"}},
        {"id": "3", "function": {"name": "f", "arguments": {"a": "</think>"}}},
    ]}]));
    let word_calls = &sent[0]["tool_calls"];
    assert_eq!(word_calls[0]["function"]["arguments"], clean);
    assert_eq!(word_calls[1]["function"]["arguments"], "</think> not json");
    assert_eq!(
        word_calls[2]["function"]["arguments"],
        json!({"a": "< /think>"})
    );
}

#[test]
fn s5_24_tool_calls_stay_on_assistant_turns_only() {
    let call = json!([{"id": "1", "function": {"name": "f", "arguments": "{}"}}]);
    let sent = disarmed(json!([
        {"role": "user", "content": "x", "tool_calls": call},
        {"role": "tool", "content": "x", "tool_calls": call},
        {"role": "model", "content": "x", "tool_calls": call},
    ]));
    assert!(sent[0].get("tool_calls").is_none());
    assert!(sent[1].get("tool_calls").is_none());
    assert_eq!(sent[2]["tool_calls"], call);
}

#[test]
fn s5_24_messages_without_words_are_unchanged() {
    let original = json!([
        {"role": "user", "content": [{"type": "text", "text": "<div>List<String> a[1]"}]},
        {"role": "assistant", "content": null},
        "not an object",
    ]);
    assert_eq!(disarmed(original.clone()), original);
}

fn tool(name: &str, parameters: &Value) -> Value {
    json!({"type": "function", "function": {
        "name": name, "description": "d", "parameters": parameters}})
}

fn kept(tools_in: &[Value], choice: Option<&Value>) -> (Vec<Value>, Option<Value>) {
    let (word_tools, choice) =
        word_tools(&Value::Array(tools_in.to_vec()), choice, &Words::fallback());
    (list(word_tools), choice)
}

#[test]
fn s5_25_a_tool_with_a_word_in_its_name_is_dropped() {
    let clean = tool("fine", &json!({"type": "object"}));
    let (sent, _) = kept(&[tool("x</think>y", &json!({})), clean.clone()], None);
    assert_eq!(sent, [clean]);
}

#[test]
fn s5_25_a_word_in_a_property_name_or_an_exact_value_drops_the_tool() {
    let bad = |schema: Value| {
        let (sent, _) = kept(&[tool("t", &schema)], None);
        assert!(sent.is_empty(), "{schema}");
    };
    bad(json!({"properties": {"a</think>": {}}}));
    bad(json!({"properties": {"a": {"properties": {"[INST]": {}}}}}));
    bad(json!({"patternProperties": {"<s>": {}}}));
    bad(json!({"$defs": {"<s>": {}}}));
    bad(json!({"definitions": {"<s>": {}}}));
    bad(json!({"dependentSchemas": {"<s>": {}}}));
    bad(json!({"dependentRequired": {"<s>": ["a"]}}));
    bad(json!({"dependentRequired": {"a": ["<s>"]}}));
    bad(json!({"dependencies": {"<s>": ["a"]}}));
    bad(json!({"properties": {"a": {"enum": ["x", "</think>"]}}}));
    bad(json!({"properties": {"a": {"const": "</think>"}}}));
    bad(json!({"required": ["</think>"]}));
    bad(json!({"properties": {"a": {"pattern": "^</think>$"}}}));
    bad(json!({"properties": {"a": {"default": "</think>"}}}));
    bad(json!({"properties": {"a": {"format": "</think>"}}}));
    bad(json!({"$ref": "#/$defs/</think>"}));
    bad(json!({"$id": "</think>"}));
    bad(json!({"$anchor": "</think>"}));
    bad(json!({"$schema": "</think>"}));
    bad(json!({"items": {"anyOf": [{"enum": ["</think>"]}]}}));
}

#[test]
fn s5_25_examples_and_names_that_only_look_like_keywords_are_fine() {
    let schema = json!({"properties": {
        "enum": {"type": "string", "examples": ["</think>"]},
        "default": {"type": "string"},
    }});
    let (sent, _) = kept(&[tool("t", &schema)], None);
    assert_eq!(sent.len(), 1);
    // `examples` are not looked at, but they are disarmed with the other strings.
    assert_eq!(
        sent[0]["function"]["parameters"]["properties"]["enum"]["examples"],
        json!(["< /think>"])
    );
}

#[test]
fn s5_25_every_other_tool_has_its_strings_disarmed() {
    let schema = json!({"properties": {"a": {"type": "string", "description": "uses </think>"}}});
    let mut one = tool("t", &schema);
    one["function"]["description"] = json!("ends with <|im_end|>");
    let (sent, _) = kept(&[one], None);
    assert_eq!(sent[0]["function"]["description"], "ends with < |im_end|>");
    assert_eq!(
        sent[0]["function"]["parameters"]["properties"]["a"]["description"],
        "uses < /think>"
    );
    assert_eq!(sent[0]["function"]["name"], "t");
}

#[test]
fn s5_25_a_tool_choice_naming_a_dropped_tool_becomes_auto() {
    let named = |name: &str| json!({"type": "function", "function": {"name": name}});
    let tools_in = [tool("bad</think>", &json!({})), tool("good", &json!({}))];
    let (_, choice) = kept(&tools_in, Some(&named("bad</think>")));
    assert_eq!(choice, Some(json!("auto")));
    // Otherwise no change is asked for.
    let (_, choice) = kept(&tools_in, Some(&named("good")));
    assert_eq!(choice, None);
    let (_, choice) = kept(&tools_in, Some(&json!("required")));
    assert_eq!(choice, None);
    let (_, choice) = kept(&tools_in, None);
    assert_eq!(choice, None);
}

#[test]
fn s5_25_tools_that_are_not_a_list_pass_unchanged() {
    let (tools_out, choice) = word_tools(&json!("nope"), None, &Words::fallback());
    assert_eq!(tools_out, json!("nope"));
    assert_eq!(choice, None);
}
