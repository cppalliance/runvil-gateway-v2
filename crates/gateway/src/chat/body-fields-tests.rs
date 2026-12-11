//! The body's fields S-5.14 to S-5.22 build (milestone 24.15).

use super::build;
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

fn body_in(request: Value, context: Option<u32>) -> Value {
    Value::Object(build(
        &object(request),
        ("m", None, context),
        None,
        &Words::fallback(),
    ))
}

fn body(request: Value) -> Value {
    body_in(request, None)
}

#[test]
fn s5_14_the_reply_length_defaults_to_the_context_then_32768() {
    let length =
        |request: Value, context: Option<u32>| body_in(request, context).get("max_tokens").cloned();
    assert_eq!(
        length(
            json!({"max_completion_tokens": 7, "max_tokens": 9}),
            Some(4096)
        ),
        Some(json!(7))
    );
    assert_eq!(
        length(
            json!({"max_completion_tokens": null, "max_tokens": 9}),
            Some(4096)
        ),
        Some(json!(9))
    );
    assert_eq!(
        length(json!({"max_tokens": 99999}), Some(4096)),
        Some(json!(99999))
    );
    assert_eq!(length(json!({}), Some(4096)), Some(json!(4096)));
    assert_eq!(
        length(json!({"max_tokens": null}), None),
        Some(json!(32768))
    );
    assert!(
        body(json!({"max_completion_tokens": 7}))
            .get("max_completion_tokens")
            .is_none()
    );
}

#[test]
fn s5_15_a_fixed_seed_turns_the_prompt_cache_off() {
    let sent = |seed: Value| body(json!({"seed": seed, "cache_prompt": true}));
    for fixed in [
        json!(7),
        json!(0),
        json!(-5),
        json!(4_294_967_296_u64),
        json!(7.0),
    ] {
        let sent = sent(fixed.clone());
        assert_eq!(sent["seed"], fixed);
        assert_eq!(sent["cache_prompt"], json!(false), "{fixed}");
    }
    for random in [
        json!(-1),
        json!(4_294_967_295_u64),
        json!(8_589_934_591_u64),
        json!(-4_294_967_297_i64),
    ] {
        let sent = sent(random.clone());
        assert_eq!(sent["seed"], random);
        assert!(sent.get("cache_prompt").is_none(), "{random}");
    }
    let sent = sent(json!(null));
    assert!(sent.get("seed").is_none() && sent.get("cache_prompt").is_none());
    assert!(
        body(json!({"cache_prompt": true}))
            .get("cache_prompt")
            .is_none()
    );
}

#[test]
fn s5_17_s5_18_tool_parameters_are_made_safe() {
    let parameters = json!({"type": "object", "properties": {
        "code": {"type": "string", "pattern": "[a-z]", "maxLength": 5000},
        "o": {"type": "object", "properties": {"a": {}, "b": {}}}
    }});
    let request = json!({"tools": [{"type": "function",
        "function": {"name": "f", "description": "d", "parameters": parameters}}]});
    let sent = body(request.clone());
    let done = &sent["tools"][0]["function"];
    assert_eq!(done["description"], json!("d"));
    assert_eq!(
        done["parameters"]["properties"]["code"],
        json!({"type": "string"})
    );
    assert!(done["parameters"]["properties"]["o"]["anyOf"].is_array());
    // The request itself is not changed.
    assert_eq!(request["tools"][0]["function"]["parameters"], parameters);
    // A `parameters` that is not an object, and odd tools, go as sent.
    let odd = json!({"tools": [
        {"type": "function", "function": {"name": "f", "parameters": "x"}}, 5, {"type": "function"}]});
    assert_eq!(body(odd.clone())["tools"], odd["tools"]);
}

#[test]
fn s5_19_a_reply_schema_is_rewritten_and_made_safe() {
    let schema = json!({"type": "object", "properties": {"s": {"type": "string", "pattern": "x"}}});
    let safe = json!({"type": "object", "properties": {"s": {"type": "string"}}});
    let sent =
        body(json!({"response_format": {"type": "json_schema", "schema": schema, "strict": true}}));
    assert_eq!(
        sent["response_format"],
        json!({"type": "json_schema", "json_schema": {"schema": safe}, "strict": true})
    );
    // `json_schema` takes the place of `schema`: keys stay in order.
    let text = serde_json::to_string(&sent["response_format"]).unwrap();
    assert!(text.find("\"type\"") < text.find("json_schema\":"));
    assert!(text.find("json_schema\":") < text.find("strict"));
    // `json_schema: null` counts as missing; a given one keeps its other keys.
    let nulled = body(json!({"response_format":
        {"type": "json_schema", "json_schema": null, "schema": 5}}));
    assert_eq!(
        nulled["response_format"],
        json!({"type": "json_schema", "json_schema": {"schema": 5}})
    );
    let given = body(json!({"response_format":
        {"type": "json_schema", "json_schema": {"name": "n", "schema": schema}}}));
    assert_eq!(
        given["response_format"],
        json!({"type": "json_schema", "json_schema": {"name": "n", "schema": safe}})
    );
    // Everything else as it came.
    for other in [
        json!({"type": "json_object"}),
        json!({"type": "text"}),
        json!({"type": "json_schema"}),
    ] {
        assert_eq!(
            body(json!({"response_format": other}))["response_format"],
            other
        );
    }
    // Reply schemas do not get S-5.18's rule.
    let two = json!({"properties": {"o": {"properties": {"a": {}, "b": {}}}}});
    let sent = body(json!({"response_format": {"type": "json_schema", "schema": two}}));
    assert_eq!(sent["response_format"]["json_schema"]["schema"], two);
}

#[test]
fn s5_19_callable_tools_leave_a_json_reply_out() {
    let tool = json!([{"type": "function", "function": {"name": "f", "parameters": {}}}]);
    let format = json!({"type": "json_object"});
    let has = |request: Value| body(request).get("response_format").is_some();
    assert!(!has(json!({"tools": tool, "response_format": format})));
    assert!(!has(json!({"tools": tool, "tool_choice": "auto",
        "response_format": {"type": "json_schema", "schema": {}}})));
    assert!(has(
        json!({"tools": tool, "tool_choice": "none", "response_format": format})
    ));
    assert!(has(json!({"tools": [], "response_format": format})));
    assert!(has(json!({"response_format": format})));
    // `{"type": "text"}` stays, even with tools.
    assert!(has(
        json!({"tools": tool, "response_format": {"type": "text"}})
    ));
}

#[test]
fn s5_21_the_messages_are_tidied() {
    let sent = body(json!({"messages": [
        {"role": "user", "content": "a"},
        {"role": "system", "content": "s"},
        {"role": "assistant", "content": ""},
        {"role": "user", "content": "b"}
    ]}));
    assert_eq!(
        sent["messages"],
        json!([{"role": "system", "content": "s"}, {"role": "user", "content": "a"},
            {"role": "user", "content": "b"}])
    );
    // Back-to-back user turns are merged, unless it is a tool-or-format request.
    let sent = body(json!({"messages": [
        {"role": "user", "content": "a"}, {"role": "user", "content": "b"}]}));
    assert_eq!(
        sent["messages"],
        json!([{"role": "user", "content": "a

b"}])
    );
    // A tool-or-format request keeps its user turns apart.
    let sent = body(
        json!({"response_format": {"type": "json_object"}, "messages": [
        {"role": "user", "content": "a"}, {"role": "user", "content": "b"}]}),
    );
    assert_eq!(sent["messages"].as_array().map(Vec::len), Some(2));
}

#[test]
fn s5_22_a_started_reply_is_continued() {
    let messages =
        json!([{"role": "user", "content": "q"}, {"role": "assistant", "content": "The  "}]);
    let sent = body(
        json!({"continue_final_message": true, "add_generation_prompt": true,
        "messages": messages}),
    );
    assert_eq!(sent["continue_final_message"], json!(true));
    assert_eq!(sent["add_generation_prompt"], json!(false));
    assert_eq!(sent["messages"][1]["content"], json!("The  "));
    let sent = body(
        json!({"continue_final_message": true, "add_generation_prompt": true,
        "messages": [{"role": "user", "content": "q"}]}),
    );
    assert!(
        sent.get("continue_final_message").is_none() && sent.get("add_generation_prompt").is_none()
    );
    assert!(
        body(json!({"messages": messages}))
            .get("continue_final_message")
            .is_none()
    );
}
