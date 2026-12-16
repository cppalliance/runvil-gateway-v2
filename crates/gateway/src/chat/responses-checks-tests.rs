use super::check;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The code, message and `param` of `body`'s refusal; `None` when it passes.
fn refusal(body: Value) -> Option<(String, String, Option<String>)> {
    let Value::Object(body) = body else {
        panic!("not an object");
    };
    let error = check(&body).err()?;
    assert_eq!(error.status().as_u16(), 400);
    let object = error.object();
    Some((
        object["code"].as_str().unwrap().to_owned(),
        object["message"].as_str().unwrap().to_owned(),
        object["param"].as_str().map(str::to_owned),
    ))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with refusal's answer, which may be none"
)]
fn malformed(message: &str, param: Option<&str>) -> Option<(String, String, Option<String>)> {
    Some((
        "malformed_request".to_owned(),
        message.to_owned(),
        param.map(str::to_owned),
    ))
}

const BAD_INPUT: &str = "input: must be a string or a list of input items";

#[test]
fn s5_5_input_items_of_every_kind_are_checked() {
    let good = [
        json!("Hi"),
        json!([{"role": "user", "content": "Hi"}]),
        json!([{"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "x"}]}, {"role": "user", "content": "Hi"}]),
        json!([{"role": "user", "content": "Hi"}, {"type": "function_call", "call_id": "c", "name": "f", "arguments": "{}", "status": "completed"}]),
        json!([{"type": "function_call_output", "call_id": "c", "output": [], "status": null}]),
        json!([{"role": "user", "content": "Hi"}, {"type": "reasoning", "summary": []}]),
    ];
    for input in good {
        assert_eq!(refusal(json!({"input": input})), None, "{input}");
    }
    let bad = [
        json!(5),
        json!({"role": "user"}),
        json!([5]),
        json!([{"type": "function_call", "call_id": "c", "name": "f"}]),
        json!([{"type": "function_call", "call_id": "c", "name": "f", "arguments": "{}", "status": "done"}]),
        json!([{"type": "function_call_output", "call_id": "c", "output": 3}]),
        json!([{"type": "custom_tool_call", "call_id": "c", "name": "f"}]),
        json!([{"type": "custom_tool_call_output", "output": "x"}]),
        json!([{"role": "tool", "content": "x"}]),
        json!([{"role": "user"}]),
        json!([{"role": "user", "content": 5}]),
        json!([{"type": "reasoning", "role": "user", "content": "x"}]),
        json!([{"type": 5}]),
        json!([{}]),
    ];
    for input in bad {
        assert_eq!(
            refusal(json!({"input": input})),
            malformed(BAD_INPUT, Some("input")),
            "{input}"
        );
    }
}

#[test]
fn s5_5_s5_6_fields_of_the_wrong_kind_are_refused_in_order() {
    let base = |extra: Value| {
        let mut body: Map<String, Value> = json!({"input": "Hi"}).as_object().unwrap().clone();
        body.extend(extra.as_object().unwrap().clone());
        Value::Object(body)
    };
    let cases = [
        (
            json!({"instructions": 1}),
            "instructions: must be a string",
            "instructions",
        ),
        (
            json!({"max_output_tokens": "x"}),
            "max_output_tokens: must be a whole number",
            "max_output_tokens",
        ),
        (
            json!({"max_output_tokens": 1.5}),
            "max_output_tokens: must be a whole number, not a fraction",
            "max_output_tokens",
        ),
        (
            json!({"max_output_tokens": false}),
            "max_output_tokens: must be at least 1",
            "max_output_tokens",
        ),
        (
            json!({"stream": "sometimes"}),
            "stream: must be true or false",
            "stream",
        ),
        (json!({"tools": {}}), "tools: must be a list", "tools"),
        (
            json!({"tools": [{}, 3]}),
            "tools.1: must be an object",
            "tools",
        ),
        (
            json!({"parallel_tool_calls": 2}),
            "parallel_tool_calls: must be true or false",
            "parallel_tool_calls",
        ),
        (
            json!({"store": "maybe"}),
            "store: must be true or false",
            "store",
        ),
        (
            json!({"previous_response_id": 7}),
            "previous_response_id: must be a string",
            "previous_response_id",
        ),
        (json!({"user": []}), "user: must be a string", "user"),
        (
            json!({"metadata": "m"}),
            "metadata: must be an object",
            "metadata",
        ),
        // The first problem wins.
        (
            json!({"store": 5, "instructions": 1}),
            "instructions: must be a string",
            "instructions",
        ),
    ];
    for (extra, message, param) in cases {
        assert_eq!(
            refusal(base(extra.clone())),
            malformed(message, Some(param)),
            "{extra}"
        );
    }
    // Accepted as S-5.6 reads them, and `null` is as good as absent.
    let fine = json!({"max_output_tokens": " 12 ", "stream": "Yes", "store": 0, "parallel_tool_calls": "off",
        "instructions": null, "tools": null, "metadata": {}, "user": "u"});
    assert_eq!(refusal(base(fine)), None);
}

#[test]
fn s5_5_history_the_gateway_cannot_look_up_is_unsupported() {
    let unsupported = |message: &str, param: &str| {
        Some((
            "unsupported_parameter".to_owned(),
            message.to_owned(),
            Some(param.to_owned()),
        ))
    };
    assert_eq!(
        refusal(json!({"input": "Hi", "previous_response_id": "resp_1"})),
        unsupported(
            "'previous_response_id' is not supported. Send the full conversation history in 'input'.",
            "previous_response_id"
        )
    );
    assert_eq!(
        refusal(json!({"input": "Hi", "conversation": "conv_1"})),
        unsupported(
            "'conversation' is not supported. Send the full conversation history in 'input'.",
            "conversation"
        )
    );
    assert_eq!(refusal(json!({"input": "Hi", "conversation": null})), None);
    assert_eq!(
        refusal(
            json!({"input": [{"role": "user", "content": "Hi"}, {"type": "item_reference", "id": "x"}]})
        ),
        unsupported(
            "Responses input items of type 'item_reference' are not supported. Send the full conversation history in 'input', for example with 'store' set to false.",
            "input"
        )
    );
}

#[test]
fn s5_5_a_request_needs_a_turn_that_is_not_a_system_one() {
    let none = malformed("No input provided.", None);
    let system = malformed("At least one non-system message is required.", None);
    assert_eq!(refusal(json!({})), none);
    assert_eq!(refusal(json!({"input": null})), none);
    assert_eq!(refusal(json!({"input": ""})), none);
    assert_eq!(refusal(json!({"input": []})), none);
    assert_eq!(refusal(json!({"input": [], "instructions": ""})), none);
    assert_eq!(refusal(json!({"input": [{"type": "reasoning"}]})), none);
    assert_eq!(
        refusal(json!({"input": "", "instructions": "Be brief."})),
        system
    );
    assert_eq!(
        refusal(
            json!({"input": [{"role": "system", "content": "a"}, {"role": "developer", "content": "b"}]})
        ),
        system
    );
    // A custom tool's call counts only for a custom tool offered.
    let call = json!({"type": "custom_tool_call", "call_id": "c1", "name": "edit", "input": "x"});
    let output = json!({"type": "custom_tool_call_output", "call_id": "c1", "output": "ok"});
    assert_eq!(refusal(json!({"input": [call, output]})), none);
    let custom = json!([{"type": "custom", "name": "edit"}]);
    assert_eq!(refusal(json!({"input": [call], "tools": custom})), None);
    assert_eq!(refusal(json!({"input": [output], "tools": custom})), none);
    assert_eq!(
        refusal(
            json!({"input": [{"type": "function_call_output", "call_id": "c", "output": "x"}]})
        ),
        None
    );
}

#[test]
fn s5_5_function_tools_and_a_forced_function_need_a_name() {
    assert_eq!(
        refusal(json!({"input": "Hi", "tools": [{"type": "function", "name": "  "}]})),
        malformed(
            "Invalid 'tools': each function tool must have a 'name'.",
            Some("tools")
        )
    );
    assert_eq!(
        refusal(json!({"input": "Hi", "tools": [{"type": "web_search"}]})),
        None
    );
    let forced = |choice: Value| refusal(json!({"input": "Hi", "tool_choice": choice}));
    let unnamed = malformed(
        "Invalid 'tool_choice': the forced function must have a 'name'.",
        Some("tool_choice"),
    );
    assert_eq!(forced(json!({"type": "function"})), unnamed);
    assert_eq!(forced(json!({"type": "function", "name": ""})), unnamed);
    // The Responses form and the chat form are both accepted (the
    // conductor's ruling).
    assert_eq!(forced(json!({"type": "function", "name": "f"})), None);
    assert_eq!(
        forced(json!({"type": "function", "function": {"name": "f"}})),
        None
    );
    assert_eq!(forced(json!("auto")), None);
}
