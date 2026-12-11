//! The `error` events the session's own refusals become (S-23.10).

use super::session::SessionError;
use super::session_error;
use crate::speech::audio::AudioError;
use serde_json::json;
#[test]
fn s23_10_too_much_unfinalized_audio_names_the_held_and_asked_milliseconds() {
    let error = session_error(
        &SessionError::Audio(AudioError::BufferTooLong {
            maximum_seconds: 30,
            retained_ms: 24_000,
            requested_ms: 12_000,
        }),
        Some("client_append".to_owned()),
    );
    assert_eq!(
        error.into_server_event("evt_audio_limit"),
        json!({
            "event_id": "evt_audio_limit",
            "type": "error",
            "error": {
                "type": "overload_error",
                "code": "too_much_unfinalized_audio",
                "message": "Unfinalized audio exceeds 30 seconds: 24000 ms retained, 12000 ms requested",
                "param": "audio",
                "event_id": "client_append"
            }
        })
    );
}

#[test]
fn s23_10_a_commit_with_nothing_recorded_is_audio_too_short() {
    let error = session_error(&SessionError::NoInput, None);
    assert_eq!(
        error.into_server_event("evt_1")["error"],
        json!({
            "type": "invalid_request_error",
            "code": "audio_too_short",
            "message": "A commit requires at least 100 ms of audio",
            "param": "audio"
        })
    );
}

#[test]
fn s23_10_eight_unfinished_cancelled_passes_are_audio_queue_lag() {
    let error = session_error(&SessionError::CancelJoinAtCapacity, Some("e".to_owned()));
    assert_eq!(
        error.into_server_event("evt_1")["error"],
        json!({
            "type": "overload_error",
            "code": "audio_queue_lag",
            "message": "Audio queue lag exceeds two seconds",
            "param": "audio",
            "event_id": "e"
        })
    );
}

#[test]
fn s23_10_a_failure_of_the_gateways_own_is_the_fixed_internal_error() {
    let error = session_error(&SessionError::CanceledTaskFailed, None);
    assert_eq!(
        error.into_server_event("evt_1")["error"],
        json!({"type": "server_error", "code": "internal_error", "message": "Transcription failed"})
    );
}
