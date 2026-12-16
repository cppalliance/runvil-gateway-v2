use crate::http::error::ApiError;
use crate::library::Library;
use crate::llama::loads::Loads;
use crate::llama::models::Fields;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::scratch::Scratch;
use crate::llama::server::Server;
use crate::llama::template_check::Thinking;
use crate::settings::CoResidency;
use crate::settings::Loading;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
/// Loads beside the models `names`, each ready with a running model
/// server (`ping` stands in for it), the first used longest ago.
fn beside(scratch: &Scratch, names: &[&str]) -> (Arc<Loads>, Models) {
    let models = Models::new(Vec::<String>::new(), 0);
    let library =
        Arc::new(Library::new(scratch.join("models"), Vec::new(), models.clone()).unwrap());
    let loads = Arc::new(Loads::for_tests(models.clone(), library));
    for name in names {
        assert!(models.try_begin(name, State::Loading));
        let child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let server = Arc::new(Server::for_tests(name, child));
        models.started(name, &server);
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
        assert!(models.ready(name, listing, upstream));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (loads, models)
}

fn keys(max_loaded_models: usize, co_residency: CoResidency) -> Loading {
    Loading {
        max_loaded_models,
        co_residency,
        ..Loading::default()
    }
}

fn state(models: &Models, name: &str) -> Option<State> {
    models.state(name).map(|(state, _)| state)
}

/// Makes room for `new`, calling `between` after each model is chosen and
/// before it is unloaded.
async fn room_with(
    loads: &Loads,
    keep_loaded: bool,
    mut between: impl FnMut() + Send,
) -> (Vec<String>, Result<(), ApiError>) {
    let mut evicted = Vec::new();
    let made = loads
        .make_room_stepping("new", keep_loaded, &mut evicted, &mut between)
        .await;
    (evicted, made)
}

async fn room(loads: &Loads, keep_loaded: bool) -> (Vec<String>, Result<(), ApiError>) {
    room_with(loads, keep_loaded, || {}).await
}

#[tokio::test]
async fn s10_11_s2_23_the_limit_read_from_the_settings_decides() {
    let scratch = Scratch::new("room_limit");
    let (loads, models) = beside(&scratch, &["a", "b"]);
    // Default 1: everything gives way, the least recently used first.
    let (evicted, made) = room(&loads, false).await;
    assert!(made.is_ok());
    assert_eq!(evicted, ["a", "b"]);
    assert_eq!(state(&models, "a"), Some(State::Unloaded));

    // 2: one more fits beside one.
    let (loads, models) = beside(&scratch, &["a", "b"]);
    loads.set_loading(keys(3, CoResidency::Off));
    let (evicted, _) = room(&loads, false).await;
    assert!(evicted.is_empty());
    loads.set_loading(keys(2, CoResidency::Off));
    let (evicted, _) = room(&loads, false).await;
    assert_eq!(evicted, ["a"]);
    assert_eq!(state(&models, "b"), Some(State::Ready));

    // 0: no limit.
    let (loads, models) = beside(&scratch, &["a", "b"]);
    loads.set_loading(keys(0, CoResidency::Off));
    let (evicted, made) = room(&loads, false).await;
    assert!(made.is_ok() && evicted.is_empty());
    assert_eq!(state(&models, "a"), Some(State::Ready));
}

#[tokio::test]
async fn s10_7_s10_8_s10_11_a_busy_model_is_never_chosen_and_all_busy_refuses() {
    let scratch = Scratch::new("room_busy");
    let (loads, models) = beside(&scratch, &["a", "b"]);
    loads.set_loading(keys(2, CoResidency::Off));
    let answering = models.request("a");
    let (evicted, made) = room(&loads, false).await;
    assert!(made.is_ok());
    assert_eq!(evicted, ["b"], "the busy model is skipped");
    assert_eq!(state(&models, "a"), Some(State::Ready));
    drop(answering);

    let (loads, models) = beside(&scratch, &["a"]);
    let _answering = models.request("a");
    let (evicted, made) = room(&loads, false).await;
    let refused = made.unwrap_err();
    assert_eq!(
        (refused.status().as_u16(), refused.code()),
        (503, "model_busy")
    );
    assert_eq!(
        refused.message(),
        "cannot load `new`: 1 model(s) may be loaded at once and all are busy; try again shortly"
    );
    assert!(evicted.is_empty());
}

#[tokio::test]
async fn s10_11_a_load_refused_for_a_model_still_loading_unloads_nothing() {
    let scratch = Scratch::new("room_not_ready");
    for state_of_other in [State::Loading, State::Downloading] {
        let (loads, models) = beside(&scratch, &["idle"]);
        assert!(models.try_begin("other", state_of_other));
        let (evicted, made) = room(&loads, false).await;
        assert_eq!(made.unwrap_err().code(), "model_busy");
        assert!(evicted.is_empty(), "{state_of_other:?}");
        assert_eq!(state(&models, "idle"), Some(State::Ready));
    }
}

#[tokio::test]
async fn s10_12_fit_and_always_keep_the_others_for_keep_loaded() {
    let scratch = Scratch::new("room_keep");
    for co in [CoResidency::Fit, CoResidency::Always] {
        let (loads, models) = beside(&scratch, &["a", "b"]);
        loads.set_loading(keys(0, co));
        let (evicted, _) = room(&loads, true).await;
        assert!(evicted.is_empty(), "{co:?}: kept");
        let (evicted, _) = room(&loads, false).await;
        assert_eq!(evicted, ["a", "b"], "{co:?}: not asked to keep them");
        assert_eq!(state(&models, "b"), Some(State::Unloaded));
    }
}

#[tokio::test]
async fn s10_12_a_refusal_unloads_nothing_even_when_a_model_starts_answering_midway() {
    let scratch = Scratch::new("room_race_busy");
    // Limit 1 plans to unload both; `b` begins answering after the plan
    // passed, before `a` is unloaded: `a` goes, then the load goes ahead
    // rather than refuse with one model already gone.
    let (loads, models) = beside(&scratch, &["a", "b"]);
    let mut answering = None;
    let mut calls = 0;
    let (evicted, made) = room_with(&loads, false, || {
        calls += 1;
        if calls == 1 {
            answering = Some(models.request("b"));
        }
    })
    .await;
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(evicted, ["a"]);
    assert_eq!(state(&models, "b"), Some(State::Ready));
    drop(answering);
}

#[tokio::test]
async fn s10_11_a_model_that_starts_answering_before_its_turn_is_skipped_and_another_goes() {
    let scratch = Scratch::new("room_race_skip");
    // `a` was chosen first but begins answering before it is unloaded:
    // the plan is made again and `b` goes instead.
    let (loads, models) = beside(&scratch, &["a", "b"]);
    let mut answering = None;
    let mut calls = 0;
    let (evicted, made) = room_with(&loads, false, || {
        calls += 1;
        if calls == 1 {
            answering = Some(models.request("a"));
        }
    })
    .await;
    assert!(made.is_ok(), "{made:?}");
    assert_eq!(evicted, ["b"]);
    assert_eq!(state(&models, "a"), Some(State::Ready));
    drop(answering);
}

#[tokio::test]
async fn s10_13_the_helper_is_not_counted_and_never_unloaded_to_make_room() {
    let scratch = Scratch::new("room_helper");
    let (loads, models) = beside(&scratch, &["a", "emb"]);
    models.mark_helper("emb", -1);
    // A limit of 1 with `a` loaded: only `a` gives way, in every mode.
    for co in [CoResidency::Off, CoResidency::Fit, CoResidency::Always] {
        let (loads, models) = beside(&scratch, &["a", "emb"]);
        models.mark_helper("emb", -1);
        loads.set_loading(keys(1, co));
        let (evicted, made) = room(&loads, false).await;
        assert!(made.is_ok());
        assert_eq!(evicted, ["a"], "{co:?}");
        assert_eq!(state(&models, "emb"), Some(State::Ready), "{co:?}");
    }
    // `POST /admin/validate-model` works from the same slots and never names
    // it either (S-9.21).
    let rules = super::Rules {
        limit: 1,
        co: CoResidency::Always,
        keep_loaded: false,
    };
    assert_eq!(
        super::would_unload(models.room_slots("new"), &rules),
        Ok(vec!["a".to_owned()])
    );
    // Loading the helper itself never unloads anything and is never refused.
    loads.set_loading(keys(1, CoResidency::Always));
    models.mark_helper("new", 0);
    let (evicted, made) = room(&loads, false).await;
    assert!(made.is_ok());
    assert!(evicted.is_empty());
    assert_eq!(state(&models, "a"), Some(State::Ready));
}
