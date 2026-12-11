//! Workshop's realtime test files (C-9.2, C-9.3, S-23.10). One copy is
//! kept, with the outside tests, in
//! `crates/gateway-conformance/tests/speech/fixtures/realtime/`.

use serde_json::Value;
/// Workshop's test file `name`, read as JSON.
pub(super) fn fixture(name: &str) -> Value {
    let text = match name {
        "client-events.json" => include_str!(
            "../../../../../gateway-conformance/tests/speech/fixtures/realtime/client-events.json"
        ),
        "effective-sessions.json" => include_str!(
            "../../../../../gateway-conformance/tests/speech/fixtures/realtime/effective-sessions.json"
        ),
        "invalid-sequences.json" => include_str!(
            "../../../../../gateway-conformance/tests/speech/fixtures/realtime/invalid-sequences.json"
        ),
        "server-events.json" => include_str!(
            "../../../../../gateway-conformance/tests/speech/fixtures/realtime/server-events.json"
        ),
        "valid-sequences.json" => include_str!(
            "../../../../../gateway-conformance/tests/speech/fixtures/realtime/valid-sequences.json"
        ),
        other => panic!("no realtime test file {other}"),
    };
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{name} is JSON: {error}"))
}

/// Client event text: the case's raw `wire_text`, or its `message` written
/// out.
pub(super) fn text_of(input: &Value) -> String {
    input["wire_text"]
        .as_str()
        .map_or_else(|| input["message"].to_string(), str::to_owned)
}
