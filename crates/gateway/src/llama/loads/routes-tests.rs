use super::fraction;
use super::parse;
use crate::llama::models::LoadProgress;
use crate::llama::models::State;
use axum::http::StatusCode;
fn refused(bytes: &[u8], flags: &[&str]) -> serde_json::Value {
    let error = parse(bytes, flags).unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    error.object()
}

#[test]
fn s10_5_s10_8_a_body_gives_its_model_and_flags_or_the_reason_it_is_refused() {
    let flags = ["reload", "keep_loaded"];
    let (model, values) = parse(
        br#"{"model": "m", "keep_loaded": true, "other": 3}"#,
        &flags,
    )
    .unwrap();
    assert_eq!(model, "m");
    assert_eq!(values, [false, true]);
    for (body, detail) in [
        (&b"{"[..], "EOF while parsing an object at line 1 column 1"),
        (b"[1]", "the body is not a JSON object"),
        (b"{}", "`model` is missing"),
        (br#"{"model": 4}"#, "`model` is not a string"),
    ] {
        let error = refused(body, &flags);
        assert_eq!(error["code"], "malformed_request");
        assert_eq!(error["type"], "invalid_request_error");
        assert_eq!(
            error["message"],
            format!("expected {{\"model\": \"<name>\"}}: {detail}")
        );
    }
    let error = refused(br#"{"model": "m", "reload": "yes"}"#, &flags);
    assert_eq!(error["message"], "`reload` must be true or false");
    let error = refused(br#"{"model": "m", "force": null}"#, &["force"]);
    assert_eq!(error["message"], "`force` must be true or false");
}

#[test]
fn s10_22_the_fraction_is_one_when_ready_else_the_share_loaded_at_most_one() {
    let progress = |state, loaded, total| LoadProgress {
        state,
        error: None,
        loaded,
        total,
    };
    assert_eq!(fraction(&progress(State::Ready, 0, 0)), Some(1.0));
    assert_eq!(fraction(&progress(State::Loading, 1, 4)), Some(0.25));
    assert_eq!(fraction(&progress(State::Loading, 9, 4)), Some(1.0));
    assert_eq!(fraction(&progress(State::Unloaded, 4, 4)), Some(1.0));
    assert_eq!(fraction(&progress(State::Loading, 3, 0)), None);
}

#[test]
fn e2_2_the_reader_accepts_the_documented_load_and_unload_examples() {
    let example = include_str!("examples/load_model-request.json");
    let typed: super::LoadRequest = serde_json::from_str(example).unwrap();
    let flags = ["reload", "keep_loaded", "allow_partial_fit"];
    let (model, values) = parse(example.as_bytes(), &flags).unwrap();
    assert_eq!(model, typed.model);
    assert_eq!(
        values,
        [typed.reload, typed.keep_loaded, typed.allow_partial_fit]
    );
    let example = include_str!("examples/unload_model-request.json");
    let typed: super::UnloadRequest = serde_json::from_str(example).unwrap();
    let (model, values) = parse(example.as_bytes(), &["force"]).unwrap();
    assert_eq!((model, values), (typed.model, vec![typed.force]));
}

/// The typed answers send the bytes the `json!` answers before them sent
/// (PLAN-38A.md: key order, and null rather than a missing field).
#[test]
fn typed_answers_send_the_bytes_the_json_answers_sent() {
    let loaded = super::Loaded {
        status: "loaded",
        model: "m".to_owned(),
        evicted: vec!["e".to_owned()],
        context: None,
        max_context: None,
        memory_warning: None,
        cpu_fallback: Some("vulkan_startup_crash"),
    };
    let before = serde_json::json!({"status": "loaded", "model": "m", "evicted": ["e"], "context": null, "max_context": null, "memory_warning": null, "cpu_fallback": "vulkan_startup_crash"});
    assert_eq!(bytes(&loaded), serde_json::to_vec(&before).unwrap());
    let unloaded = super::Unloaded {
        status: "unloaded",
        model: "m".to_owned(),
        was_loaded: true,
    };
    let before = serde_json::json!({"status": "unloaded", "model": "m", "was_loaded": true});
    assert_eq!(bytes(&unloaded), serde_json::to_vec(&before).unwrap());
    for fraction in [None, Some(1.0), Some(0.25)] {
        let progress = super::Progress {
            model: "m".to_owned(),
            phase: "ready",
            bytes_loaded: 7,
            bytes_total: 7,
            fraction,
            error: None,
        };
        let before = serde_json::json!({"model": "m", "phase": "ready", "bytes_loaded": 7, "bytes_total": 7, "fraction": fraction, "error": null});
        assert_eq!(bytes(&progress), serde_json::to_vec(&before).unwrap());
    }
}

/// `value`'s JSON bytes.
fn bytes(value: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
