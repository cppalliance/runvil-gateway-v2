use super::Clock;
use super::Expired;
use super::Kind;
use super::Limits;
use super::kind;
use serde_json::json;
use std::time::Duration;
use tokio::time::Instant;
const SECOND: Duration = Duration::from_secs(1);

fn limits(first_word: Option<u64>, stall: u64) -> Limits {
    Limits::from_seconds(5, first_word.unwrap_or(0), stall)
}

#[test]
fn s8_5_s8_6_the_settings_seconds_become_the_limits_and_0_is_no_first_word_limit() {
    assert_eq!(
        Limits::from_seconds(5, 1200, 120),
        Limits {
            keepalive: 5 * SECOND,
            first_word: Some(1200 * SECOND),
            stall: 120 * SECOND,
        }
    );
    assert_eq!(Limits::from_seconds(5, 0, 120).first_word, None);
    // A first-word limit too far away to count is none, never a panic.
    let clock = Clock::start(Limits::from_seconds(5, u64::MAX, 1), Instant::now());
    assert_eq!(clock.first_by(), None);
}

#[test]
fn s8_5_the_headers_and_first_word_share_one_deadline_from_the_start() {
    let start = Instant::now();
    let clock = Clock::start(limits(Some(20), 120), start);
    assert_eq!(clock.first_by(), Some(start + 20 * SECOND));
    assert_eq!(
        clock.next(),
        Some((start + 20 * SECOND, Expired::FirstWord))
    );
    // No first-word limit and nothing come yet: nothing runs.
    assert_eq!(Clock::start(limits(None, 120), start).next(), None);
}

#[test]
fn s8_6_s8_5_the_stall_clock_runs_only_after_the_first_word() {
    // Before the first word only the first-word limit runs, whatever bytes
    // come (the owner's answer to OVERNIGHT-DECISIONS.md 64 b).
    let start = Instant::now();
    let mut clock = Clock::start(limits(Some(20), 3), start);
    clock.piece(start + SECOND);
    assert_eq!(
        clock.next(),
        Some((start + 20 * SECOND, Expired::FirstWord))
    );
    clock.piece(start + 18 * SECOND);
    clock.first_word(start + 18 * SECOND);
    assert_eq!(clock.next(), Some((start + 21 * SECOND, Expired::Stall)));
    clock.piece(start + 25 * SECOND);
    assert_eq!(clock.next(), Some((start + 28 * SECOND, Expired::Stall)));
    // Without a first-word limit, nothing runs before the first word, and
    // the stall clock alone after it.
    let mut clock = Clock::start(limits(None, 3), start);
    clock.piece(start);
    assert_eq!(clock.next(), None);
    clock.piece(start + 9 * SECOND);
    clock.first_word(start + 9 * SECOND);
    assert_eq!(clock.next(), Some((start + 12 * SECOND, Expired::Stall)));
}

#[test]
fn s8_5_growing_progress_restarts_the_first_word_clock_and_is_not_the_first_word() {
    let start = Instant::now();
    let mut clock = Clock::start(limits(Some(10), 120), start);
    let event = |processed: u64| {
        let data = json!({"choices": [], "prompt_progress": {"total": 100, "cache": 0, "processed": processed, "time_ms": 5}});
        format!("data: {data}\n\n").into_bytes()
    };
    clock.event(&event(10), start + 4 * SECOND);
    assert_eq!(clock.first_by(), Some(start + 14 * SECOND));
    // Not larger than before: no restart.
    clock.event(&event(10), start + 6 * SECOND);
    assert_eq!(clock.first_by(), Some(start + 14 * SECOND));
    clock.event(&event(50), start + 8 * SECOND);
    assert_eq!(clock.first_by(), Some(start + 18 * SECOND));
    // Any other event carrying data is the first word.
    clock.event(b"event: ping\ndata: {}\n\n", start + 9 * SECOND);
    assert_eq!(clock.first_by(), None);
    // Once it came, nothing starts it again.
    clock.event(&event(90), start + 10 * SECOND);
    assert_eq!(clock.first_by(), None);
}

#[test]
fn s8_5_a_model_servers_comment_is_not_the_first_word() {
    // The owner's answer to OVERNIGHT-DECISIONS.md 64 a.
    let start = Instant::now();
    let mut clock = Clock::start(limits(Some(10), 120), start);
    for comment in [&b": processing\n\n"[..], b":\r\n\r\n", b": one\n: two\n\n"] {
        clock.event(comment, start + 4 * SECOND);
        assert_eq!(clock.first_by(), Some(start + 10 * SECOND), "{comment:?}");
        assert_eq!(
            clock.next(),
            Some((start + 10 * SECOND, Expired::FirstWord))
        );
    }
    // A comment line beside data: the data decides.
    clock.event(b": note\ndata: {\"a\":1}\n\n", start + 5 * SECOND);
    assert_eq!(clock.first_by(), None);
}

#[test]
fn s8_5_s8_6_blank_lines_and_events_without_data_are_not_the_first_word() {
    // D-129: only an event carrying `data:` (not progress) is the first
    // word; blank lines and events of `event:`, `id:` or `retry:` lines
    // alone neither count nor restart the first-word clock (D-128: so the
    // stall clock does not start either).
    let start = Instant::now();
    let mut clock = Clock::start(limits(Some(10), 3), start);
    for event in [
        &b"\n\n"[..],
        b"\r\n\r\n",
        b"\n",
        b"event: ping\n\n",
        b"id: 7\n\n",
        b"retry: 100\nevent: x\nid: 1\r\n\r\n",
        b": note\nevent: ping\n\n",
    ] {
        clock.event(event, start + 4 * SECOND);
        assert_eq!(
            clock.next(),
            Some((start + 10 * SECOND, Expired::FirstWord)),
            "{event:?}"
        );
    }
    // An empty `data:` line still carries data: the first word.
    clock.event(b"data:\n\n", start + 5 * SECOND);
    assert_eq!(clock.next(), Some((start + 8 * SECOND, Expired::Stall)));
}

#[test]
fn s8_5_what_counts_as_a_progress_event() {
    let progress_of = |value: serde_json::Value| kind(&value.to_string());
    let bar = json!({"processed": 7, "total": 9});
    assert_eq!(
        progress_of(json!({"prompt_progress": bar})),
        Kind::Progress(Some(7))
    );
    assert_eq!(
        progress_of(
            json!({"prompt_progress": bar, "usage": null, "choices": [{"delta": {"content": ""}, "finish_reason": null}]})
        ),
        Kind::Progress(Some(7))
    );
    assert_eq!(
        progress_of(json!({"prompt_progress": {"total": 9}})),
        Kind::Progress(None)
    );
    for not_progress in [
        json!({"prompt_progress": 7}),
        json!({"prompt_progress": bar, "usage": {"prompt_tokens": 1}}),
        json!({"prompt_progress": bar, "choices": [{"delta": {"content": "Hi"}}]}),
        json!({"prompt_progress": bar, "choices": [{"delta": {"reasoning_content": "Hm"}}]}),
        json!({"prompt_progress": bar, "choices": [{"delta": {"reasoning": "Hm"}}]}),
        json!({"prompt_progress": bar, "choices": [{"text": "x"}]}),
        json!({"prompt_progress": bar, "choices": [{"delta": {}, "finish_reason": "stop"}]}),
        json!({"prompt_progress": bar, "choices": [{"delta": {"tool_calls": [{"index": 0}]}}]}),
        json!({"choices": [{"delta": {"role": "assistant"}}]}),
    ] {
        assert_eq!(
            progress_of(not_progress.clone()),
            Kind::Other,
            "{not_progress}"
        );
    }
    assert_eq!(kind("[DONE]"), Kind::Other);
}

#[test]
fn s8_5_s8_6_s8_7_the_messages_and_codes() {
    let clock = Clock::start(limits(Some(1200), 120), Instant::now());
    assert_eq!(
        clock.message(Expired::FirstWord),
        (
            "no reply within 1200 s".to_owned(),
            crate::http::error::ErrorCode::FirstTokenTimeout
        )
    );
    assert_eq!(
        clock.message(Expired::Stall),
        (
            "the reply stalled for 120 s".to_owned(),
            crate::http::error::ErrorCode::StreamStallTimeout
        )
    );
    let late = clock.late_headers();
    assert_eq!(late.status().as_u16(), 504);
    assert_eq!(
        late.object(),
        json!({"message": "no reply within 1200 s", "type": "server_error", "code": "first_token_timeout"})
    );
}
