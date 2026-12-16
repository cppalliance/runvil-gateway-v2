use crate::llama::models::Fields;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::LocalModel;
fn ready(models: &Models, name: &str) {
    let listing = Listing {
        context: Some(4096),
        thinking: Thinking::Never,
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
    models.try_begin(name, State::Loading);
    assert!(models.ready(name, listing, upstream));
}

#[test]
fn s10_25_a_model_never_loaded_has_nothing_running() {
    let models = Models::new(["a".to_owned()], 0);
    let row = models.status_row("a");
    assert_eq!(row.state, State::Unloaded);
    assert_eq!(row.error, None);
    assert!(!row.loaded);
    assert_eq!(row.pid, None);
    assert_eq!(row.in_progress, 0);
    assert_eq!(row.restarts, 0);
    assert_eq!((row.bytes_loaded, row.bytes_total), (0, 0));
    assert_eq!(row.slots, None);
    assert_eq!(row.context, None);
    // A name the states do not know yet reads the same.
    assert_eq!(models.status_row("unknown").state, State::Unloaded);
}

#[test]
fn s10_25_s10_10_a_ready_model_shows_its_context_requests_and_idle_time() {
    let models = Models::new(["a".to_owned()], 0);
    models.load_bytes("a", 1000);
    models.launched(
        "a",
        &LocalModel {
            name: "a".to_owned(),
            parallel: Some(3),
            ..LocalModel::default()
        },
    );
    ready(&models, "a");
    let row = models.status_row("a");
    assert_eq!(row.state, State::Ready);
    assert!(row.loaded);
    assert_eq!(row.context, Some(4096));
    assert_eq!((row.bytes_loaded, row.bytes_total), (1000, 1000));
    assert_eq!(
        (row.slots, row.running, row.waiting),
        (Some(3), Some(0), Some(0))
    );
    assert!(row.idle_seconds < 5);
    let first = models.request("a");
    let second = models.request("a");
    let row = models.status_row("a");
    assert_eq!(row.in_progress, 2);
    assert_eq!(row.running, Some(2));
    drop((first, second));
    assert_eq!(models.status_row("a").in_progress, 0);
}

#[test]
fn s10_25_s1_18_a_failed_model_shows_its_error_and_no_context() {
    let models = Models::new(["a".to_owned()], 0);
    ready(&models, "a");
    models.failed("a", "it did not start");
    let row = models.status_row("a");
    assert_eq!(row.state, State::Failed);
    assert_eq!(row.error.as_deref(), Some("it did not start"));
    assert!(!row.loaded);
    assert_eq!(row.context, None);
}

#[test]
fn s10_24_the_others_listed_are_the_known_models_not_unloaded_in_order() {
    let models = Models::new(["a".to_owned(), "b".to_owned(), "c".to_owned()], 0);
    ready(&models, "c");
    models.try_begin("b", State::Loading);
    // A model found on disk, never configured.
    ready(&models, "z");
    assert_eq!(
        models.not_unloaded_beside(&["a".to_owned()]),
        ["b", "c", "z"]
    );
    assert_eq!(
        models.not_unloaded_beside(&["b".to_owned(), "c".to_owned()]),
        ["z"]
    );
}
