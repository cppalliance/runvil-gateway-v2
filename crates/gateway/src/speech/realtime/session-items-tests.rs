//! Committed items finishing (S-23.7, S-23.10): each with its own text in
//! any order, a failed accurate pass reported at the next append and at
//! commit, a window the 30-second limit cannot copy skipped, and every
//! pass carrying the stop's flag (S-1.24). Ported from Vinnie's
//! `session/items-tests.rs` and `tests/it/realtime_session/finalization.rs`.

use super::Session;
use super::SessionError;
use super::fixture::encoded;
use super::fixture::finish;
use super::fixture::on;
use super::fixture::runtime;
use super::fixture::session;
use super::fixture::update;
use crate::speech::engine::ScriptedDecoder;
use crate::speech::realtime::FinalizationError;
use crate::speech::realtime::InputSnapshot;
use crate::speech::realtime::ItemFailure;
use crate::speech::realtime::ItemResult;
use crate::speech::realtime::MailboxError;
use crate::speech::realtime::UncommittedInput;
use crate::speech::take::TakeFailure;
use std::sync::atomic::Ordering;
use std::time::Duration;
const COMMITTED_ITEMS: usize = 4;

/// One second of loud audio, then three of silence, which closes a stretch.
fn closed_stretch() -> String {
    let mut samples = vec![16_384; 24_000];
    samples.extend(vec![0; 72_000]);
    encoded(&samples)
}

#[tokio::test]
async fn s23_7_an_unknown_item_or_one_with_no_completion_cannot_be_awaited() {
    let mut session = session();
    let unknown = session.finish_finalization("missing").await;
    assert!(matches!(
        unknown,
        Err(SessionError::Mailbox(MailboxError::UnknownItem))
    ));
    // An input whose accurate pass failed commits with no completion.
    session.append_base64(&encoded(&vec![0; 2_400])).unwrap();
    session
        .record_pending_failure(TakeFailure::Recorded("failed".to_owned()))
        .unwrap();
    let item_id = session.commit().unwrap().item_id;
    let error = session.finish_finalization(&item_id).await.unwrap_err();
    assert!(matches!(
        error,
        SessionError::Finalization(FinalizationError::NotFinalizing)
    ));
}

#[tokio::test]
async fn s23_7_a_window_the_30_second_limit_cannot_copy_is_skipped_and_the_item_completes() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    accurate.push_text("final words");
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    session.input = Some(
        UncommittedInput::first_append_with_pcm_limit(
            "item_pcm_budget".to_owned(),
            InputSnapshot::new(String::new(), true),
            session.engine.clone(),
            &encoded(&vec![16_384; 12_000]),
            8_000,
        )
        .unwrap(),
    );
    for tick in 1..=2 {
        session.schedule_interim().expect("skipped, not an error");
        assert!(session.interim_task.is_none(), "tick {tick} starts no pass");
    }
    assert!(interim.requests().is_empty());

    let item_id = session.commit().expect("still committable").item_id;
    session.finish_finalization(&item_id).await.unwrap();
    let results = session.drain_results();
    let [ItemResult::Completed { transcript, .. }] = results.as_slice() else {
        panic!("the item completes: {results:?}");
    };
    assert_eq!(transcript, "final words");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_four_items_finish_in_any_order_each_with_its_own_text() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    for index in 0..COMMITTED_ITEMS {
        accurate.push_text(format!("result-{index}"));
    }
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    let mut ids = Vec::new();
    for index in 0..COMMITTED_ITEMS {
        session
            .update_text(&update(&format!("prompt-{index}"), true))
            .unwrap();
        session.append_base64(&encoded(&vec![512; 12_000])).unwrap();
        ids.push(session.commit().unwrap().item_id);
    }
    for (index, item_id) in ids.iter().enumerate().rev() {
        let prompt = format!("prompt-{index}");
        assert_eq!(
            session.committed_prompt_and_guidance(item_id),
            Some((prompt.as_str(), [prompt.clone()].as_slice()))
        );
        session.finish_finalization(item_id).await.unwrap();
    }
    assert_eq!(session.finalizing_count(), 0);
    let results = session.drain_results();
    let finished = results.iter().map(ItemResult::item_id).collect::<Vec<_>>();
    let reversed = ids.iter().rev().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(finished, reversed, "results come in the order they finish");
    let requests = accurate.requests();
    for result in &results {
        let ItemResult::Completed {
            item_id,
            transcript,
            ..
        } = result
        else {
            panic!("every item completes: {result:?}");
        };
        let index = ids.iter().position(|id| id == item_id).unwrap();
        let prompt = format!("prompt-{index}");
        let request = requests
            .iter()
            .position(|request| request.guidance() == [prompt.as_str()])
            .expect("each item's pass is steered by its own prompt");
        assert_eq!(transcript, &format!("result-{request}"));
    }
    finish(runtime, session).await;
}

#[tokio::test]
async fn s1_24_every_live_pass_carries_the_stop_flag() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    interim.push_text("provisional");
    accurate.push_text("authoritative");
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    session
        .append_base64(&encoded(&vec![16_384; 24_000]))
        .unwrap();
    session.schedule_interim().unwrap();
    session.finish_interim().await.unwrap();
    let item_id = session.commit().unwrap().item_id;
    session.finish_finalization(&item_id).await.unwrap();

    let (interim_requests, final_requests) = (interim.requests(), accurate.requests());
    assert_eq!(interim_requests.len(), 1);
    assert!(!final_requests.is_empty());
    for request in interim_requests.iter().chain(&final_requests) {
        let flag = request.cancellation().expect("every pass carries the flag");
        assert!(!flag.load(Ordering::Acquire), "unset while running");
    }
    finish(runtime, session).await;
}

async fn wait_for_failure(session: &Session) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while session.input().unwrap().pending_failure().is_none() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the accurate pass fails");
}

#[tokio::test]
async fn s23_10_a_failed_accurate_pass_is_refused_at_the_next_append_and_ends_the_item() {
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    accurate.push_error("late accurate failure");
    let runtime = runtime(&interim, &accurate);
    let mut session = on(&runtime);
    session.append_base64(&closed_stretch()).unwrap();
    wait_for_failure(&session).await;

    let error = session.append_base64(&encoded(&[1, 2])).unwrap_err();
    assert!(
        matches!(error, SessionError::PendingPrecommitFailure(_)),
        "{error:?}"
    );
    let item_id = session.commit().expect("the failed input commits").item_id;
    assert_eq!(session.finalizing_count(), 0, "nothing more is transcribed");
    let results = session.drain_results();
    let [
        ItemResult::Failed {
            item_id: failed,
            failure: ItemFailure::Precommit(_),
        },
    ] = results.as_slice()
    else {
        panic!("one failed item: {results:?}");
    };
    assert_eq!(failed, &item_id);
    finish(runtime, session).await;
}
