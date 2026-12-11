//! The time limits of a relayed reply, plain and streamed (S-8.5 to S-8.7).

use super::super::limits::Clock;
use super::super::limits::Limits;
use super::Events;
use super::Piece;
use super::Plain;
use super::tests::NOW;
use super::tests::bytes;
use axum::body::Bytes;
use serde_json::json;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
/// Limits of `keepalive`, `first_word` and `stall`, in milliseconds.
fn millis(keepalive: u64, first_word: Option<u64>, stall: u64) -> Limits {
    Limits {
        keepalive: Duration::from_millis(keepalive),
        first_word: first_word.map(Duration::from_millis),
        stall: Duration::from_millis(stall),
    }
}

/// Sends `pieces` (each after `pause`) into a new channel, then nothing
/// more, for ever; the channel's receiver, and a sender that tells whether
/// the receiver was closed (the model server's reply dropped).
fn feed(pieces: Vec<(Duration, Piece)>) -> (mpsc::Receiver<Piece>, mpsc::Sender<Piece>) {
    let (sender, receiver) = mpsc::channel(16);
    let watch = sender.clone();
    tokio::spawn(async move {
        for (pause, piece) in pieces {
            tokio::time::sleep(pause).await;
            if sender.send(piece).await.is_err() {
                return;
            }
        }
        sender.closed().await;
    });
    (receiver, watch)
}

/// Feeds `pieces` to a relayed stream whose clock started `before` ago,
/// within `limits`: what it sends, how long it took, and whether it dropped
/// the model server's reply.
async fn timed(
    pieces: Vec<(Duration, Piece)>,
    limits: Limits,
    before: Duration,
) -> (String, Duration, bool) {
    let (receiver, watch) = feed(pieces);
    let started = Instant::now();
    let clock = Clock::start(limits, started.checked_sub(before).unwrap());
    let mut events = Events::new(receiver, clock, "m", super::Shape::Chat);
    let mut out = Vec::new();
    while let Some(bytes) = events.next().await {
        out.extend_from_slice(&bytes);
    }
    let took = started.elapsed();
    (String::from_utf8(out).unwrap(), took, watch.is_closed())
}

/// The Gateway's error event with `message` and `code` (S-8.7).
fn gateway_error(message: &str, code: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"error": {"message": message, "type": "server_error", "code": code}})
    )
}

const MS: Duration = Duration::from_millis(1);

#[tokio::test]
async fn s8_5_s8_7_a_first_word_that_never_comes_ends_the_stream_with_its_error_event() {
    let (out, took, dropped) = timed(vec![], millis(100, Some(300), 60_000), Duration::ZERO).await;
    let rest = out.replace(": keep-alive\n\n", "");
    assert_eq!(
        rest,
        gateway_error("no reply within 0 s", "first_token_timeout")
    );
    assert!(out.starts_with(": keep-alive\n\n"), "{out:?}");
    assert!(took >= 290 * MS, "{took:?}");
    assert!(dropped, "the model server's reply was not dropped");
}

#[tokio::test]
async fn s8_5_time_before_the_headers_counts_against_the_first_word() {
    // 250 ms went by before the reply's headers; the first word 100 ms
    // later is too late for a 300 ms limit.
    let (out, took, _) = timed(
        vec![(100 * MS, bytes("data: {\"a\":1}\n\n"))],
        millis(5000, Some(300), 60_000),
        250 * MS,
    )
    .await;
    assert_eq!(
        out,
        gateway_error("no reply within 0 s", "first_token_timeout")
    );
    assert!(took < 100 * MS, "{took:?}");
}

#[tokio::test]
async fn s8_5_progress_restarts_the_first_word_clock_but_is_not_the_first_word() {
    let progress = |processed: u32| {
        Piece::Bytes(Bytes::from(format!(
            "data: {}\n\n",
            json!({"choices": [], "prompt_progress": {"processed": processed, "total": 99}})
        )))
    };
    let (out, took, dropped) = timed(
        vec![
            (200 * MS, progress(10)),
            (200 * MS, progress(20)),
            // Not larger: does not start the clock again.
            (200 * MS, progress(20)),
        ],
        millis(5000, Some(300), 60_000),
        Duration::ZERO,
    )
    .await;
    // Ends 300 ms after the progress at 400 ms, not after the one at 600.
    assert!(took >= 690 * MS && took < 850 * MS, "{took:?}");
    assert!(
        out.ends_with(&gateway_error("no reply within 0 s", "first_token_timeout")),
        "{out:?}"
    );
    assert_eq!(out.matches("prompt_progress").count(), 3, "{out:?}");
    assert!(dropped);
}

#[tokio::test]
async fn s8_5_s8_6_before_the_first_word_progress_comments_and_part_events_never_start_the_stall_limit()
 {
    // The owner's answer to OVERNIGHT-DECISIONS.md 64 b: reading the prompt
    // counts under the first-word limit only. Gaps of 200 ms between
    // pieces, with a 100 ms stall limit, before the first word.
    let progress = |processed: u32| {
        Piece::Bytes(Bytes::from(format!(
            "data: {}\n\n",
            json!({"choices": [], "prompt_progress": {"processed": processed, "total": 99}})
        )))
    };
    let (out, _, _) = timed(
        vec![
            (200 * MS, bytes(": processing\n\n")),
            (200 * MS, progress(10)),
            (200 * MS, bytes("data: {\"choices\":[],\"prompt_")),
            (200 * MS, bytes("progress\":{\"processed\":20}}\n\n")),
            (200 * MS, bytes("data: {\"a\":1}\n\ndata: [DONE]\n\n")),
            (NOW, Piece::End),
        ],
        millis(5000, Some(10_000), 100),
        Duration::ZERO,
    )
    .await;
    assert!(!out.contains("error"), "{out:?}");
    assert!(
        out.ends_with("data: {\"a\":1}\n\ndata: [DONE]\n\n"),
        "{out:?}"
    );
    // A part event held before the first word: the first-word limit ends it.
    let (out, took, _) = timed(
        vec![(NOW, bytes("data: {\"a\""))],
        millis(5000, Some(400), 100),
        Duration::ZERO,
    )
    .await;
    assert_eq!(
        out,
        gateway_error("no reply within 0 s", "first_token_timeout")
    );
    assert!(took >= 390 * MS, "{took:?}");
}

#[tokio::test]
async fn s8_5_a_model_servers_comment_is_not_the_first_word_and_is_passed_on() {
    let (out, took, dropped) = timed(
        vec![(NOW, bytes(": processing\n\n"))],
        millis(5000, Some(300), 1000),
        Duration::ZERO,
    )
    .await;
    assert_eq!(
        out,
        format!(
            ": processing\n\n{}",
            gateway_error("no reply within 0 s", "first_token_timeout")
        )
    );
    assert!(took >= 290 * MS && took < 900 * MS, "{took:?}");
    assert!(dropped);
}

#[tokio::test]
async fn s8_5_s8_6_blank_lines_and_events_without_data_before_the_first_word_never_start_the_stall_limit()
 {
    // D-128, D-129: gaps of 200 ms, with a 100 ms stall limit, between blank
    // lines and events without `data:`, all passed on as they came.
    let lead = "\n\nevent: ping\n\nid: 1\nretry: 50\n\n";
    let (out, _, _) = timed(
        vec![
            (200 * MS, bytes("\n\n")),
            (200 * MS, bytes("event: ping\n\n")),
            (200 * MS, bytes("id: 1\nretry: 50\n\n")),
            (200 * MS, bytes("data: {\"a\":1}\n\ndata: [DONE]\n\n")),
            (NOW, Piece::End),
        ],
        millis(5000, Some(10_000), 100),
        Duration::ZERO,
    )
    .await;
    assert_eq!(out, format!("{lead}data: {{\"a\":1}}\n\ndata: [DONE]\n\n"));
    // Then nothing: the first-word limit ends it, not the stall limit.
    let (out, took, dropped) = timed(
        vec![(NOW, bytes(lead))],
        millis(5000, Some(400), 100),
        Duration::ZERO,
    )
    .await;
    assert_eq!(
        out,
        format!(
            "{lead}{}",
            gateway_error("no reply within 0 s", "first_token_timeout")
        )
    );
    assert!(took >= 390 * MS, "{took:?}");
    assert!(dropped);
}

#[tokio::test]
async fn s8_6_after_the_first_word_a_model_servers_comment_still_keeps_the_stall_clock_back() {
    let (out, _, _) = timed(
        vec![
            (NOW, bytes("data: {\"a\":1}\n\n")),
            (150 * MS, bytes(": still here\n\n")),
            (150 * MS, bytes(": still here\n\n")),
            (150 * MS, bytes("data: [DONE]\n\n")),
            (NOW, Piece::End),
        ],
        millis(5000, Some(10_000), 300),
        Duration::ZERO,
    )
    .await;
    assert!(!out.contains("error"), "{out:?}");
    assert!(out.ends_with("data: [DONE]\n\n"), "{out:?}");
}

#[tokio::test]
async fn s8_6_s8_7_a_stall_mid_stream_ends_it_and_keep_alives_do_not_reset_the_clock() {
    let (out, took, dropped) = timed(
        vec![(NOW, bytes("data: {\"a\":1}\n\ndata: {\"b\""))],
        millis(50, Some(10_000), 400),
        Duration::ZERO,
    )
    .await;
    // Held in the middle of an event: no keep-alive, and the half event is
    // dropped; the error stands on its own.
    assert_eq!(
        out,
        format!(
            "data: {{\"a\":1}}\n\n{}",
            gateway_error("the reply stalled for 0 s", "stream_stall_timeout")
        )
    );
    assert!(took >= 390 * MS, "{took:?}");
    assert!(dropped);
    // Between events: keep-alives every 50 ms, and still the stall at 400.
    let (out, took, _) = timed(
        vec![(NOW, bytes("data: {\"a\":1}\n\n"))],
        millis(50, Some(10_000), 400),
        Duration::ZERO,
    )
    .await;
    assert!(out.matches(": keep-alive\n\n").count() >= 4, "{out:?}");
    assert!(out.ends_with(&gateway_error(
        "the reply stalled for 0 s",
        "stream_stall_timeout"
    )));
    assert!(took >= 390 * MS && took < 700 * MS, "{took:?}");
}

#[tokio::test]
async fn s8_5_s8_6_a_slow_but_steady_stream_is_never_cut() {
    // Each piece well within the stall limit (100 ms of 600, room for a busy
    // computer); the whole more than three times longer than both limits.
    let mut pieces: Vec<(Duration, Piece)> = (0..20)
        .map(|_| (100 * MS, bytes("data: {\"a\":1}\n\n")))
        .collect();
    pieces.push((100 * MS, bytes("data: [DONE]\n\n")));
    pieces.push((NOW, Piece::End));
    let (out, took, _) = timed(pieces, millis(5000, Some(600), 600), Duration::ZERO).await;
    assert!(took >= 2000 * MS, "{took:?}");
    assert!(!out.contains("error"), "{out:?}");
    assert_eq!(out.matches("data: {\"a\":1}").count(), 20);
    assert!(out.ends_with("data: [DONE]\n\n"));
}

#[tokio::test]
async fn s8_6_nothing_is_added_after_done_when_the_model_server_then_stalls() {
    let (out, _, dropped) = timed(
        vec![(NOW, bytes("data: {\"a\":1}\n\ndata: [DONE]\n\n"))],
        millis(5000, None, 200),
        Duration::ZERO,
    )
    .await;
    assert_eq!(out, "data: {\"a\":1}\n\ndata: [DONE]\n\n");
    assert!(dropped);
}

/// What a plain body relays from `pieces` within `limits`: its bytes, the
/// reason it was cut off, if it was, and whether it dropped the model
/// server's reply.
async fn plain(pieces: Vec<(Duration, Piece)>, limits: Limits) -> (String, Option<String>, bool) {
    let (receiver, watch) = feed(pieces);
    let mut body = Plain::new(
        receiver,
        Clock::start(limits, Instant::now()),
        super::Shape::Chat,
    );
    let mut out = Vec::new();
    let mut cut = None;
    while let Some(next) = body.next().await {
        match next {
            Ok(bytes) => out.extend_from_slice(&bytes),
            Err(error) => {
                cut = Some(error.to_string());
                break;
            }
        }
    }
    (String::from_utf8(out).unwrap(), cut, watch.is_closed())
}

#[tokio::test]
async fn s8_5_s8_6_a_plain_reply_is_cut_off_when_its_body_is_late_or_stalls() {
    let limits = millis(50, Some(300), 300);
    let (out, cut, dropped) = plain(vec![], limits).await;
    assert_eq!(
        (out.as_str(), cut.as_deref(), dropped),
        ("", Some("no reply within 0 s"), true)
    );
    let (out, cut, dropped) = plain(vec![(NOW, bytes("{\"id\":"))], limits).await;
    assert_eq!(
        (out.as_str(), cut.as_deref(), dropped),
        ("{\"id\":", Some("the reply stalled for 0 s"), true)
    );
    // Slow but steady: whole.
    let pieces = vec![
        (200 * MS, bytes("{\"id\":")),
        (200 * MS, bytes("1,")),
        (200 * MS, bytes("\"x\":2}")),
        (NOW, Piece::End),
    ];
    let (out, cut, _) = plain(pieces, limits).await;
    assert_eq!((out.as_str(), cut), ("{\"id\":1,\"x\":2}", None));
}

#[tokio::test]
async fn s8_5_s8_6_a_plain_reply_waits_for_its_first_bytes_under_the_first_word_limit_only() {
    // Its first bytes are its first word; before them a stall limit far
    // shorter than the gap never runs.
    let pieces = vec![(300 * MS, bytes("{\"id\":1}")), (NOW, Piece::End)];
    let (out, cut, _) = plain(pieces, millis(50, Some(5000), 100)).await;
    assert_eq!((out.as_str(), cut), ("{\"id\":1}", None));
    // With no first-word limit, nothing runs before them either.
    let pieces = vec![(300 * MS, bytes("{\"id\":1}")), (NOW, Piece::End)];
    let (out, cut, _) = plain(pieces, millis(50, None, 100)).await;
    assert_eq!((out.as_str(), cut), ("{\"id\":1}", None));
}
