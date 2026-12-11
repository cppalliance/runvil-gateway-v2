//! The interim updates a session sends (S-23.1, S-23.7, C-9.3): hypothesis
//! revisions that move only when the text shown changes, a plain client's
//! deltas holding back two agreed words, and landed accurate text sent
//! without another interim pass. Ported from Vinnie's
//! `session/route-tests.rs`.

use super::InterimEpoch;
use super::InterimTaskOutput;
use super::Session;
use super::fixture::HYPOTHESIS;
use super::fixture::session;
use super::sample_millis;
use crate::speech::engine::DecodeOutput;
use base64::Engine as _;
use serde_json::Value;
use std::ops::Range;
#[path = "session-gated-tests.rs"]
mod gated;

#[test]
fn c9_3_sample_milliseconds_are_exact_up_to_the_largest_count() {
    assert_eq!(sample_millis(18_446_744_073_709_550), 1_152_921_504_606_846);
    assert_eq!(sample_millis(18_446_744_073_709_551), 1_152_921_504_606_846);
    assert_eq!(sample_millis(18_446_744_073_709_552), 1_152_921_504_606_847);
    assert_eq!(sample_millis(18_446_744_073_709_553), 1_152_921_504_606_847);
    assert_eq!(sample_millis(u64::MAX), 1_152_921_504_606_846_975);
}

fn append_committable(session: &mut Session) {
    let audio = base64::engine::general_purpose::STANDARD.encode([0_u8; 4_800]);
    session.append_base64(&audio).unwrap();
}

fn session_including(include: &[&str]) -> Session {
    let mut session = session();
    let update = serde_json::json!({
        "type": "session.update",
        "session": {"type": "transcription", "include": include}
    });
    session.update_text(&update.to_string()).unwrap();
    append_committable(&mut session);
    session
}

fn hypothesis_session() -> Session {
    session_including(&[HYPOTHESIS])
}

fn accept_event(
    session: &mut Session,
    epoch: InterimEpoch,
    window: Range<u64>,
    transcript: &str,
) -> Option<Value> {
    let item_id = session.input().unwrap().item_id().to_owned();
    session
        .accept_scheduled_interim(InterimTaskOutput::Decode {
            epoch,
            item_id,
            segment_start: 0,
            audio_start: window.start,
            audio_end: window.end,
            transcript: Ok(DecodeOutput::new(transcript)),
        })
        .unwrap()
        .map(|event| serde_json::to_value(event).unwrap())
}

fn accept(
    session: &mut Session,
    epoch: InterimEpoch,
    window: Range<u64>,
    transcript: &str,
) -> Option<u64> {
    accept_event(session, epoch, window, transcript)
        .map(|event| event["revision"].as_u64().unwrap())
}

#[tokio::test]
async fn c9_3_an_unchanged_hypothesis_keeps_its_revision() {
    let mut session = hypothesis_session();
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    assert_eq!(
        accept(&mut session, epoch, 0..24_000, "alpha beta"),
        Some(2),
        "agreement half a second later moves the text from tentative to agreed"
    );
    assert_eq!(
        accept(&mut session, epoch, 0..32_000, "alpha beta"),
        Some(2)
    );
}

#[tokio::test]
async fn c9_3_a_suppressed_hypothesis_keeps_the_revision_and_the_next_change_takes_the_next() {
    let mut session = hypothesis_session();
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    assert_eq!(
        accept(&mut session, epoch, 8_000..24_000, "zulu yankee"),
        None,
        "a sliding window with no overlap is suppressed"
    );
    assert_eq!(session.hypothesis_revision, 1);
    assert_eq!(
        accept(&mut session, epoch, 0..20_000, "alpha beta gamma"),
        Some(2)
    );
}

#[tokio::test]
async fn c9_3_a_new_input_after_a_clear_or_commit_starts_again_at_revision_one() {
    let mut session = hypothesis_session();
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    session.clear().unwrap();

    append_committable(&mut session);
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    let receipt = session.commit().unwrap();
    session.take_pending_interim(&receipt.item_id);

    append_committable(&mut session);
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
}

fn accept_delta(
    session: &mut Session,
    epoch: InterimEpoch,
    window: Range<u64>,
    transcript: &str,
) -> Option<String> {
    accept_event(session, epoch, window, transcript).map(|event| {
        assert_eq!(
            event["type"],
            "conversation.item.input_audio_transcription.delta"
        );
        event["delta"].as_str().unwrap().to_owned()
    })
}

fn commit_rest(session: &mut Session) -> Vec<String> {
    let receipt = session.commit().unwrap();
    session
        .take_pending_interim(&receipt.item_id)
        .into_iter()
        .map(|event| {
            let event = serde_json::to_value(event).unwrap();
            event["delta"].as_str().unwrap().to_owned()
        })
        .collect()
}

#[tokio::test]
async fn s23_1_a_plain_session_gets_agreed_text_before_commit_holding_back_two_words() {
    let mut session = session_including(&[]);
    let epoch = session.begin_interim().unwrap();
    let mut sent = Vec::new();
    for (window, transcript) in [
        (0..16_000, "alpha beta"),
        (0..24_000, "alpha beta"),
        (0..32_000, "alpha beta gamma"),
        (0..40_000, "alpha beta gamma"),
        (0..48_000, "alpha beta gamma delta"),
        (0..56_000, "alpha beta gamma delta"),
    ] {
        sent.push(accept_delta(&mut session, epoch, window, transcript));
    }
    assert_eq!(
        sent,
        [
            None,
            None,
            None,
            Some("alpha".to_owned()),
            None,
            Some(" beta".to_owned()),
        ],
        "two agreed words are held back and each delta adds to the last"
    );
    assert_eq!(
        commit_rest(&mut session),
        [" gamma delta"],
        "the commit sends the held-back words"
    );
}

#[tokio::test]
async fn s23_1_finalized_text_streams_whole_and_a_diverging_rewrite_sends_nothing() {
    for (finalized, expected) in [
        ("alpha beta gamma delta", Some(" beta gamma delta")),
        ("omega beta gamma delta", None),
    ] {
        let mut session = session_including(&[]);
        let epoch = session.begin_interim().unwrap();
        assert_eq!(
            accept_delta(&mut session, epoch, 0..16_000, "alpha beta gamma"),
            None
        );
        assert_eq!(
            accept_delta(&mut session, epoch, 0..24_000, "alpha beta gamma").as_deref(),
            Some("alpha")
        );
        record_final(&session, finalized, Some(24_000));
        assert_eq!(
            accept_delta(&mut session, epoch, 24_000..40_000, "epsilon").as_deref(),
            expected,
            "{finalized}"
        );
        assert!(commit_rest(&mut session).is_empty(), "{finalized}");
    }
}

#[tokio::test]
async fn s23_1_stable_text_short_of_what_was_sent_resumes_with_only_the_words_past_it() {
    let mut session = session_including(&[]);
    let epoch = session.begin_interim().unwrap();
    let text = "alpha beta gamma delta";
    assert_eq!(accept_delta(&mut session, epoch, 0..16_000, text), None);
    assert_eq!(
        accept_delta(&mut session, epoch, 0..24_000, text).as_deref(),
        Some("alpha beta")
    );
    record_final(&session, "alpha", Some(24_000));
    let next = "beta gamma delta epsilon";
    assert_eq!(
        accept_delta(&mut session, epoch, 24_000..40_000, next),
        None,
        "a final covering fewer words than were sent sends nothing"
    );
    assert_eq!(
        accept_delta(&mut session, epoch, 24_000..48_000, next).as_deref(),
        Some(" gamma"),
        "agreement past what was sent resumes with only the new word"
    );
    assert_eq!(commit_rest(&mut session), [" delta epsilon"]);
}

fn finalized_update(session: &mut Session) -> Option<Value> {
    session
        .finalized_update()
        .unwrap()
        .map(|event| serde_json::to_value(event).unwrap())
}

fn record_final(session: &Session, text: &str, samples: Option<u64>) {
    session
        .input()
        .unwrap()
        .take()
        .record_finalized_through(text, samples);
}

#[tokio::test]
async fn c9_3_a_landed_final_reaches_a_hypothesis_client_without_another_interim_pass() {
    let mut session = hypothesis_session();
    let epoch = session.begin_interim().unwrap();
    assert_eq!(accept(&mut session, epoch, 0..16_000, "ask not."), Some(1));
    assert_eq!(accept(&mut session, epoch, 0..24_000, "ask not."), Some(2));
    assert_eq!(finalized_update(&mut session), None, "nothing landed yet");

    record_final(&session, "Ask not.", Some(24_000));
    let event = finalized_update(&mut session).expect("the landed final is sent");
    assert_eq!(event["revision"], 3);
    assert_eq!(event["finalized"], "Ask not.");
    assert_eq!(event["agreed"], "");
    assert_eq!(event["tentative"], "");
    assert_eq!(
        (&event["audio_start_ms"], &event["audio_end_ms"]),
        (&Value::from(1_500), &Value::from(1_500)),
        "no window was decoded, so the span is empty at the latest window's end"
    );
    assert_eq!(finalized_update(&mut session), None, "each outcome once");
}

#[tokio::test]
async fn c9_3_an_outcome_that_changes_nothing_shown_sends_nothing() {
    let mut session = hypothesis_session();
    record_final(&session, "", None);
    assert_eq!(finalized_update(&mut session), None);

    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    record_final(&session, "", None);
    assert_eq!(finalized_update(&mut session), None);
    assert_eq!(session.hypothesis_revision, 1);
}

#[tokio::test]
async fn s23_1_a_landed_final_streams_its_added_words_to_a_plain_client() {
    let mut session = session_including(&[]);
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept_delta(&mut session, epoch, 0..16_000, "alpha beta gamma"),
        None
    );
    assert_eq!(
        accept_delta(&mut session, epoch, 0..24_000, "alpha beta gamma").as_deref(),
        Some("alpha")
    );
    record_final(&session, "alpha beta gamma.", Some(24_000));
    let event = finalized_update(&mut session).expect("the final adds to what was sent");
    assert_eq!(
        event["type"],
        "conversation.item.input_audio_transcription.delta"
    );
    assert_eq!(event["delta"], " beta gamma.");
    assert!(commit_rest(&mut session).is_empty());
}

#[tokio::test]
async fn c9_3_an_unchanged_hypothesis_keeps_its_revision_for_a_new_window() {
    let mut session = hypothesis_session();
    let epoch = session.begin_interim().unwrap();
    assert_eq!(
        accept(&mut session, epoch, 0..16_000, "alpha beta"),
        Some(1)
    );
    assert_eq!(
        accept(&mut session, epoch, 0..24_000, "alpha beta"),
        Some(2)
    );
    record_final(&session, "", None);
    assert_eq!(
        accept(&mut session, epoch, 0..32_000, "alpha beta"),
        Some(2)
    );
}
