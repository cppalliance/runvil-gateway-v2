use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{Request, State};
use axum::response::IntoResponse;

use super::{Metrics, Note, Reading, Speed, Tracker, read_metrics, slots_decoded, speed_line};
use crate::startup::stop::Stop;

/// `/metrics` as llama-server writes it, with labels on one line.
const METRICS: &str = "\
# HELP llamacpp:prompt_tokens_total Number of prompt tokens processed.
# TYPE llamacpp:prompt_tokens_total counter
llamacpp:prompt_tokens_total 120
llamacpp:prompt_seconds_total 0.5
llamacpp:tokens_predicted_total 400
llamacpp:n_decode_total{slot=\"all\"} 410
llamacpp:requests_processing 1
llamacpp:requests_deferred 2
";

fn metrics(predicted: f64, prompt: f64, decode: f64, running: f64, waiting: f64) -> Metrics {
    Metrics {
        predicted,
        prompt,
        decode,
        processing: running,
        deferred: waiting,
    }
}

fn reading(at: Instant, metrics: Metrics, slots: Option<u64>) -> Reading {
    Reading { at, metrics, slots }
}

#[test]
fn s21_25_metrics_lines_are_read_with_labels_ignored() {
    assert_eq!(
        read_metrics(METRICS),
        Some(metrics(400.0, 120.0, 410.0, 1.0, 2.0))
    );
    // A missing value counts as 0; a text with no llama.cpp line at all is
    // not a reading.
    assert_eq!(
        read_metrics("llamacpp:tokens_predicted_total 7\n"),
        Some(metrics(7.0, 0.0, 0.0, 0.0, 0.0))
    );
    assert_eq!(read_metrics("<html>not metrics</html>"), None);
    assert_eq!(read_metrics("llamacpp:tokens_predicted_total lots\n"), None);
}

/// A fixed stream keeps failures reproducible without another test dependency.
fn metrics_sample(state: &mut u32) -> u16 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let bytes = state.to_le_bytes();
    u16::from_le_bytes([bytes[2], bytes[3]])
}

#[test]
fn s21_25_metrics_survive_generated_order_and_noise() {
    const SEED: u32 = 0x21_25_CAFE;
    const NAMES: [&str; 5] = [
        "tokens_predicted_total",
        "prompt_tokens_total",
        "n_decode_total",
        "requests_processing",
        "requests_deferred",
    ];
    let mut state = SEED;
    // Every nonempty subset is covered; a counter occurs at most once with
    // a valid value, so shuffled lines cannot change the expected reading.
    for mask in 1_u8..32 {
        for case in 0..64 {
            let mut values = [0.0; 5];
            let mut lines = Vec::new();
            for (index, name) in NAMES.iter().enumerate() {
                if mask & (1 << index) != 0 {
                    // Quarters are exactly representable, including zero and
                    // fractions; their decimal and scientific forms agree.
                    let value = if case == 0 {
                        0.0
                    } else {
                        f64::from(metrics_sample(&mut state)) / 4.0
                    };
                    values[index] = value;
                    let number = if metrics_sample(&mut state).is_multiple_of(2) {
                        format!("{value}")
                    } else {
                        format!("{value:e}")
                    };
                    let labels = if metrics_sample(&mut state).is_multiple_of(2) {
                        "{slot=\"all\",kind=\"counter\"}"
                    } else {
                        ""
                    };
                    let separator = if metrics_sample(&mut state).is_multiple_of(2) {
                        " "
                    } else {
                        "\t"
                    };
                    lines.push(format!("  llamacpp:{name}{labels}{separator}{number}  "));
                }
                // Malformed known counters must neither overwrite a valid
                // value nor make an absent counter nonzero.
                lines.push(format!("llamacpp:{name} not-a-number"));
                lines.push(format!("llamacpp:{name}"));
                lines.push(format!("llamacpp:{name} 12 trailing-junk"));
            }
            lines.extend([
                "# HELP llamacpp:tokens_predicted_total Generated tokens".to_owned(),
                "# TYPE llamacpp:prompt_tokens_total counter".to_owned(),
                format!("llamacpp:unrelated_total {}", metrics_sample(&mut state)),
                "other:requests_processing 999".to_owned(),
                "<html>not metrics</html>".to_owned(),
                String::new(),
            ]);
            for index in (1..lines.len()).rev() {
                let other = usize::from(metrics_sample(&mut state)) % (index + 1);
                lines.swap(index, other);
            }
            let newline = if case % 2 == 0 { "\n" } else { "\r\n" };
            let text = lines.join(newline);
            let expected = metrics(values[0], values[1], values[2], values[3], values[4]);
            assert_eq!(
                read_metrics(&text),
                Some(expected),
                "seed={SEED:#x}, mask={mask:#b}, case={case}, input={text:?}"
            );
        }
    }
}

#[test]
fn s21_25_two_readings_write_one_model_speed_line() {
    let start = Instant::now();
    let before = reading(start, metrics(100.0, 50.0, 100.0, 0.0, 0.0), Some(0));
    let after = reading(
        start + Duration::from_secs(10),
        metrics(300.0, 250.0, 305.0, 1.0, 0.0),
        Some(64),
    );
    assert_eq!(
        speed_line("qwen", &before, &after).as_deref(),
        Some(
            "model_speed model=qwen generated_tokens_per_second=6.4 prompt_tokens_per_second=20.0 \
             running=1 waiting=0 decode_calls_per_second=20.5"
        )
    );
}

#[test]
fn s21_25_first_reading_after_load_writes_nothing() {
    let mut tracker = Tracker::default();
    let start = Instant::now();
    let first = reading(start, metrics(10.0, 10.0, 10.0, 1.0, 0.0), Some(5));
    assert_eq!(tracker.observe("qwen", (4000, "k1"), Some(first)), None);
    let second = reading(
        start + Duration::from_secs(1),
        metrics(20.0, 10.0, 20.0, 1.0, 0.0),
        Some(15),
    );
    assert!(matches!(
        tracker.observe("qwen", (4000, "k1"), Some(second)),
        Some(Note::Speed(_))
    ));
    // A new model server for the same model (another port or key): its
    // first reading writes nothing again.
    let third = reading(
        start + Duration::from_secs(2),
        metrics(1.0, 1.0, 1.0, 1.0, 0.0),
        Some(1),
    );
    assert_eq!(tracker.observe("qwen", (4001, "k2"), Some(third)), None);
    let fourth = reading(
        start + Duration::from_secs(3),
        metrics(9.0, 1.0, 9.0, 1.0, 0.0),
        Some(9),
    );
    assert!(
        tracker
            .observe("qwen", (4001, "k2"), Some(fourth))
            .is_some()
    );
}

#[test]
fn s21_25_nothing_moved_writes_nothing() {
    let start = Instant::now();
    let idle = metrics(100.0, 50.0, 100.0, 0.0, 0.0);
    let before = reading(start, idle, Some(0));
    let after = reading(start + Duration::from_secs(10), idle, Some(0));
    assert_eq!(speed_line("qwen", &before, &after), None);
    // Only a request waiting: written, with the parts that did not grow left out.
    let waiting = reading(
        start + Duration::from_secs(10),
        metrics(100.0, 50.0, 100.0, 0.0, 1.0),
        Some(0),
    );
    assert_eq!(
        speed_line("qwen", &before, &waiting).as_deref(),
        Some("model_speed model=qwen running=0 waiting=1 decode_calls_per_second=0.0")
    );
    // Counters that went down (never for one model server) are not growth.
    let lower = reading(
        start + Duration::from_secs(10),
        metrics(1.0, 1.0, 1.0, 0.0, 0.0),
        Some(0),
    );
    assert_eq!(speed_line("qwen", &before, &lower), None);
}

#[test]
fn s21_25_slots_else_predicted_total() {
    assert_eq!(
        slots_decoded(
            br#"[
                {"id": 0, "is_processing": true, "next_token": [{"n_decoded": 40}]},
                {"id": 1, "is_processing": false, "next_token": [{"n_decoded": 999}]},
                {"id": 2, "is_processing": true, "next_token": [{"n_decoded": 2}]}
            ]"#
        ),
        Some(42)
    );
    assert_eq!(slots_decoded(b"[]"), Some(0));
    assert_eq!(slots_decoded(b"{\"error\": 1}"), None);
    assert_eq!(slots_decoded(b"not json"), None);

    let start = Instant::now();
    let later = start + Duration::from_secs(2);
    // The slots at work grew by 30 tokens in 2 s: 15.0, though the total
    // (moved only when a reply ends) did not.
    let before = reading(start, metrics(100.0, 10.0, 100.0, 1.0, 0.0), Some(10));
    let after = reading(later, metrics(100.0, 10.0, 130.0, 1.0, 0.0), Some(40));
    let line = speed_line("m", &before, &after).unwrap();
    assert!(
        line.contains(" generated_tokens_per_second=15.0 "),
        "{line}"
    );
    // No slot reading (or slots that started a new reply): the total's growth.
    let unread = reading(later, metrics(160.0, 10.0, 160.0, 0.0, 0.0), None);
    let line = speed_line("m", &before, &unread).unwrap();
    assert!(
        line.contains(" generated_tokens_per_second=30.0 "),
        "{line}"
    );
    let restarted = reading(later, metrics(140.0, 10.0, 140.0, 1.0, 0.0), Some(3));
    let line = speed_line("m", &before, &restarted).unwrap();
    assert!(
        line.contains(" generated_tokens_per_second=20.0 "),
        "{line}"
    );
    // Neither grew: left out.
    let none = reading(later, metrics(100.0, 10.0, 104.0, 1.0, 0.0), Some(10));
    let line = speed_line("m", &before, &none).unwrap();
    assert!(!line.contains("generated_tokens_per_second"), "{line}");
    assert!(!line.contains("prompt_tokens_per_second"), "{line}");
    assert!(
        line.ends_with("running=1 waiting=0 decode_calls_per_second=2.0"),
        "{line}"
    );
}

#[test]
fn s21_25_three_failures_debug_line() {
    let mut tracker = Tracker::default();
    let start = Instant::now();
    let first = reading(start, metrics(1.0, 1.0, 1.0, 1.0, 0.0), Some(1));
    assert_eq!(tracker.observe("m", (1, "k"), Some(first)), None);
    assert_eq!(tracker.observe("m", (1, "k"), None), None);
    assert_eq!(tracker.observe("m", (1, "k"), None), None);
    assert_eq!(
        tracker.observe("m", (1, "k"), None),
        Some(Note::KeepsFailing)
    );
    // Said once, not at every later failure.
    assert_eq!(tracker.observe("m", (1, "k"), None), None);
    assert_eq!(
        super::FAILING_LINE,
        "model speed: reading /metrics keeps failing, still trying"
    );
    // A failed reading is skipped: the next one is compared with the last
    // good one, and a success starts the count again.
    let good = reading(
        start + Duration::from_secs(4),
        metrics(9.0, 1.0, 9.0, 1.0, 0.0),
        Some(9),
    );
    assert!(matches!(
        tracker.observe("m", (1, "k"), Some(good)),
        Some(Note::Speed(_))
    ));
    for _ in 0..2 {
        assert_eq!(tracker.observe("m", (1, "k"), None), None);
    }
    assert_eq!(
        tracker.observe("m", (1, "k"), None),
        Some(Note::KeepsFailing)
    );
}

/// A model server's `/metrics` and `/slots` whose counters grow at each
/// read, recording the paths and the `Authorization` it was sent.
#[derive(Default)]
struct Fake {
    reads: AtomicU64,
    seen: Mutex<Vec<String>>,
}

async fn fake_route(State(fake): State<Arc<Fake>>, request: Request) -> axum::response::Response {
    let key = request
        .headers()
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let path = request.uri().path().to_owned();
    fake.seen.lock().unwrap().push(format!("{path} {key}"));
    if path == "/slots" {
        return "[]".into_response();
    }
    let n = fake.reads.fetch_add(1, Ordering::SeqCst) * 10;
    format!(
        "llamacpp:tokens_predicted_total {n}\nllamacpp:prompt_tokens_total {n}\nllamacpp:n_decode_total {n}\nllamacpp:requests_processing 0\nllamacpp:requests_deferred 0\n"
    )
    .into_response()
}

async fn fake_server() -> (u16, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    let app = Router::new()
        .fallback(fake_route)
        .with_state(Arc::clone(&fake));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (port, fake)
}

/// The lines written while the test runs, as the log has them.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn s21_25_zero_turns_off_change_at_once() {
    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _default = tracing::subscriber::set_default(subscriber);
    let (port, fake) = fake_server().await;
    let speed = Speed::new(0);
    let stop = Stop::new();
    let servers = Arc::new(move || vec![("qwen".to_owned(), port, "model-key".to_owned())]);
    speed.start_with(servers, stop.clone());
    // Off: nothing is asked.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(fake.reads.load(Ordering::SeqCst), 0);
    // On, every second: the wait starts again at once from the change; the
    // model server's key is sent; from the second reading a line is written.
    speed.set(1);
    assert_eq!(speed.seconds(), 1);
    tokio::time::sleep(Duration::from_millis(2600)).await;
    let reads = fake.reads.load(Ordering::SeqCst);
    assert!(reads >= 2, "{reads}");
    assert!(
        fake.seen
            .lock()
            .unwrap()
            .iter()
            .all(|seen| seen == "/metrics Bearer model-key"),
        "{:?}",
        fake.seen.lock().unwrap()
    );
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(
        text.contains(" INFO ")
            && text.contains("model_speed model=qwen generated_tokens_per_second="),
        "{text}"
    );
    // Off again, at once.
    speed.set(0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let now = fake.reads.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(fake.reads.load(Ordering::SeqCst), now);
    stop.request();
}

#[tokio::test]
async fn s21_25_readings_not_recorded_by_monitor() {
    // The readings go straight to the model server, never through the
    // Gateway's own routes, so the request monitor sees none of them (the
    // outside test `s21_25_speed_lines_for_a_loaded_model` checks the
    // monitor's rows); only `/metrics` is asked while nothing runs.
    let (port, fake) = fake_server().await;
    let monitor = crate::log::monitor::Monitor::new(true, crate::log::Secrets::default());
    let mut tracker = Tracker::default();
    let client = super::client().unwrap();
    for _ in 0..2 {
        super::tick(
            &client,
            &[("qwen".to_owned(), port, "k".to_owned())],
            &mut tracker,
        )
        .await;
    }
    assert_eq!(fake.reads.load(Ordering::SeqCst), 2);
    assert_eq!(
        *fake.seen.lock().unwrap(),
        ["/metrics Bearer k", "/metrics Bearer k"]
    );
    assert!(monitor.entries().is_empty());
}

#[tokio::test]
async fn s2_23_stats_interval_seconds_read_and_changed_at_once_by_an_apply() {
    use crate::settings::apply::effects::take_effect;
    use crate::settings::live::Live;
    let read = |text: &str| crate::settings::parse(std::path::Path::new("g.toml"), text).unwrap();
    let head = "config-version = 0\n[server]\napi_key = \"the-key\"\n";
    let default = read(head);
    assert_eq!(default.stats_interval_seconds, 10);
    let off = read(&format!("{head}[local]\nstats_interval_seconds = 0\n"));
    assert_eq!(off.stats_interval_seconds, 0);
    let gate = crate::http::tests::gate(true);
    assert_eq!(gate.speed.seconds(), 10);
    let live = Live::new(default);
    take_effect(&gate, &live, off, &crate::log::Secrets::default());
    assert_eq!(gate.speed.seconds(), 0);
    let three = read(&format!("{head}[local]\nstats_interval_seconds = 3\n"));
    take_effect(&gate, &live, three, &crate::log::Secrets::default());
    assert_eq!(gate.speed.seconds(), 3);
}

#[test]
fn s3_15_s21_25_the_tracker_never_shows_a_model_servers_key() {
    let mut tracker = Tracker::default();
    let first = reading(Instant::now(), metrics(1.0, 1.0, 1.0, 0.0, 0.0), Some(0));
    tracker.observe("qwen", (4000, "secret-model-key"), Some(first));
    let shown = format!("{tracker:?}");
    assert!(!shown.contains("secret-model-key"), "{shown}");
    assert!(shown.contains("qwen") && shown.contains("4000"), "{shown}");
}

#[test]
fn s21_25_a_malformed_metrics_line_is_skipped_not_the_whole_reading() {
    assert_eq!(
        read_metrics(
            "llamacpp:tokens_predicted_total lots\nllamacpp:prompt_tokens_total 5\nllamacpp:\nllamacpp:n_decode_total\n"
        ),
        Some(metrics(0.0, 5.0, 0.0, 0.0, 0.0))
    );
}
