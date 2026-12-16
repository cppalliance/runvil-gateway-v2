//! A translated stream in the shared relay (S-16.17, S-8.1, S-8.5 to S-8.7;
//! decision 464).

use super::super::limits::Clock;
use super::super::limits::Limits;
use super::Events;
use super::Piece;
use super::Translation;
use super::tests::NOW;
use super::tests::bytes;
use gateway_providers::ProviderError;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
/// A stand-in translation: each line `x` is an event, sent as `data: X`;
/// the line `ping` is an event that sends nothing; the line `stop` ends the
/// stream, and nothing after it is sent; the end sends `data: END`.
#[derive(Debug, Default)]
struct Upper {
    held: String,
    over: bool,
}

impl Translation for Upper {
    fn push(&mut self, bytes: &[u8]) -> Result<(bool, Vec<String>), ProviderError> {
        self.held.push_str(&String::from_utf8_lossy(bytes));
        let mut sent = Vec::new();
        let mut any = false;
        while let Some(at) = self.held.find('\n') {
            let line: String = self.held.drain(..=at).collect();
            any = true;
            if self.over {
                continue;
            }
            match line.trim() {
                "stop" => {
                    self.over = true;
                    sent.push("data: STOP\n\n".to_owned());
                }
                "ping" => {}
                other => sent.push(format!("data: {}\n\n", other.to_uppercase())),
            }
        }
        Ok((any, sent))
    }

    fn end(&mut self) -> Result<Vec<String>, ProviderError> {
        self.over = true;
        Ok(vec!["data: END\n\n".to_owned()])
    }

    fn finished(&self) -> bool {
        self.over
    }
}

const MS: Duration = Duration::from_millis(1);

/// What a translated stream sends for `pieces` (each after its pause),
/// within `keepalive`, `first_word` and `stall` milliseconds.
async fn translated(pieces: Vec<(Duration, Piece)>, first_word: u64, stall: u64) -> String {
    let (sender, receiver) = mpsc::channel(16);
    tokio::spawn(async move {
        for (pause, piece) in pieces {
            tokio::time::sleep(pause).await;
            if sender.send(piece).await.is_err() {
                return;
            }
        }
        sender.closed().await;
    });
    let limits = Limits {
        keepalive: Duration::from_millis(150),
        first_word: Some(Duration::from_millis(first_word)),
        stall: Duration::from_millis(stall),
    };
    let clock = Clock::start(limits, Instant::now());
    let mut events = Events::new(
        receiver,
        clock,
        "the provider for model m",
        super::Shape::Chat,
    )
    .translating(Box::<Upper>::default());
    let mut out = Vec::new();
    while let Some(bytes) = events.next().await {
        out.extend_from_slice(&bytes);
    }
    String::from_utf8(out).unwrap()
}

#[tokio::test]
async fn s16_17_a_translated_stream_ends_with_its_own_ending() {
    let out = translated(
        vec![(NOW, bytes("a\nb")), (NOW, bytes("\n")), (NOW, Piece::End)],
        5000,
        5000,
    )
    .await;
    assert_eq!(out, "data: A\n\ndata: B\n\ndata: END\n\n");
}

#[tokio::test]
async fn s16_22_a_finished_translation_ends_the_stream_well() {
    let out = translated(vec![(NOW, bytes("a\nstop\nb\n"))], 5000, 5000).await;
    assert_eq!(out, "data: A\n\ndata: STOP\n\n");
}

#[tokio::test]
async fn s8_7_a_broken_translated_stream_ends_with_upstream_transport() {
    let out = translated(
        vec![
            (NOW, bytes("a\n")),
            (NOW, Piece::Broke("connection reset".to_owned())),
        ],
        5000,
        5000,
    )
    .await;
    assert_eq!(
        out,
        "data: A\n\ndata: {\"error\":{\"message\":\"could not reach the provider for model m: \
         connection reset\",\"type\":\"server_error\",\"code\":\"upstream_transport\"}}\n\n"
    );
}

#[tokio::test]
async fn s8_1_s8_5_s8_6_any_event_is_the_first_word_and_steady_events_are_never_cut() {
    // A `ping` sends nothing but is the first word; then events every
    // 100 ms for longer than both limits, with keep-alives only in silence.
    let mut pieces = vec![(NOW, bytes("ping\n"))];
    pieces.extend((0..6).map(|_| (100 * MS, bytes("x\n"))));
    pieces.push((200 * MS, bytes("y\n")));
    pieces.push((NOW, Piece::End));
    let out = translated(pieces, 250, 250).await;
    assert_eq!(
        out,
        format!(
            "{}: keep-alive\n\ndata: Y\n\ndata: END\n\n",
            "data: X\n\n".repeat(6)
        )
    );
}

#[tokio::test]
async fn s8_5_s8_7_half_an_event_is_not_the_first_word() {
    let out = translated(vec![(NOW, bytes("half"))], 200, 5000).await;
    assert_eq!(
        out.replace(": keep-alive\n\n", ""),
        "data: {\"error\":{\"message\":\"no reply within 0 s\",\"type\":\"server_error\",\
         \"code\":\"first_token_timeout\"}}\n\n"
    );
}

#[tokio::test]
async fn s8_6_s8_7_a_stalled_translated_stream_ends_with_its_error_event() {
    let out = translated(
        vec![(NOW, bytes("a\n")), (400 * MS, bytes("b\n"))],
        5000,
        200,
    )
    .await;
    assert_eq!(
        out.replace(": keep-alive\n\n", ""),
        "data: A\n\ndata: {\"error\":{\"message\":\"the reply stalled for 0 s\",\
         \"type\":\"server_error\",\"code\":\"stream_stall_timeout\"}}\n\n"
    );
}
