//! The server events the Gateway sends have exactly the keys Workshop's
//! decoder takes (C-9.3): each is built by the Gateway's own code and
//! must equal Workshop's example of it, and Workshop's examples hold
//! exactly the keys C-9.3 lists ([`keys`]).

use super::ClientError;
use super::ClientEvent;
use super::EffectiveSession;
use super::IdGenerator;
use super::ServerEvent;
use super::fixture::fixture;
use super::parse;
use crate::speech::take::InterimSnapshot;
use serde_json::Value;
#[path = "wire-keys-tests.rs"]
mod keys;

fn written(event: ServerEvent) -> Value {
    serde_json::to_value(event).expect("a server event writes")
}

/// The session after Workshop's own `session.update`.
fn updated_session() -> EffectiveSession {
    let mut session = EffectiveSession::new("sess_canonical".to_owned());
    let update = fixture("client-events.json")["session_update"].to_string();
    match parse(&update).expect("the update is read") {
        ClientEvent::SessionUpdate { patch, .. } => session.apply(patch),
        other => panic!("not an update: {other:?}"),
    }
    session
}

#[test]
fn c9_3_a_new_session_and_an_updated_one_are_workshops() {
    let sessions = fixture("effective-sessions.json");
    let servers = fixture("server-events.json");
    let session = EffectiveSession::new("sess_canonical".to_owned());
    assert_eq!(
        serde_json::to_value(&session).expect("writes"),
        sessions["default"]
    );
    assert_eq!(session.prompt(), "");
    assert!(!session.hypothesis());
    assert_eq!(
        written(ServerEvent::session_created(
            "evt_session_created".to_owned(),
            session
        )),
        servers["session_created"]
    );

    let session = updated_session();
    assert_eq!(
        serde_json::to_value(&session).expect("writes"),
        sessions["updated"]
    );
    assert_eq!(session.prompt(), "meeting notes");
    assert!(session.hypothesis());
    assert_eq!(
        written(ServerEvent::session_updated(
            "evt_session_updated".to_owned(),
            session
        )),
        servers["session_updated"]
    );
}

#[test]
fn c9_3_an_update_with_an_empty_include_turns_the_hypothesis_off() {
    let mut session = updated_session();
    let text = r#"{"type":"session.update","session":{"type":"transcription","include":[]}}"#;
    let ClientEvent::SessionUpdate { patch, .. } = parse(text).expect("read") else {
        panic!("not an update");
    };
    session.apply(patch);
    assert!(!session.hypothesis());
    assert_eq!(session.prompt(), "meeting notes", "the prompt stays");
}

#[test]
fn c9_3_committed_and_item_created() {
    let servers = fixture("server-events.json");
    let [committed, created] = ServerEvent::committed(
        "evt_buffer_committed".to_owned(),
        "evt_item_created".to_owned(),
        "item_alpha".to_owned(),
        None,
    );
    assert_eq!(written(committed), servers["input_audio_buffer_committed"]);
    assert_eq!(written(created), servers["conversation_item_created"]);

    // A session's own ids: each kind counted apart, so no two share one.
    let mut ids = IdGenerator::default();
    let (first, second, item) = (ids.event(), ids.event(), ids.item());
    assert_eq!([&first, &second, &item], ["evt_1", "evt_2", "item_1"]);
    assert_eq!(ids.session(), "sess_1");
    let [committed, created] =
        ServerEvent::committed(first, second, item, Some("item_alpha".to_owned()));
    assert_eq!(written(committed)["previous_item_id"], "item_alpha");
    assert_eq!(written(created)["previous_item_id"], "item_alpha");
}

#[test]
fn c9_3_cleared() {
    assert_eq!(
        written(ServerEvent::input_cleared("evt_buffer_cleared".to_owned())),
        fixture("server-events.json")["input_audio_buffer_cleared"]
    );
}

#[test]
fn c9_3_delta() {
    let event = ServerEvent::transcription_delta(
        "evt_transcription_delta".to_owned(),
        "item_alpha".to_owned(),
        "Hello".to_owned(),
    );
    assert_eq!(
        written(event),
        fixture("server-events.json")["transcription_delta"]
    );
}

#[test]
fn c9_3_hypothesis() {
    let snapshot =
        InterimSnapshot::from_parts("Hello".to_owned(), ", wor".to_owned(), "ld".to_owned());
    let event = ServerEvent::hypothesis(
        "evt_transcription_hypothesis".to_owned(),
        "item_alpha".to_owned(),
        3,
        snapshot,
        0,
        1250,
    );
    assert_eq!(
        written(event),
        fixture("server-events.json")["transcription_hypothesis"]
    );
}

#[test]
fn c9_3_completed() {
    let event = ServerEvent::transcription_completed(
        "evt_transcription_completed".to_owned(),
        "item_alpha".to_owned(),
        "Hello, world".to_owned(),
        1.25,
    );
    assert_eq!(
        written(event),
        fixture("server-events.json")["transcription_completed"]
    );
}

#[test]
fn c9_3_failed_with_the_fixed_text_and_a_precommit_failure_as_workshop_expects() {
    // S-23.10's fixed text, with no cause (the conductor's ruling).
    let event = ServerEvent::transcription_failed(
        "evt_transcription_failed".to_owned(),
        "item_beta".to_owned(),
    );
    assert_eq!(
        written(event),
        fixture("server-events.json")["transcription_failed"]
    );
    // Workshop's own sequence for a failed accurate pass before the commit.
    let sequence = &fixture("valid-sequences.json")["pending_precommit_failure_commit"]["events"];
    let expected = sequence
        .as_array()
        .expect("events")
        .iter()
        .map(|entry| &entry["message"])
        .find(|message| message["type"] == "conversation.item.input_audio_transcription.failed")
        .expect("the failed event");
    let event =
        ServerEvent::precommit_failed("evt_pending_failed".to_owned(), "item_pending".to_owned());
    assert_eq!(written(event), *expected);
}

#[test]
fn c9_3_error_events() {
    let servers = fixture("server-events.json");
    let correlated = ClientError::request(
        "unsupported_model",
        "Only realtime-transcribe is supported",
        Some("session.audio.input.transcription.model"),
        Some("client_bad_update".to_owned()),
    );
    assert_eq!(
        correlated.into_server_event("evt_error_correlated"),
        servers["error_correlated"]
    );
    // S-23.10's failure not tied to one item, also sent when the Gateway
    // ends a session: always the fixed text, no cause.
    assert_eq!(
        ClientError::internal(None).into_server_event("evt_error_minimal"),
        servers["error_minimal"]
    );
    let refused = ClientError::internal(Some("client_1".to_owned())).into_server_event("e");
    assert_eq!(refused["error"]["message"], "Transcription failed");
    assert_eq!(refused["error"]["event_id"], "client_1");
    let lag = ClientError::overload("audio_queue_lag", "lag", Some("audio"), None);
    assert_eq!(
        lag.into_server_event("e")["error"]["type"],
        "overload_error"
    );
}
