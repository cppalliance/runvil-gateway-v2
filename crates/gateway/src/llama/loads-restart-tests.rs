use super::Loads;
use crate::library::Library;
use crate::llama::models::DIED;
use crate::llama::models::Fields;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::scratch::Scratch;
use crate::llama::server::Server;
use crate::llama::template_check::Thinking;
use gateway_library::test_support::write_download as download;
use std::future::Future;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// The model whose model server died.
const NAME: &str = "acme/Tiny-GGUF:Q8_0";

/// Loads of [`NAME`] (downloaded; its model server died while ready),
/// beside the model `other`, ready with a running model server, so that a
/// restart must first unload it to make room (S-10.11). No model server
/// program exists, so a load that gets that far fails.
fn died_beside_a_ready_model(scratch: &Scratch) -> (Arc<Loads>, Models) {
    let models_dir = scratch.join("models");
    let _ = download(
        &models_dir,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let models = Models::new(Vec::<String>::new(), 0);
    let library = Arc::new(Library::new(models_dir, Vec::new(), models.clone()).unwrap());
    let loads = Arc::new(Loads::for_tests(models.clone(), library));
    loads.program_found(Ok(scratch.join("no-llama-server.exe")));
    models.failed(NAME, DIED);
    assert!(models.try_begin("other", State::Loading));
    let child = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let server = Arc::new(Server::for_tests("other", child));
    models.started("other", &server);
    let listing = Listing {
        context: Some(4096),
        thinking: Thinking::Switchable,
        own_limit: None,
        fields: Fields::default(),
        file: crate::llama::models::FileFacts::default(),
    };
    let upstream = Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("other", listing, upstream));
    (loads, models)
}

fn state(models: &Models, name: &str) -> Option<State> {
    models.state(name).map(|(state, _)| state)
}

/// Polls `future` only until [`NAME`] is loading, then drops it there:
/// mid-way through the load, before its thread starts.
async fn dropped_once_loading(models: &Models, future: impl Future) {
    let mut changes = models.changes();
    let future = std::pin::pin!(future);
    tokio::select! {
        biased;
        () = async {
            while state(models, NAME) != Some(State::Loading) {
                let _ = changes.changed().await;
            }
        } => {}
        _ = future => panic!("it ended before it was dropped"),
    }
}

/// Waits up to 10 seconds until [`NAME`] is in `wanted`.
async fn wait_for(models: &Models, wanted: State) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while state(models, NAME) != Some(wanted) {
        assert!(Instant::now() < deadline, "still {:?}", models.state(NAME));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn s1_19_s1_17_a_restart_abandoned_while_it_makes_room_still_ends_unloaded() {
    let scratch = Scratch::new("restart-abandoned-making-room");
    let (loads, models) = died_beside_a_ready_model(&scratch);
    dropped_once_loading(&models, loads.start_for_request(NAME)).await;
    // The load ends however far it had come: unloaded, nothing loaded,
    // and nothing waits on it any more.
    wait_for(&models, State::Unloaded).await;
    assert_eq!(models.progress(NAME).map(|p| p.loaded), Some(0));
    assert!(!models.is_cancelled(NAME));
    assert_eq!(state(&models, "other"), Some(State::Unloaded));
}

#[tokio::test]
async fn s1_19_a_request_that_only_waited_on_another_load_does_not_abandon_it() {
    let scratch = Scratch::new("restart-waiter-goes");
    let (loads, models) = died_beside_a_ready_model(&scratch);
    // Another caller's load of it has begun (another chat, or the load
    // route).
    assert!(models.try_begin(NAME, State::Loading));
    let waited =
        tokio::time::timeout(Duration::from_millis(300), loads.start_for_request(NAME)).await;
    assert!(waited.is_err(), "it waits for the other load");
    assert!(!models.is_cancelled(NAME));
    assert_eq!(state(&models, NAME), Some(State::Loading));
}

#[tokio::test]
async fn s1_24_s10_4_a_waiter_does_not_begin_a_fresh_load_while_the_gateway_stops() {
    let scratch = Scratch::new("restart-stopping");
    let (loads, models) = died_beside_a_ready_model(&scratch);
    models.stop_all();
    let error = loads.start_for_request(NAME).await.unwrap_err();
    // S-8.7's answer for a Gateway shutting down; nothing began, and the
    // ready model was not unloaded for it.
    assert_eq!(error.code(), "gateway_stopping");
    assert_eq!(error.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(state(&models, NAME), Some(State::Failed));
    assert!(!models.is_cancelled(NAME));
}
