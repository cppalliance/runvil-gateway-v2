//! S-16.26, S-16.27, E-1.5: the connection as it will be, and refusals'
//! pointers moved into the body.

use super::Connected;
use super::moved;
use super::staged_view;
use crate::settings::view::Status;
use serde_json::json;
#[test]
fn e1_5_s16_27_a_staged_refusal_points_at_the_address_key_or_model_sent() {
    let connected = Connected {
        endpoint: 1,
        models: vec![(3, 0), (4, 1)],
    };
    let at = |pointer: &str| moved(pointer, Some(&connected));
    assert_eq!(at("/config/endpoint/1/base_url"), "/base_url");
    assert_eq!(at("/config/endpoint/1/api_key"), "/api_key");
    assert_eq!(at("/config/endpoint/0/base_url"), "");
    assert_eq!(at("/config/model/4/kind"), "/models/1");
    assert_eq!(at("/config/model/3"), "/models/0");
    assert_eq!(at("/config/model/34"), "");
    assert_eq!(at("/config/alias/0/name"), "");
    assert_eq!(moved("/config/endpoint/1/base_url", None), "");
}

#[test]
fn s16_27_s16_26_the_answer_shows_the_connection_as_it_will_be() {
    let doc = json!({
        "endpoint": [{"id": "a", "base_url": "https://a.example/v1/", "protocol": "anthropic"}],
        "model": [{"name": "a/one", "upstream": "one", "endpoints": ["a"]},
                  {"name": "both", "endpoints": ["a", "b"]},
                  {"name": "other", "endpoints": ["b", "a"]},
                  {"name": "a/voice", "kind": "speech", "endpoints": ["a"]}]
    });
    let view = staged_view(
        doc.as_object().unwrap(),
        "a",
        (Status::Set, Some("sk-…1234".to_owned())),
    );
    assert_eq!(
        serde_json::to_value(&view).unwrap(),
        json!({"id": "a", "protocol": "anthropic", "base_url": "https://a.example/v1",
               "status": "set", "hint": "sk-…1234",
               "models": [{"name": "a/one", "upstream": "one"},
                          {"name": "both", "upstream": "both"}]})
    );
}
