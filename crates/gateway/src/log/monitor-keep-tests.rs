use super::Status;
use super::tests::body;
use super::tests::monitor;
use serde_json::json;
use std::time::Instant;
const OLD: &str = "/v1/completions";

#[test]
fn s21_20_50_finished_64_mib_prompts_let_go() {
    let monitor = monitor();
    // Finished rows: the newest 50, newest finished first.
    let mut ids = Vec::new();
    for n in 0..60 {
        let recording = monitor
            .start(
                OLD,
                &body(json!({"prompt": format!("p{n}")})),
                true,
                Instant::now(),
            )
            .unwrap();
        ids.push(recording.id());
        drop(recording);
    }
    let shown: Vec<String> = monitor
        .entries()
        .into_iter()
        .map(|(entry, _)| entry.id)
        .collect();
    assert_eq!(shown.len(), 50);
    assert_eq!(shown[0], ids[59]);
    assert_eq!(shown[49], ids[10]);
    // Ordered by when they finished, running rows first and always kept.
    let first = monitor
        .start(OLD, &body(json!({"prompt": "a"})), true, Instant::now())
        .unwrap();
    let second = monitor
        .start(OLD, &body(json!({"prompt": "b"})), true, Instant::now())
        .unwrap();
    let running = monitor
        .start(OLD, &body(json!({"prompt": "c"})), true, Instant::now())
        .unwrap();
    let (first_id, second_id) = (first.id(), second.id());
    drop(second);
    drop(first);
    let shown: Vec<(String, Status)> = monitor
        .entries()
        .into_iter()
        .map(|(entry, _)| (entry.id, entry.status))
        .collect();
    assert_eq!(shown.len(), 51);
    assert_eq!(shown[0], (running.id(), Status::Running));
    assert_eq!(shown[1].0, first_id);
    assert_eq!(shown[2].0, second_id);
    // Full prompts up to 64 MiB together, newest first: the oldest of three
    // 25 MiB prompts is let go, its preview kept.
    monitor.clear();
    let big = |letter: &str| body(json!({"prompt": letter.repeat(25 * 1024 * 1024)}));
    let oldest = monitor.start(OLD, &big("x"), true, Instant::now()).unwrap();
    let middle = monitor.start(OLD, &big("y"), true, Instant::now()).unwrap();
    let newest = monitor.start(OLD, &big("z"), true, Instant::now()).unwrap();
    let (entry, _, prompt) = monitor.one(&oldest.id()).unwrap();
    assert_eq!(prompt, None);
    assert!(entry.prompt_truncated);
    assert_eq!(entry.prompt_preview, format!("{}...", "x".repeat(357)));
    for kept in [&middle, &newest] {
        let (_, _, prompt) = monitor.one(&kept.id()).unwrap();
        assert_eq!(prompt.unwrap().len(), 25 * 1024 * 1024);
    }
    // Let go stays let go once room is made.
    drop(newest);
    monitor.clear();
    assert_eq!(monitor.one(&oldest.id()).unwrap().2, None);
    drop((oldest, middle, running));
}
