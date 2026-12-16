use super::HEARTBEAT;
use super::Progress;
use super::Summary;
use futures_util::StreamExt as _;
use std::time::Duration;
use tokio::sync::watch;
/// Long enough that a test never waits for a heartbeat it does not want.
const NEVER: Duration = Duration::from_secs(3600);
/// How long a test waits for a block it does expect.
const LIMIT: Duration = Duration::from_secs(10);

async fn next(
    stream: &mut (impl futures_util::Stream<Item = Result<String, std::convert::Infallible>> + Unpin),
) -> Option<String> {
    tokio::time::timeout(LIMIT, stream.next())
        .await
        .expect("no block within the limit")
        .map(|block| block.unwrap_or_else(|never| match never {}))
}

#[test]
fn the_heartbeat_is_every_15_seconds() {
    assert_eq!(HEARTBEAT, Duration::from_secs(15));
}

#[tokio::test]
async fn the_stream_starts_with_the_summary_now() {
    let progress = Progress::new();
    let (_stop, stopping) = watch::channel(false);
    let mut events = Box::pin(progress.events(stopping.clone(), NEVER));
    assert_eq!(
        next(&mut events).await.as_deref(),
        Some("data: {\"busy\":false,\"text\":\"\"}\n\n")
    );
    let _task = progress.begin("Downloading");
    let mut later = Box::pin(progress.events(stopping.clone(), NEVER));
    assert_eq!(
        next(&mut later).await.as_deref(),
        Some("data: {\"busy\":true,\"text\":\"Downloading\"}\n\n")
    );
}

#[tokio::test]
async fn each_change_is_one_event_and_an_unchanged_summary_none() {
    let progress = Progress::new();
    let (_stop, stopping) = watch::channel(false);
    let mut events = Box::pin(progress.events(stopping.clone(), NEVER));
    next(&mut events).await;
    let task = progress.begin("Starting a");
    assert_eq!(
        next(&mut events).await.as_deref(),
        Some("data: {\"busy\":true,\"text\":\"Starting a\"}\n\n")
    );
    // The same text again is no change; the next event is the next change.
    task.say("Starting a");
    drop(task);
    assert_eq!(
        next(&mut events).await.as_deref(),
        Some("data: {\"busy\":false,\"text\":\"\"}\n\n")
    );
    assert_eq!(progress.snapshot(), Summary::default());
}

#[tokio::test]
async fn a_quiet_stream_sends_heartbeat_comments() {
    let progress = Progress::new();
    let (_stop, stopping) = watch::channel(false);
    let mut events = Box::pin(progress.events(stopping.clone(), Duration::from_millis(20)));
    next(&mut events).await;
    assert_eq!(next(&mut events).await.as_deref(), Some(": heartbeat\n\n"));
    assert_eq!(next(&mut events).await.as_deref(), Some(": heartbeat\n\n"));
}

#[tokio::test]
async fn the_stream_ends_when_the_stop_is_asked_for() {
    let progress = Progress::new();
    let (stop, stopping) = watch::channel(false);
    let mut events = Box::pin(progress.events(stopping.clone(), NEVER));
    next(&mut events).await;
    let _ = stop.send(true);
    assert_eq!(next(&mut events).await, None);
    // A stream opened after the stop sends its snapshot, then ends.
    let mut late = Box::pin(progress.events(stopping.clone(), NEVER));
    assert!(next(&mut late).await.is_some());
    assert_eq!(next(&mut late).await, None);
}

fn shown(progress: &Progress) -> (bool, String) {
    let summary = progress.snapshot();
    (summary.busy, summary.text)
}

#[test]
fn s10_23_c7_4_the_text_is_the_one_that_started_last_and_the_last_to_end_clears_it() {
    let progress = Progress::new();
    let load = progress.begin("Starting a");
    let download = progress.begin("Downloading b");
    assert_eq!(shown(&progress), (true, "Downloading b".to_owned()));
    // An older task's own text does not take the newest's place.
    load.say("Starting a 40%");
    assert_eq!(shown(&progress), (true, "Downloading b".to_owned()));
    // When the newest ends, the one before shows again, as it now is.
    drop(download);
    assert_eq!(shown(&progress), (true, "Starting a 40%".to_owned()));
    drop(load);
    assert_eq!(progress.snapshot(), Summary::default());
}

#[test]
fn s10_23_ending_an_older_one_leaves_the_newest_and_never_another_s_text() {
    let progress = Progress::new();
    let apply = progress.begin("applying settings");
    let load = progress.begin("Starting ab");
    let other = progress.begin("Starting a");
    drop(apply);
    assert_eq!(shown(&progress), (true, "Starting a".to_owned()));
    drop(other);
    assert_eq!(shown(&progress), (true, "Starting ab".to_owned()));
    drop(load);
    assert_eq!(shown(&progress), (false, String::new()));
}

#[test]
fn s10_23_a_task_that_unwinds_ends_its_entry() {
    let progress = Progress::new();
    let inside = progress.clone();
    let result = std::panic::catch_unwind(move || {
        let _task = inside.begin("Starting a");
        panic!("a failed step");
    });
    assert!(result.is_err());
    assert_eq!(progress.snapshot(), Summary::default());
}

#[tokio::test]
async fn c7_4_s10_23_a_slow_reader_gets_the_newest_summary_only() {
    let progress = Progress::new();
    let (_stop, stopping) = watch::channel(false);
    let mut events = Box::pin(progress.events(stopping.clone(), NEVER));
    next(&mut events).await;
    // Many changes before the reader looks.
    let task = progress.begin("Starting a");
    for percent in 1..=50 {
        task.say(format!("Starting a {percent}%"));
    }
    assert_eq!(
        next(&mut events).await.as_deref(),
        Some("data: {\"busy\":true,\"text\":\"Starting a 50%\"}\n\n")
    );
    drop(task);
    assert_eq!(
        next(&mut events).await.as_deref(),
        Some("data: {\"busy\":false,\"text\":\"\"}\n\n")
    );
}

#[test]
fn s10_23_a_voice_never_keeps_its_task_alive_and_says_nothing_after_the_end() {
    let progress = Progress::new();
    let task = progress.begin("Getting a");
    let voice = task.voice();
    voice.say("Reading a (10%)");
    assert_eq!(shown(&progress), (true, "Reading a (10%)".to_owned()));
    // The task's end ends the entry, though a voice is still held (a
    // decoder still loading on its own thread).
    drop(task);
    assert_eq!(progress.snapshot(), Summary::default());
    voice.say("Reading a (20%)");
    assert_eq!(progress.snapshot(), Summary::default());
    // Nor does it touch another task's entry.
    let other = progress.begin("Starting b");
    voice.say("late");
    assert_eq!(shown(&progress), (true, "Starting b".to_owned()));
    drop(other);
}
