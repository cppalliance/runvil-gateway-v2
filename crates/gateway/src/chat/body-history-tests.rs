use super::prefill;
use super::tidy;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn roles(messages: &[Value]) -> Vec<&str> {
    messages
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect()
}

fn list(value: &Value) -> Vec<Value> {
    value.as_array().unwrap().clone()
}

#[test]
fn s5_21_an_empty_assistant_turn_is_removed() {
    for empty in [json!(null), json!(""), json!([])] {
        let sent = tidy(
            &list(&json!([
                {"role": "user", "content": "a"},
                {"role": "assistant", "content": empty},
                {"role": "user", "content": "b"}
            ])),
            false,
        );
        assert_eq!(roles(&sent), ["user", "user"], "{empty}");
    }
    let sent = tidy(
        &list(&json!([{"role": "user", "content": "a"}, {"role": "assistant"}])),
        false,
    );
    assert_eq!(roles(&sent), ["user"]);
}

#[test]
fn s5_21_an_empty_turn_with_tool_calls_or_text_stays() {
    let messages = list(&json!([
        {"role": "assistant", "content": null, "tool_calls": [{"id": "1"}]},
        {"role": "assistant", "content": "x"},
        {"role": "assistant", "content": ""}
    ]));
    assert_eq!(tidy(&messages, false), messages[..2].to_vec());
    // An empty `tool_calls` list does not count.
    let sent = tidy(
        &list(&json!([{"role": "assistant", "content": "", "tool_calls": []}])),
        false,
    );
    assert!(sent.is_empty());
}

#[test]
fn s5_21_an_empty_turn_with_reasoning_keeps_empty_content() {
    let sent = tidy(
        &list(&json!([
            {"role": "assistant", "reasoning_content": "hmm"},
            {"role": "assistant", "content": null, "reasoning_content": ""},
            {"role": "assistant", "content": [], "reasoning_content": null}
        ])),
        false,
    );
    assert_eq!(
        sent,
        list(&json!([
            {"role": "assistant", "content": "", "reasoning_content": "hmm"},
            {"role": "assistant", "content": "", "reasoning_content": ""}
        ]))
    );
}

#[test]
fn s5_21_back_to_back_user_turns_become_one() {
    let sent = tidy(
        &list(&json!([
            {"role": "user", "content": "a"},
            {"role": "user", "content": "b"},
            {"role": "user", "content": ""},
            {"role": "assistant", "content": "x"},
            {"role": "user", "content": ""},
            {"role": "user", "content": "c"}
        ])),
        true,
    );
    assert_eq!(
        sent,
        list(&json!([
            {"role": "user", "content": "a\n\nb"},
            {"role": "assistant", "content": "x"},
            {"role": "user", "content": "c"}
        ]))
    );
    // Not for a tool-or-format request.
    let two = list(&json!([{"role": "user", "content": "a"}, {"role": "user", "content": "b"}]));
    assert_eq!(tidy(&two, false), two);
}

#[test]
fn s5_21_mixed_user_turns_become_lists_of_text_parts() {
    let sent = tidy(
        &list(&json!([
            {"role": "user", "content": "a"},
            {"role": "user", "content": [{"type": "image_url", "image_url": {"url": "u"}}]},
            {"role": "user", "content": [{"type": "text", "text": "z"}]}
        ])),
        true,
    );
    assert_eq!(
        sent,
        list(&json!([{"role": "user", "content": [
            {"type": "text", "text": "a"},
            {"type": "image_url", "image_url": {"url": "u"}},
            {"type": "text", "text": "z"}
        ]}]))
    );
}

#[test]
fn s5_21_a_name_the_merged_turns_do_not_share_is_removed() {
    let merged = |first: Value, second: Value| {
        let mut a = json!({"role": "user", "content": "a"});
        let mut b = json!({"role": "user", "content": "b"});
        if !first.is_null() {
            a["name"] = first;
        }
        if !second.is_null() {
            b["name"] = second;
        }
        tidy(&[a, b], true)[0].clone()
    };
    assert_eq!(merged(json!("n"), json!("n"))["name"], json!("n"));
    for (a, b) in [
        (json!("n"), json!("m")),
        (json!("n"), json!(null)),
        (json!(null), json!("n")),
    ] {
        assert!(merged(a, b).get("name").is_none());
    }
}

#[test]
fn s5_21_system_and_developer_turns_become_one_system_turn_first() {
    let sent = tidy(
        &list(&json!([
            {"role": "user", "content": "u"},
            {"role": "system", "content": "s1"},
            {"role": "developer", "content": [{"type": "text", "text": "d1"}, {"type": "text", "text": ""}, {"type": "text", "text": "d2"}]},
            {"role": "system", "content": ""},
            {"role": "assistant", "content": "x"},
            {"role": "system", "content": "s2"}
        ])),
        false,
    );
    assert_eq!(
        sent,
        list(&json!([
            {"role": "system", "content": "s1\n\nd1\nd2\n\ns2"},
            {"role": "user", "content": "u"},
            {"role": "assistant", "content": "x"}
        ]))
    );
}

#[test]
fn s5_21_the_system_turn_keeps_a_name_only_when_all_share_it() {
    let name = |a: Value, b: Value| {
        tidy(
            &list(&json!([
                {"role": "system", "content": "a", "name": a},
                {"role": "developer", "content": "b", "name": b}
            ])),
            false,
        )[0]
        .get("name")
        .cloned()
    };
    assert_eq!(name(json!("n"), json!("n")), Some(json!("n")));
    assert_eq!(name(json!("n"), json!("m")), None);
}

#[test]
fn s5_21_no_system_text_changes_nothing() {
    let messages = list(&json!([
        {"role": "system", "content": ""},
        {"role": "developer", "content": []},
        {"role": "user", "content": "u"}
    ]));
    assert_eq!(tidy(&messages, false), messages);
}

fn request(value: &Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn s5_22_prefill_needs_the_flag_and_a_started_assistant_turn() {
    let ask = |last: Value, flag: Value| {
        prefill(&request(&json!({"continue_final_message": flag,
            "messages": [{"role": "user", "content": "q"}, last]})))
    };
    let started = || json!({"role": "assistant", "content": "The answer "});
    assert!(ask(started(), json!(true)));
    for flag in [json!(false), json!(null), json!("true"), json!(1)] {
        assert!(!ask(started(), flag));
    }
    assert!(!prefill(&request(&json!({"messages": [started()]}))));
    for last in [
        json!({"role": "user", "content": "x"}),
        json!({"role": "assistant", "content": ""}),
        json!({"role": "assistant", "content": "x", "tool_calls": [{"id": "1"}]}),
        json!({"role": "assistant", "content": [{"type": "text", "text": ""}]}),
        json!({"role": "assistant", "content": [{"type": "text", "text": "a"}, {"type": "image_url"}]}),
        json!({"role": "assistant", "content": null, "reasoning_content": "   "}),
        json!({"role": "assistant"}),
    ] {
        assert!(!ask(last.clone(), json!(true)), "{last}");
    }
    for last in [
        json!({"role": "assistant", "content": [{"type": "text", "text": ""}, {"type": "text", "text": "a"}]}),
        json!({"role": "assistant", "content": null, "reasoning_content": " think "}),
        json!({"role": "assistant", "content": "", "reasoning_content": "t"}),
    ] {
        assert!(ask(last.clone(), json!(true)), "{last}");
    }
    assert!(!prefill(&request(
        &json!({"continue_final_message": true, "messages": []})
    )));
}
