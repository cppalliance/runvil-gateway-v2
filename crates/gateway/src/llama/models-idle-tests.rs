use super::Fields;
use super::Launched;
use super::Listing;
use super::Models;
use super::Starter;
use super::State;
use super::Unload;
use super::Upstream;
use crate::llama::options::Inputs;
use crate::llama::template_check::Thinking;
use crate::settings::LocalModel;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;
const IDLE: Duration = Duration::from_secs(60);

fn ready(models: &Models, name: &str) {
    assert!(models.try_begin(name, State::Loading));
    assert!(models.ready(
        name,
        Listing {
            context: Some(4096),
            thinking: Thinking::Never,
            own_limit: None,
            fields: Fields::default(),
            file: super::FileFacts::default(),
        },
        Upstream {
            port: 7,
            key: "k".to_owned(),
            template: None,
            words: crate::llama::words::Cell::default(),
        },
    ));
}

fn models() -> Models {
    Models::new(["a".to_owned(), "b".to_owned()], 0)
}

#[test]
fn s10_16_the_kind_of_load_that_began_a_load_is_kept_per_load() {
    let models = models();
    for (starter, requested) in [
        (Starter::Request, true),
        (Starter::Route, false),
        (Starter::StartUp, false),
    ] {
        assert_eq!(
            models.begin_for("a", State::Loading, None, starter),
            Some(true)
        );
        assert_eq!(models.was_requested("a"), requested, "{starter:?}");
        models.cancelled("a", false);
    }
    assert!(!models.was_requested("unknown"));
}

#[test]
fn s10_14_a_ready_model_unused_for_the_idle_time_with_no_request_is_due() {
    let models = models();
    ready(&models, "a");
    assert!(models.idle_models(IDLE, false).is_empty(), "just used");
    models.age("a", Duration::from_secs(100));
    assert_eq!(models.idle_models(IDLE, false), ["a"]);
    assert!(
        models
            .idle_models(Duration::from_secs(200), false)
            .is_empty()
    );
    // Exactly the idle time counts (at least the idle time).
    models.age("a", Duration::from_secs(60));
    assert_eq!(models.idle_models(Duration::from_secs(60), false), ["a"]);
    // An idle time of 0 means nothing is due.
    assert!(models.idle_models(Duration::ZERO, false).is_empty());
}

#[test]
fn s10_14_s10_10_a_model_answering_or_not_ready_is_never_due() {
    let models = models();
    ready(&models, "a");
    models.age("a", Duration::from_secs(100));
    let answering = models.request("a");
    models.age("a", Duration::from_secs(100));
    assert!(
        models.idle_models(IDLE, false).is_empty(),
        "a request in progress"
    );
    drop(answering);
    models.age("a", Duration::from_secs(100));
    assert_eq!(models.idle_models(IDLE, false), ["a"]);
    assert!(models.try_begin("b", State::Loading));
    models.age("b", Duration::from_secs(100));
    assert_eq!(models.idle_models(IDLE, false), ["a"], "loading is not due");
}

#[test]
fn s10_16_requested_only_spares_the_models_the_owner_loaded() {
    let models = models();
    for (name, starter) in [("a", Starter::Route), ("b", Starter::Request)] {
        assert_eq!(
            models.begin_for(name, State::Loading, None, starter),
            Some(true)
        );
        assert!(models.ready(
            name,
            Listing {
                context: Some(1),
                thinking: Thinking::Never,
                own_limit: None,
                fields: Fields::default(),
                file: super::FileFacts::default(),
            },
            Upstream {
                port: 1,
                key: String::new(),
                template: None,
                words: crate::llama::words::Cell::default(),
            },
        ));
        models.age(name, Duration::from_secs(100));
    }
    assert_eq!(models.idle_models(IDLE, false), ["a", "b"]);
    assert_eq!(models.idle_models(IDLE, true), ["b"]);
}

#[test]
fn s10_14_the_unload_is_made_only_while_the_model_is_still_due() {
    let models = models();
    ready(&models, "a");
    models.age("a", Duration::from_secs(100));
    let used = models.request("a");
    models.age("a", Duration::from_secs(100));
    assert!(
        models.unload_if_due("a", IDLE, false).is_none(),
        "answering"
    );
    drop(used);
    // Used a moment ago: not idle for the idle time any more.
    assert!(models.unload_if_due("a", IDLE, false).is_none());
    models.age("a", Duration::from_secs(100));
    // The owner's model with requested-only on is spared now (S-10.18).
    assert!(models.unload_if_due("a", IDLE, true).is_none());
    // An idle time of 0 now means nothing is unloaded for idleness.
    assert!(models.unload_if_due("a", Duration::ZERO, false).is_none());
    assert_eq!(
        models.state("a").map(|(state, _)| state),
        Some(State::Ready)
    );
    let (unload, idle) = models.unload_if_due("a", IDLE, false).unwrap();
    assert!(
        matches!(unload, Unload::Nothing),
        "no model server of its own here"
    );
    assert!(idle >= 100);
    assert_eq!(
        models.state("a").map(|(state, _)| state),
        Some(State::Unloaded)
    );
    assert!(
        models.unload_if_due("a", IDLE, false).is_none(),
        "not ready now"
    );
}

#[test]
fn s10_18_a_model_is_quiet_when_ready_unanswering_and_unused_since_then() {
    let models = models();
    ready(&models, "a");
    let checked = Instant::now();
    assert!(models.quiet_since("a", checked));
    let answering = models.request("a");
    assert!(!models.quiet_since("a", checked), "answering");
    drop(answering);
    assert!(!models.quiet_since("a", checked), "used since the check");
    assert!(models.quiet_since("a", Instant::now()));
    models.unload("a", false);
    assert!(!models.quiet_since("a", Instant::now()), "not ready");
    assert!(!models.quiet_since("unknown", Instant::now()));
}

#[test]
fn s10_18_what_saving_needs_is_the_server_the_file_and_the_command_line() {
    let models = models();
    ready(&models, "a");
    assert!(models.save_facts("a").is_none(), "not started by a load");
    let model = LocalModel::default();
    let inputs = Inputs::default();
    let options = inputs.options(&model.args_spec());
    let launched = Launched::new(
        &model,
        inputs,
        options.clone(),
        (Path::new("m.gguf"), Path::new("llama-server")),
    );
    models.launched_as("a", launched);
    let facts = models.save_facts("a").unwrap();
    assert_eq!((facts.port, facts.key.as_str()), (7, "k"));
    assert_eq!(facts.context, Some(4096));
    assert_eq!(facts.file, Path::new("m.gguf"));
    assert_eq!(facts.program, Path::new("llama-server"));
    assert_eq!(facts.args, options.args());
}
