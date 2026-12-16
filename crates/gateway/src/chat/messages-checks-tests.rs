//! S-5.4: the checks on an Anthropic request before a model switch.

use super::check;
use serde_json::Value;
use serde_json::json;
/// The refusal's message for `request` on `/v1/messages`, or on the count
/// when `counting`.
fn refusal(request: Value, counting: bool) -> Option<String> {
    let Value::Object(object) = request else {
        panic!("not an object");
    };
    let error = check(&object, counting).err()?;
    assert_eq!(error.status().as_u16(), 400);
    assert_eq!(error.code(), "malformed_request");
    Some(error.message().to_owned())
}

fn user() -> Value {
    json!([{"role": "user", "content": "hi"}])
}

#[test]
fn s5_4_a_good_request_passes() {
    let good = json!({"model": "m", "max_tokens": "16", "messages": [
        {"role": "user", "content": [{"type": "text", "text": "hi"},
            {"type": "document", "source": {"type": "text", "data": "x"}}]},
        {"role": "assistant", "content": null},
        {"role": "assistant", "content": [{"type": "thinking", "thinking": "hm"}]}],
        "system": [{"type": "text", "text": "s"}], "stream": "yes",
        "tools": [{"name": "f", "input_schema": {"type": "object"}},
            {"type": "web_search_20250305", "name": "web_search"}],
        "thinking": {"type": "enabled", "budget_tokens": 1024}});
    assert_eq!(refusal(good.clone(), false), None);
    assert_eq!(refusal(good, true), None);
}

/// Requests each refused by one check, in the checks' order, with the
/// message.
fn in_order() -> Vec<(Value, &'static str)> {
    vec![
        (
            json!({"max_tokens": 1.5, "messages": 5}),
            "max_tokens: must be a whole number, not a fraction",
        ),
        (
            json!({"max_tokens": "x", "messages": user()}),
            "max_tokens: must be a whole number",
        ),
        (
            json!({"max_tokens": 5}),
            "messages: required field is missing",
        ),
        (
            json!({"max_tokens": 5, "messages": {"a": 1}}),
            "messages: must be a list",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user", "content": "a"}, 3]}),
            "messages.1: must be an object",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user", "content": [{"type": "audio"}]}]}),
            "messages.0: content block type 'audio' is not supported in a user message",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"content": [{"text": "no type"}]}]}),
            "messages.0: content block type (none) is not supported in a user message",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user", "content": [
                {"type": "document", "source": {"type": "base64"}}]}]}),
            "messages.0: document source type 'base64' is not supported; only text and content documents can be read",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user", "content": [
                {"type": "document"}]}]}),
            "messages.0: document source type (none) is not supported; only text and content documents can be read",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"content": "a"}]}),
            "messages.0.role: required field is missing",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "system", "content": "a"}]}),
            "messages.0.role: must be one of user, assistant",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user"}]}),
            "messages.0.content: required field is missing",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "user", "content": null}]}),
            "messages.0.content: must be a string or a list",
        ),
        (
            json!({"max_tokens": 5, "messages": [{"role": "assistant", "content": 4}]}),
            "messages.0.content: must be a string or a list",
        ),
    ]
}

/// The later checks, in order, as [`in_order`] gives the earlier ones.
fn later_in_order() -> Vec<(Value, &'static str)> {
    vec![
        (
            json!({"max_tokens": 5, "messages": user(), "system": 3}),
            "system: must be a string or a list",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": {}}),
            "tools: must be a list",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"name": "f", "input_schema": {}}, 2]}),
            "tools.1: must be an object",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"name": "f", "description": 2}]}),
            "tools.0.description: must be a string",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"name": "f", "input_schema": []}]}),
            "tools.0.input_schema: must be an object",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "stream": "maybe"}),
            "stream: must be true or false",
        ),
        (
            json!({"max_tokens": null, "messages": user()}),
            "max_tokens: required field is missing",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"name": "f"}]}),
            "Tool 'f' is missing required field 'input_schema'.",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"type": null, "description": "d"}]}),
            "Tool (none) is missing required field 'input_schema'.",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"name": "", "input_schema": {}}]}),
            "Client tool is missing required field 'name'.",
        ),
        (
            json!({"max_tokens": 5, "messages": user(), "tools": [{"type": "bash_20250124"}]}),
            "Client tool is missing required field 'name'.",
        ),
    ]
}

#[test]
fn s5_4_s5_6_the_checks_come_in_their_order() {
    for (request, message) in in_order().into_iter().chain(later_in_order()) {
        assert_eq!(
            refusal(request.clone(), false).as_deref(),
            Some(message),
            "{request}"
        );
    }
    // A server tool needs neither; an assistant's blocks are not checked.
    let fine = json!({"max_tokens": 5, "messages": [{"role": "assistant", "content": [{"type": "audio"}]}],
        "tools": [{"type": "web_search_20250305"}, {"type": "bash_2025012"}]});
    assert_eq!(refusal(fine, false), None);
}

#[test]
fn s5_4_the_count_needs_no_max_tokens() {
    let request = json!({"messages": user()});
    assert_eq!(refusal(request.clone(), true), None);
    assert_eq!(
        refusal(request, false).as_deref(),
        Some("max_tokens: required field is missing")
    );
}
