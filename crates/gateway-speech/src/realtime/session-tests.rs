//! A session's settings per input, its interim epochs, its commit limits,
//! its cancelled passes and its take's failures (S-23.7, S-23.10), and the
//! stop ending it (S-1.24). Ported from Vinnie's `session/tests.rs` and
//! `tests/it/realtime_session/{commit,lifecycle,interim}.rs`.

use super::CANCELLED_PASS_CAPACITY;
use super::MAX_COMMITTED_ITEMS;
use super::Session;
use super::SessionError;
use super::fixture::Source;
use super::fixture::encoded;
use super::fixture::finish;
use super::fixture::on;
use super::fixture::runtime;
use super::fixture::runtime_with;
use super::fixture::session;
use super::fixture::update;
use crate::engine::ScriptedDecoder;
use crate::engine::ScriptedDetector;
use crate::engine::ScriptedModelFactory;
use crate::take::TakeFailure;
use base64::Engine as _;
use std::future::pending;
use std::time::Duration;
fn item_id(session: &Session) -> String {
    session.input().expect("an input").item_id().to_owned()
}

/// Asserts the input refuses more audio naming `cause`, and that its
/// commit ends the item with the failed accurate pass's event.
fn assert_fails_as_precommit(session: &mut Session, cause: &str) {
    let error = session
        .append_base64(&encoded(&[0, 0]))
        .expect_err("the failed input refuses more audio");
    assert!(
        matches!(&error, SessionError::PendingPrecommitFailure(failure)
            if failure.to_string().contains(cause)),
        "{error:?}"
    );
    session.commit().expect("the failed input still commits");
    let events = session.drain_events();
    let [event] = events.as_slice() else {
        panic!("one result: {events:?}");
    };
    let event = serde_json::to_value(event).expect("it serializes");
    assert_eq!(
        event["type"],
        "conversation.item.input_audio_transcription.failed"
    );
    assert_eq!(event["error"]["code"], "precommit_transcription_failed");
}

#[tokio::test]
async fn s23_7_the_first_append_keeps_the_settings_until_the_input_ends() {
    let mut session = session();
    session.update_text(&update("first", true)).unwrap();
    session.append_base64(&encoded(&[1, 2, 3])).unwrap();
    let first = item_id(&session);

    session.update_text(&update("second", false)).unwrap();
    let input = session.input().unwrap();
    assert_eq!(input.item_id(), first);
    assert_eq!(input.snapshot().prompt(), "first");
    assert!(input.snapshot().include_hypothesis());

    session.clear().unwrap();
    session.append_base64(&encoded(&[4, 5, 6])).unwrap();
    let input = session.input().unwrap();
    assert_ne!(input.item_id(), first);
    assert_eq!(input.snapshot().prompt(), "second");
    assert!(!input.snapshot().include_hypothesis());
}

#[tokio::test]
async fn s23_10_a_refused_first_append_opens_no_input() {
    let mut session = session();
    session.update_text(&update("before", false)).unwrap();
    assert!(session.append_base64("not base64").is_err());
    assert!(session.input().is_none());

    session.update_text(&update("after", true)).unwrap();
    session.append_base64(&encoded(&[0, 1])).unwrap();
    assert_eq!(session.input().unwrap().snapshot().prompt(), "after");
}

#[tokio::test]
async fn s23_10_an_append_runs_off_the_runtime_thread_and_a_refused_one_changes_nothing() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    session.append(encoded(&vec![0; 2_400])).await.unwrap();
    let first = item_id(&session);
    let samples = session.input().unwrap().input_samples();

    let refused = session.append("not base64".to_owned()).await;
    assert!(
        matches!(refused, Err(SessionError::InvalidBase64(_))),
        "{refused:?}"
    );
    assert_eq!(item_id(&session), first);
    assert_eq!(session.input().unwrap().input_samples(), samples);
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_a_clear_or_a_new_input_drops_late_interim_results() {
    let mut session = session();
    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    let epoch = session.begin_interim().unwrap();
    assert!(
        session
            .accept_interim(epoch, "current".to_owned())
            .is_some()
    );

    session.clear().unwrap();
    assert!(session.input().is_none());
    assert!(session.accept_interim(epoch, "stale".to_owned()).is_none());

    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    let next = session.begin_interim().unwrap();
    assert_ne!(next, epoch);
    assert!(session.accept_interim(epoch, "stale".to_owned()).is_none());
    assert!(session.accept_interim(next, "fresh".to_owned()).is_some());
}

#[tokio::test]
async fn c9_3_a_late_interim_result_takes_no_event_id() {
    let mut session = session();
    session.append_base64(&encoded(&[0, 0])).unwrap();
    let epoch = session.begin_interim().unwrap();
    let current = session.accept_interim(epoch, "current".to_owned()).unwrap();
    assert_eq!(serde_json::to_value(current).unwrap()["delta"], "current");
    session.clear().unwrap();
    assert!(session.accept_interim(epoch, "stale".to_owned()).is_none());
    assert_eq!(session.next_event_id(), "evt_2", "only one id was used");
}

#[tokio::test]
async fn s23_10_a_fifth_committed_item_is_refused_and_the_same_input_retries() {
    let mut session = session();
    let mut previous = None;
    let mut committed = Vec::new();
    for _ in 0..MAX_COMMITTED_ITEMS {
        session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
        let provisional = item_id(&session);
        let receipt = session.commit().expect("within the limit");
        assert_eq!(receipt.item_id, provisional);
        assert_eq!(receipt.previous_item_id, previous);
        previous = Some(provisional.clone());
        committed.push(provisional);
    }

    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    let retry = item_id(&session);
    assert!(matches!(
        session.commit(),
        Err(SessionError::CommittedItemsAtCapacity)
    ));
    assert_eq!(item_id(&session), retry, "the refusal keeps the input");

    session
        .finalize_completed(&committed[0], "done".to_owned())
        .unwrap();
    session.drain_results();
    assert_eq!(session.commit().unwrap().item_id, retry);
}

#[tokio::test]
async fn s23_10_a_clear_with_eight_cancelled_passes_unfinished_is_audio_queue_lag() {
    assert_eq!(CANCELLED_PASS_CAPACITY, 8);
    let mut session = session();
    for _ in 0..CANCELLED_PASS_CAPACITY {
        session.append_base64(&encoded(&[0, 0])).unwrap();
        session.spawn_interim(pending()).unwrap();
        session.clear().expect("the pass is kept to be waited for");
    }
    assert_eq!(session.canceled_join_count(), CANCELLED_PASS_CAPACITY);

    session.append_base64(&encoded(&[0, 0])).unwrap();
    session.spawn_interim(pending()).unwrap();
    assert!(matches!(
        session.clear(),
        Err(SessionError::CancelJoinAtCapacity)
    ));
    assert!(session.input().is_some(), "the refusal keeps the input");

    session.join_canceled().await.unwrap();
    session.clear().expect("it goes once the passes have ended");
}

#[tokio::test]
async fn s23_10_a_commit_with_eight_cancelled_passes_unfinished_is_refused_and_retries() {
    let mut session = session();
    for _ in 0..CANCELLED_PASS_CAPACITY {
        session.append_base64(&encoded(&[0, 0])).unwrap();
        session.spawn_interim(pending()).unwrap();
        session.clear().unwrap();
    }
    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    let provisional = item_id(&session);
    session.spawn_interim(pending()).unwrap();
    assert!(matches!(
        session.commit(),
        Err(SessionError::CancelJoinAtCapacity)
    ));
    assert_eq!(item_id(&session), provisional);
    session.join_canceled().await.unwrap();
    assert_eq!(session.commit().unwrap().item_id, provisional);
}

#[tokio::test]
async fn s23_7_a_clear_starts_the_audio_over_with_no_odd_byte_kept() {
    let mut reused = session();
    let odd = base64::engine::general_purpose::STANDARD.encode([0x7f]);
    reused.append_base64(&odd).unwrap();
    reused.clear().unwrap();
    reused.append_base64(&encoded(&vec![123; 2_400])).unwrap();

    let mut fresh = session();
    fresh.append_base64(&encoded(&vec![123; 2_400])).unwrap();
    let [reused, fresh] = [&reused, &fresh].map(|session| session.input().unwrap());
    assert_eq!(reused.input_samples(), fresh.input_samples());
    assert_eq!(
        reused.take().retained_range(),
        fresh.take().retained_range()
    );
    assert!(reused.validate_commit().is_ok(), "no half sample is left");
}

#[tokio::test]
async fn s23_10_a_failed_accurate_pass_refuses_appends_and_commits_one_failure() {
    let mut session = session();
    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    let provisional = item_id(&session);
    session
        .record_pending_failure(TakeFailure::Recorded("accurate segment failed".to_owned()))
        .unwrap();
    assert_fails_as_precommit(&mut session, "accurate segment failed");
    let duplicate = session.finalize_failed(&provisional, "duplicate".to_owned());
    assert!(duplicate.is_err(), "the item ended once");
}

#[tokio::test]
async fn s23_7_a_clear_drops_a_failed_accurate_pass_with_its_input() {
    let mut session = session();
    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    session
        .record_pending_failure(TakeFailure::Recorded("discard me".to_owned()))
        .unwrap();
    session.clear().unwrap();
    assert_eq!(session.committed_count(), 0);
    assert!(session.drain_results().is_empty());
    session
        .append_base64(&encoded(&[0, 0]))
        .expect("the next input takes audio");
}

#[tokio::test]
async fn s23_10_a_take_whose_detector_does_not_open_fails_as_a_failed_accurate_pass() {
    let source = Source::failing_from(1, "scripted load failure");
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default());
    let runtime = runtime_with(factory, source, Vec::new(), 15);
    let mut session = on(&runtime);
    session
        .append_base64(&encoded(&vec![16_384; 2_400]))
        .expect("the first append opens the input");
    assert_fails_as_precommit(&mut session, "scripted load failure");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_10_a_detector_failing_mid_take_fails_as_a_failed_accurate_pass() {
    let detector = ScriptedDetector::new([]).with_failure_at(2);
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default());
    let runtime = runtime_with(factory, Source::scripted(detector), Vec::new(), 15);
    let mut session = on(&runtime);
    session
        .append_base64(&encoded(&vec![16_384; 1_200]))
        .unwrap();
    assert!(session.input().unwrap().pending_failure().is_none());
    session
        .append_base64(&encoded(&vec![16_384; 2_400]))
        .expect("the append the detector fails on still appends");
    assert_fails_as_precommit(&mut session, "scripted detector failure at chunk 2");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s1_24_a_stop_ends_an_open_session_at_once_and_waits_for_it() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    session
        .append(encoded(&vec![16_384; 24_000]))
        .await
        .unwrap();

    runtime.end_sessions();
    let engine = session.engine.clone();
    tokio::time::timeout(Duration::from_secs(1), engine.cancelled())
        .await
        .expect("the session's connection loop sees the stop at once");
    assert!(runtime.active().is_none(), "no new session after the stop");
    drop(engine);
    tokio::time::timeout(Duration::from_secs(10), finish(runtime, session))
        .await
        .expect("the stop's wait ends once the session has");
}

#[tokio::test]
async fn s23_2_a_takes_terms_are_the_vocabulary_then_the_prompts() {
    let vocabulary = vec!["WG21".to_owned(), "MCP".to_owned()];
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default());
    let runtime = runtime_with(factory, std::sync::Arc::default(), vocabulary, 15);
    let mut session = on(&runtime);
    session
        .update_text(&update(" GGUF, , Lua ,", false))
        .unwrap();
    session.append_base64(&encoded(&[0, 0])).unwrap();
    assert_eq!(
        session.input().unwrap().take().guidance(),
        ["WG21", "MCP", "GGUF", "Lua"],
        "the vocabulary leads, so a cut glossary keeps it"
    );
    session.clear().unwrap();
    session.update_text(&update("", false)).unwrap();
    session.append_base64(&encoded(&[0, 0])).unwrap();
    assert_eq!(session.input().unwrap().take().guidance(), ["WG21", "MCP"]);
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_10_only_a_failed_append_task_ends_the_session() {
    let mut session = session();
    // Invalid base64 is a recoverable client request error, not a fatal close.
    let bad_append = serde_json::json!({
        "type": "input_audio_buffer.append",
        "audio": "not*base64"
    })
    .to_string();
    let events = session.handle_text(&bad_append).await.unwrap();
    assert_eq!(events.len(), 1);
    let fatal = session.fatal_close(&super::SessionError::AppendTaskFailed);
    assert_eq!(fatal.code, 1011);
    assert_eq!(fatal.events.len(), 1);
}

#[tokio::test]
async fn session_completed_wakes_immediately_on_task_finish_without_polling() {
    let mut session = session();
    session.append_base64(&encoded(&[0; 2_400])).unwrap();
    session
        .spawn_interim(async { "instant wake".to_owned() })
        .unwrap();
    tokio::time::timeout(Duration::from_millis(500), session.completed())
        .await
        .expect("Notify wakes session.completed() as soon as the interim task completes");
    let events = session.collect_completions().await.unwrap();
    assert_eq!(events.len(), 1);
}

#[tokio::test]
async fn unpolled_aborted_interim_tasks_signal_completion_and_never_leak_capacity() {
    let mut session = session();
    for _ in 0..12 {
        session.append_base64(&encoded(&[0; 2_400])).unwrap();
        // Spawn an interim task that never resolves on its own, then abort it
        // immediately on the same turn before Tokio has polled it once.
        session
            .spawn_interim(std::future::pending::<String>())
            .unwrap();
        let clear = serde_json::json!({"type": "input_audio_buffer.clear"}).to_string();
        let out = session.handle_text(&clear).await.unwrap();
        assert_eq!(out.len(), 1);
        tokio::time::timeout(Duration::from_millis(200), session.completed())
            .await
            .expect("aborted unpolled task still signals Notify via pre-spawn guard");
        let _ = session.collect_completions().await.unwrap();
        assert_eq!(session.canceled_join_count(), 0);
    }
}

#[tokio::test]
async fn fatal_close_in_collect_completions_preserves_preceding_events_and_event_ids() {
    let mut session = session();
    let _created = session.initial_event(); // evt_1
    session.append_base64(&encoded(&[0; 2_400])).unwrap();
    let receipt = session.commit().unwrap();
    // Replace the committed item's finalization with a panicking task so
    // `finish_ready()` triggers a 1011 fatal close.
    session
        .committed
        .get_mut(&receipt.item_id)
        .unwrap()
        .replace_finalization_for_test(crate::realtime::TrackedTask::spawn(
            &session.completions,
            async { panic!("boom") },
        ));
    // Also complete a fresh interim pass on a new uncommitted input in the same
    // notification batch.
    session.append_base64(&encoded(&[0; 2_400])).unwrap();
    session
        .spawn_interim(async { "kept before fatal".to_owned() })
        .unwrap();
    tokio::time::timeout(Duration::from_millis(500), session.completed())
        .await
        .unwrap();
    // Ensure the panicking task has also completed before draining.
    while !session
        .committed
        .get(&receipt.item_id)
        .unwrap()
        .finalization_finished()
    {
        tokio::task::yield_now().await;
    }

    let close = session.collect_completions().await.unwrap_err();
    assert_eq!(close.code, 1011);
    assert_eq!(
        close.events.len(),
        2,
        "completed interim delta must be preserved ahead of internal_error"
    );
    let first: serde_json::Value = serde_json::to_value(&close.events[0]).unwrap();
    let second: serde_json::Value = serde_json::to_value(&close.events[1]).unwrap();
    assert_eq!(first["event_id"], "evt_2");
    assert_eq!(first["delta"], "kept before fatal");
    assert_eq!(second["event_id"], "evt_3");
    assert_eq!(second["error"]["code"], "internal_error");
}
