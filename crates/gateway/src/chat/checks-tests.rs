//! S-5.1, S-5.3, S-5.8 to S-5.12: the checks on a chat to a local model
//! before anything is loaded.

use super::before_load;
use super::before_switch;
use super::tool_or_format;
use crate::http::error::ApiError;
use crate::llama::template_check::takes_tools;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// What a refusal was: code, message and `param`.
type Refused = Option<(String, String, Option<String>)>;

/// The refusal of `request` by `check`.
fn refusal(request: &Value, check: fn(&Map<String, Value>) -> Result<(), ApiError>) -> Refused {
    let Value::Object(object) = request else {
        panic!("not an object");
    };
    let error = check(object).err()?;
    assert_eq!(error.status().as_u16(), 400);
    let fields = error.object();
    assert_eq!(fields["type"], "invalid_request_error");
    Some((
        error.code().to_owned(),
        error.message().to_owned(),
        fields["param"].as_str().map(str::to_owned),
    ))
}

fn switch(request: &Value) -> Refused {
    refusal(request, before_switch)
}

fn load(request: &Value) -> Refused {
    refusal(request, before_load)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a refusal, which is none when a request passes"
)]
fn malformed(message: &str, param: Option<&str>) -> Refused {
    Some((
        "malformed_request".to_owned(),
        message.to_owned(),
        param.map(str::to_owned),
    ))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with a refusal, which is none when a request passes"
)]
fn unsupported(message: &str, param: Option<&str>) -> Refused {
    Some((
        "unsupported_parameter".to_owned(),
        message.to_owned(),
        param.map(str::to_owned),
    ))
}

fn user() -> Value {
    json!([{"role": "user", "content": "hi"}])
}

fn object(value: &Value) -> &Map<String, Value> {
    value.as_object().expect("an object")
}

#[test]
fn s5_3_a_good_chat_passes() {
    let good = json!({"model": "m", "stream": "yes", "messages": [
        {"role": "developer", "content": "be brief"},
        {"role": "user", "content": [{"type": "text", "text": "hi"},
            {"type": "image_url", "image_url": {"url": "x"}}]},
        {"role": "assistant", "content": null, "tool_calls": []},
        {"role": "tool", "content": "42"}],
        "tool_choice": {"type": "function", "function": {"name": "f"}}});
    assert_eq!(switch(&good), None);
    assert_eq!(load(&good), None);
}

#[test]
fn s5_3_messages_must_be_a_list_of_objects_with_a_known_role() {
    let cases = [
        (json!({}), "messages: required field is missing"),
        (json!({"messages": null}), "messages: must be a list"),
        (json!({"messages": "hi"}), "messages: must be a list"),
        (
            json!({"messages": [{"role": "user"}, 3]}),
            "messages.1: must be an object",
        ),
        (
            json!({"messages": [{"content": "x"}]}),
            "messages.0.role: required field is missing",
        ),
        (
            json!({"messages": [{"role": "user"}, {"role": "robot"}]}),
            "messages.1.role: must be one of system, user, assistant, tool, developer",
        ),
        (
            json!({"messages": [{"role": 5}]}),
            "messages.0.role: must be one of system, user, assistant, tool, developer",
        ),
    ];
    for (request, message) in cases {
        assert_eq!(
            switch(&request),
            malformed(message, Some("messages")),
            "{request}"
        );
    }
}

#[test]
fn s5_3_stream_is_read_as_a_boolean() {
    for fine in [
        json!(true),
        json!("No"),
        json!(0),
        json!(null),
        json!(" on "),
    ] {
        let request = json!({"stream": fine, "messages": user()});
        assert_eq!(switch(&request), None, "{fine}");
    }
    for bad in [json!("maybe"), json!(2), json!([]), json!(0.5)] {
        let request = json!({"stream": bad, "messages": user()});
        assert_eq!(
            switch(&request),
            malformed("stream: must be true or false", Some("stream")),
            "{bad}"
        );
    }
}

#[test]
fn s5_3_a_chat_needs_a_message_that_is_not_a_system_one() {
    for messages in [
        json!([]),
        json!([{"role": "system", "content": "s"}]),
        json!([{"role": "developer", "content": "s"}, {"role": "system"}]),
    ] {
        assert_eq!(
            switch(&json!({"messages": messages})),
            malformed("At least one non-system message is required.", None),
            "{messages}"
        );
    }
}

#[test]
fn s5_3_a_forced_function_needs_a_name() {
    let message = "Invalid 'tool_choice': the forced function must have a 'name'.";
    for choice in [
        json!({"type": "function"}),
        json!({"type": "function", "function": {}}),
        json!({"type": "function", "function": {"name": "  "}}),
        json!({"type": "function", "function": {"name": 4}}),
        json!({"type": "function", "function": "f"}),
    ] {
        let request = json!({"messages": user(), "tool_choice": choice});
        assert_eq!(
            switch(&request),
            malformed(message, Some("tool_choice")),
            "{choice}"
        );
    }
    for fine in [
        json!("auto"),
        json!({"type": "auto"}),
        json!({"type": "function", "function": {"name": " f "}}),
    ] {
        let request = json!({"messages": user(), "tool_choice": fine});
        assert_eq!(switch(&request), None, "{fine}");
    }
}

#[test]
fn s5_3_the_first_problem_found_is_the_answer() {
    // The items, then `stream`, then the system-only check, then
    // `tool_choice`.
    let request = json!({"messages": [{"role": "system"}], "stream": "x",
        "tool_choice": {"type": "function"}});
    assert_eq!(
        switch(&request),
        malformed("stream: must be true or false", Some("stream"))
    );
    let request = json!({"messages": [{"role": "system"}],
        "tool_choice": {"type": "function"}});
    assert_eq!(
        switch(&request),
        malformed("At least one non-system message is required.", None)
    );
    let request = json!({"messages": [{"role": "robot"}], "stream": "x"});
    assert_eq!(
        switch(&request),
        malformed(
            "messages.0.role: must be one of system, user, assistant, tool, developer",
            Some("messages")
        )
    );
}

#[test]
fn s5_8_an_unknown_content_part_is_refused_after_s5_3s_checks() {
    let part = |kind: &str| {
        json!({"messages": [{"role": "user", "content": [
            {"type": "text", "text": "a"}, {"type": kind}, {"type": "file"}]}]})
    };
    assert_eq!(
        switch(&part("input_text")),
        unsupported(
            "Message content parts of type 'input_text' are not supported.",
            Some("messages")
        )
    );
    assert_eq!(
        switch(&part("reasoning")).map(|got| got.1),
        Some("Message content parts of type 'file' are not supported.".to_owned())
    );
    // A part with no string type is left to later checks; S-5.3 comes first.
    let odd = json!({"messages": [{"role": "user", "content": [{"type": 5}, {}]}]});
    assert_eq!(switch(&odd), None);
    let both = json!({"messages": [{"role": "user", "content": [{"type": "zzz"}]}], "stream": 3});
    assert_eq!(
        switch(&both),
        malformed("stream: must be true or false", Some("stream"))
    );
}

#[test]
fn s5_9_lengths_and_seed_must_be_whole_numbers() {
    let with = |field: &str, value: Value| json!({"messages": user(), field: value});
    for field in ["max_completion_tokens", "max_tokens"] {
        for bad in [json!(0), json!(-3), json!(-2.0)] {
            assert_eq!(
                load(&with(field, bad.clone())),
                malformed(&format!("'{field}' must be at least 1."), None),
                "{field} {bad}"
            );
        }
        for bad in [
            json!("5"),
            json!(1.5),
            json!(true),
            json!(false),
            json!([]),
            json!({}),
        ] {
            assert_eq!(
                load(&with(field, bad.clone())),
                malformed(&format!("'{field}' must be an integer."), None),
                "{field} {bad}"
            );
        }
        for fine in [
            json!(1),
            json!(2.0),
            json!(1e20),
            json!(null),
            json!(18_446_744_073_709_551_615_u64),
        ] {
            assert_eq!(load(&with(field, fine.clone())), None, "{field} {fine}");
        }
    }
    for fine in [json!(-7), json!(3.0), json!(null), json!(4_294_967_295_u64)] {
        assert_eq!(load(&with("seed", fine.clone())), None, "{fine}");
    }
    for bad in [json!("7"), json!(0.5), json!(true), json!([1])] {
        assert_eq!(
            load(&with("seed", bad.clone())),
            malformed("'seed' must be an integer.", None),
            "{bad}"
        );
    }
    // `max_completion_tokens` is read before `max_tokens`, then `seed`.
    let request = json!({"messages": user(), "seed": "x", "max_tokens": 0,
        "max_completion_tokens": 1.5});
    assert_eq!(
        load(&request),
        malformed("'max_completion_tokens' must be an integer.", None)
    );
    let request = json!({"messages": user(), "seed": "x", "max_tokens": 0});
    assert_eq!(
        load(&request),
        malformed("'max_tokens' must be at least 1.", None)
    );
}

#[test]
fn s5_10_word_probabilities_are_refused() {
    for fine in [json!(false), json!(null)] {
        let request = json!({"messages": user(), "logprobs": fine, "top_logprobs": null});
        assert_eq!(load(&request), None, "{fine}");
    }
    for asked in [json!(true), json!(1), json!("yes"), json!(0)] {
        let request = json!({"messages": user(), "logprobs": asked});
        assert_eq!(
            load(&request),
            unsupported("logprobs is not supported for chat completions.", None),
            "{asked}"
        );
    }
    for top in [json!(0), json!(5), json!("x")] {
        let request = json!({"messages": user(), "top_logprobs": top});
        assert_eq!(
            load(&request),
            unsupported("top_logprobs is not supported for chat completions.", None),
            "{top}"
        );
    }
    // After S-5.9; `logprobs` before `top_logprobs`.
    let request = json!({"messages": user(), "logprobs": true, "top_logprobs": 2, "seed": "x"});
    assert_eq!(
        load(&request),
        malformed("'seed' must be an integer.", None)
    );
    let request = json!({"messages": user(), "logprobs": true, "top_logprobs": 2});
    assert_eq!(
        load(&request).map(|got| got.1),
        Some("logprobs is not supported for chat completions.".to_owned())
    );
}

#[test]
fn s5_1_what_a_tool_or_format_request_is() {
    let tool = json!({"type": "function", "function": {"name": "f"}});
    let yes = [
        json!({"tools": [tool]}),
        json!({"tools": [tool], "tool_choice": null}),
        json!({"tools": [tool], "tool_choice": "auto"}),
        json!({"tools": [tool], "tool_choice": {"type": "none"}}),
        json!({"messages": [{"role": "tool", "content": "x"}]}),
        json!({"messages": [{"role": "assistant", "tool_calls": [{"id": "1"}]}]}),
        json!({"response_format": {"type": "json_object"}}),
        json!({"response_format": {"type": "json_schema"}}),
    ];
    let no = [
        json!({}),
        json!({"tools": []}),
        json!({"tools": null}),
        json!({"tools": [tool], "tool_choice": "none"}),
        json!({"messages": [{"role": "assistant", "tool_calls": []}, {"role": "user"}]}),
        json!({"messages": [{"role": "user", "tool_calls": [{"id": "1"}]}]}),
        json!({"response_format": {"type": "text"}}),
        json!({"response_format": null}),
    ];
    for request in yes {
        assert!(tool_or_format(object(&request)), "{request}");
    }
    for request in no {
        assert!(!tool_or_format(object(&request)), "{request}");
    }
}

#[test]
fn s5_11_several_answers_are_refused_for_tools_formats_and_streams() {
    let tools = "n > 1 is not supported for GGUF tool or response_format passthrough.";
    let stream = "n > 1 is not supported for streaming GGUF chat completions.";
    let tool = json!({"type": "function", "function": {"name": "f"}});
    let request = json!({"messages": user(), "n": 2, "tools": [tool]});
    assert_eq!(load(&request), unsupported(tools, None));
    let request = json!({"messages": user(), "n": 2, "stream": true,
        "response_format": {"type": "json_object"}});
    assert_eq!(load(&request), unsupported(tools, None));
    let request = json!({"messages": user(), "n": 3, "stream": "on"});
    assert_eq!(load(&request), unsupported(stream, None));
    for fine in [
        json!({"messages": user(), "n": 2}),
        json!({"messages": user(), "n": 2, "stream": false, "tools": [], "tool_choice": "auto"}),
        json!({"messages": user(), "n": 1, "stream": true}),
        json!({"messages": user(), "stream": true}),
        json!({"messages": user(), "n": 2, "tools": [tool], "tool_choice": "none"}),
    ] {
        assert_eq!(load(&fine), None, "{fine}");
    }
}

#[test]
fn s5_12_a_template_can_use_tools_only_when_its_code_says_so() {
    let yes = [
        "{% for t in tools %}{{ t.name }}{% endfor %}tool",
        "{%- if message.tool_calls %}{{ 'x' }}{% endif %} tool",
        "{% if message.role == 'tool' %}x{% endif %}",
        "{% if message.role == \"tool\" %}x{% endif %}",
        "{{ tools | tojson }}\ntool",
    ];
    let no = [
        "",
        "{% for m in messages %}{{ m.content }}{% endfor %}",
        // Words outside template code do not count.
        "You can call tools: tool_calls are fine. {% for m in messages %}{{ m.content }}{% endfor %}",
        // No `tool` anywhere.
        "{% if gadgets %}x{% endif %}",
        // The template code mentions neither.
        "tool {% if enable_thinking %}x{% endif %}",
        // Only a comment mentions them.
        "{# tools tool_calls 'tool' #}{% for m in messages %}x{% endfor %}tool",
    ];
    for template in yes {
        assert!(takes_tools(template), "{template}");
    }
    for template in no {
        assert!(!takes_tools(template), "{template}");
    }
}
