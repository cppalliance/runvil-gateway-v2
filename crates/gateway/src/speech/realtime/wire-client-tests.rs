//! Reading client events: every event Workshop sends is read (C-9.2), and
//! every refusal S-23.10's table decides from the event alone gives
//! Workshop's expected `error` event, one test per row (R-37). The rows
//! that need a session's state (Base64, sizes, lag, limits, commit) come
//! with the session (milestone 20.10).

use super::ClientEvent;
use super::SessionPatch;
use super::fixture::fixture;
use super::fixture::text_of;
use super::parse;
use serde_json::Value;
use serde_json::json;
#[test]
fn c9_2_every_client_event_workshop_sends_is_read() {
    let clients = fixture("client-events.json");
    let read = |case: &str| parse(&clients[case].to_string()).expect(case);
    assert_eq!(
        read("input_audio_buffer_append"),
        ClientEvent::Append {
            event_id: Some("client_append_1".to_owned()),
            audio: "AAABAP//".to_owned(),
        }
    );
    assert_eq!(
        read("input_audio_buffer_commit"),
        ClientEvent::Commit { event_id: None }
    );
    assert_eq!(
        read("input_audio_buffer_clear"),
        ClientEvent::Clear { event_id: None }
    );
    assert_eq!(
        read("session_update"),
        ClientEvent::SessionUpdate {
            event_id: Some("client_update_1".to_owned()),
            patch: SessionPatch {
                prompt: Some("meeting notes".to_owned()),
                hypothesis: Some(true),
            },
        }
    );
    assert_eq!(
        clients.as_object().map(serde_json::Map::len),
        Some(4),
        "every case is read above"
    );
}

#[test]
fn c9_2_an_update_naming_no_include_leaves_it_and_an_empty_list_turns_it_off() {
    let update = |session: Value| {
        let text = json!({"type": "session.update", "session": session}).to_string();
        match parse(&text).expect("the update is read") {
            ClientEvent::SessionUpdate { patch, .. } => patch,
            other => panic!("not an update: {other:?}"),
        }
    };
    assert_eq!(
        update(json!({"type": "transcription"})),
        SessionPatch {
            prompt: None,
            hypothesis: None
        }
    );
    assert_eq!(
        update(json!({"type": "transcription", "include": []})).hypothesis,
        Some(false)
    );
}

/// Asserts that Workshop's invalid case `case` is refused with exactly its
/// expected `error` event.
fn refused(case: &str) {
    let cases = fixture("invalid-sequences.json");
    let expected = &cases[case]["expected_error"];
    let error = parse(&text_of(&cases[case]["input"])).expect_err(case);
    let event_id = expected["event_id"].as_str().expect("a server event id");
    assert_eq!(error.into_server_event(event_id), *expected, "{case}");
}

/// The `error` event refusing `text`, under the server event id `evt_test`.
fn refusal(text: &str) -> Value {
    parse(text).expect_err(text).into_server_event("evt_test")
}

#[test]
fn s23_10_not_valid_json() {
    refused("malformed_json");
    assert_eq!(refusal("[1]")["error"]["code"], "invalid_json");
}

#[test]
fn s23_10_no_type() {
    refused("missing_client_event_type");
}

#[test]
fn s23_10_a_type_other_than_the_four_events() {
    refused("unknown_event_type");
}

#[test]
fn s23_10_an_event_id_that_is_not_a_string() {
    refused("invalid_client_event_id");
    // An empty one is refused too, as in Vinnie's code (the conductor's
    // ruling; the spec is silent).
    assert_eq!(
        refusal(r#"{"type":"input_audio_buffer.clear","event_id":""}"#),
        json!({
            "event_id": "evt_test",
            "type": "error",
            "error": {
                "type": "invalid_request_error",
                "code": "invalid_event_id",
                "message": "event_id must be a string",
                "param": "event_id",
                "event_id": null
            }
        })
    );
}

#[test]
fn s23_10_a_field_the_event_does_not_define_at_any_level() {
    for case in [
        "append_unknown_field",
        "clear_unknown_field",
        "commit_unknown_field",
        "session_update_unknown_field",
        "session_unknown_field",
        "session_audio_unknown_field",
        "session_input_unknown_field",
        "session_transcription_unknown_field",
    ] {
        refused(case);
    }
}

#[test]
fn s23_10_an_update_without_session() {
    refused("missing_session");
}

#[test]
fn s23_10_an_update_without_session_type() {
    refused("missing_session_type");
}

#[test]
fn s23_10_a_session_type_other_than_transcription() {
    refused("wrong_session_type");
}

#[test]
fn s23_10_an_include_that_is_not_a_list() {
    refused("invalid_include_type");
}

#[test]
fn s23_10_an_include_value_other_than_the_hypothesis() {
    refused("unknown_include");
    let error =
        refusal(r#"{"type":"session.update","session":{"type":"transcription","include":[7]}}"#);
    assert_eq!(
        error["error"]["message"],
        "Unsupported include value <non-string>"
    );
}

#[test]
fn s23_10_an_include_naming_a_value_twice() {
    refused("repeated_include");
}

#[test]
fn s23_10_an_audio_format_type_other_than_pcm() {
    refused("unsupported_format_type");
}

#[test]
fn s23_10_an_audio_rate_other_than_24000() {
    refused("unsupported_format_rate");
}

#[test]
fn s23_10_noise_reduction_not_null() {
    refused("non_null_noise_reduction");
}

#[test]
fn s23_10_turn_detection_not_null() {
    refused("non_null_turn_detection");
}

#[test]
fn s23_10_a_model_other_than_realtime_transcribe() {
    refused("unsupported_model");
}

#[test]
fn s23_10_a_prompt_that_is_not_a_string() {
    refused("invalid_prompt_type");
}

#[test]
fn s23_10_a_language_given() {
    refused("unsupported_language");
}

#[test]
fn s23_10_keywords_given() {
    refused("unsupported_keywords");
}

#[test]
fn s23_10_logprobs_given() {
    refused("unsupported_logprobs");
}

#[test]
fn s23_10_a_delay_given() {
    refused("unsupported_delay");
}

#[test]
fn s23_10_an_append_without_audio() {
    refused("missing_append_audio");
}

#[test]
fn s23_10_a_field_of_the_wrong_kind_is_invalid_field() {
    // Vinnie's answer where the spec is silent (decision 625, question 6).
    let error = refusal(r#"{"type":"input_audio_buffer.append","audio":7,"event_id":"a"}"#);
    assert_eq!(
        error["error"],
        json!({
            "type": "invalid_request_error",
            "code": "invalid_field",
            "message": "audio must be a string",
            "param": "audio",
            "event_id": "a"
        })
    );
    let error =
        refusal(r#"{"type":"session.update","session":{"type":"transcription","audio":[]}}"#);
    assert_eq!(error["error"]["param"], "session.audio");
}

#[test]
fn s23_10_an_update_refused_in_one_part_is_refused_whole() {
    let mixed = [
        json!({"type": "session.update", "session": {"type": "transcription",
            "audio": {"input": {"transcription": {"prompt": "must not apply"}}},
            "include": ["unsupported.include"]}}),
        json!({"type": "session.update", "session": {"type": "transcription",
            "audio": {"input": {"transcription": {"prompt": 7}}}, "include": []}}),
    ];
    for event in mixed {
        assert!(parse(&event.to_string()).is_err(), "{event}");
    }
}
