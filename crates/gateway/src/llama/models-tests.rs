use super::DIED;
use super::Fields;
use super::Found;
use super::Listing;
use super::Models;
use super::State;
use super::Upstream;
use crate::llama::template_check::Thinking;
use serde_json::Value;
use serde_json::json;
fn listing(context: Option<u32>) -> Listing {
    Listing {
        context,
        thinking: Thinking::Switchable,
        own_limit: None,
        fields: Fields::default(),
        file: super::FileFacts::default(),
    }
}

fn list(models: &Models) -> Value {
    serde_json::from_slice(&models.list_body()).unwrap()
}

#[test]
fn s9_1_s9_2_only_ready_models_are_listed_with_the_contracts_fields_in_order() {
    let models = Models::new(
        ["a".to_owned(), "b".to_owned(), "c".to_owned()],
        1_700_000_000,
    );
    assert_eq!(list(&models), json!({"object": "list", "data": []}));
    models.try_begin("a", State::Downloading);
    models.loading("c");
    assert_eq!(models.loading_names(), ["a", "c"]);
    models.ready("c", listing(Some(16_384)), upstream());
    models.loading("b");
    models.ready("b", listing(Some(8192)), upstream());
    models.loading("a");
    let body = String::from_utf8(models.list_body()).unwrap();
    assert!(
        body.starts_with(r#"{"object":"list","data":[{"id":"b","object":"model","created":1700000000,"owned_by":"runvil-gateway","kind":"chat","description":"","context":8192,"thinking":"switchable","images":false,"parallel_tool_calls":true},{"id":"c""#),
        "{body}"
    );
    assert_eq!(models.listed_now(&[], &[], &[], &[]).0, ["b", "c"]);
    assert_eq!(models.loading_names(), ["a"]);
}

#[test]
fn s9_2_s9_4_a_model_without_a_known_context_is_left_out_and_names_are_listed_once() {
    let models = Models::new(["a".to_owned(), "a".to_owned(), "b".to_owned()], 0);
    models.ready("a", listing(None), upstream());
    models.ready("b", listing(Some(4096)), upstream());
    let found = list(&models);
    assert_eq!(found["data"].as_array().unwrap().len(), 1);
    assert_eq!(found["data"][0]["id"], "b");
    assert_eq!(found["data"][0]["context"], 4096);
}

#[test]
fn s1_3_s1_18_s10_1_failed_and_dead_models_are_not_listed() {
    let models = Models::new(["a".to_owned()], 0);
    assert_eq!(models.state("a"), Some((State::Unloaded, None)));
    models.loading("a");
    models.failed("a", "model \"a\": it broke");
    assert_eq!(
        models.state("a"),
        Some((State::Failed, Some("model \"a\": it broke".to_owned())))
    );
    // A new load clears `failed` (S-10.1).
    models.loading("a");
    assert_eq!(models.state("a"), Some((State::Loading, None)));
    models.ready("a", listing(Some(4096)), upstream());
    assert_eq!(models.listed_now(&[], &[], &[], &[]).0, ["a"]);
    models.failed("a", DIED);
    assert_eq!(
        models.listed_now(&[], &[], &[], &[]).0,
        Vec::<String>::new()
    );
    assert_eq!(models.state("a").unwrap().1.as_deref(), Some(DIED));
}

#[test]
fn s9_5_a_big_list_leaves_out_the_extra_fields() {
    let names: Vec<String> = (0..300).map(|n| format!("{n:0>200}")).collect();
    let models = Models::new(names.clone(), 5);
    for name in &names {
        models.ready(name, listing(Some(4096)), upstream());
    }
    let body = models.list_body();
    let found: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(found["data"].as_array().unwrap().len(), 300);
    assert!(found["data"][0].get("created").is_none());
    assert!(found["data"][0].get("owned_by").is_none());
    assert_eq!(found["data"][0]["context"], 4096);
    // Small enough: kept.
    let models = Models::new(names[..10].to_vec(), 5);
    for name in &names[..10] {
        models.ready(name, listing(Some(4096)), upstream());
    }
    let found = list(&models);
    assert_eq!(found["data"][0]["created"], 5);
    assert_eq!(found["data"][0]["owned_by"], "runvil-gateway");
}

#[test]
fn s9_5_a_list_still_over_64_kib_is_warned_about_once_per_start() {
    let names: Vec<String> = (0..400).map(|n| format!("{n:0>200}")).collect();
    let models = Models::new(names.clone(), 5);
    for name in &names {
        models.ready(name, listing(Some(4096)), upstream());
    }
    assert!(!models.0.warned.load(std::sync::atomic::Ordering::Relaxed));
    assert!(models.list_body().len() > 65_536);
    assert!(models.0.warned.load(std::sync::atomic::Ordering::Relaxed));
    // Only once: the next answers do not warn again.
    assert!(!models.warn_once(70_000));
    // A list under 64 KiB never warns.
    let small = Models::new(["a".to_owned()], 5);
    small.ready("a", listing(Some(4096)), upstream());
    small.list_body();
    assert!(!small.0.warned.load(std::sync::atomic::Ordering::Relaxed));
}

fn upstream() -> Upstream {
    Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

#[test]
fn s10_3_s18_34_a_request_finds_the_models_state_address_and_download() {
    let models = Models::new(["a".to_owned(), "b".to_owned()], 0);
    assert_eq!(models.names(), ["a", "b"]);
    assert_eq!(models.find("A"), None);
    let found = models.find("a").unwrap();
    assert_eq!(found.state, State::Unloaded);
    models.try_begin("a", State::Downloading);
    // Progress counts only while downloading.
    models.download_progress("b", 1, 2);
    models.download_progress("a", 50, 200);
    assert_eq!(
        models.find("a"),
        Some(Found {
            state: State::Downloading,
            upstream: None,
            download: Some((50, 200)),
            waiting: false,
            parallel_tool_calls: None,
            started_up: true,
        })
    );
    assert_eq!(models.find("b").unwrap().download, None);
    models.loading("a");
    assert_eq!(models.find("a").unwrap().download, None);
    assert!(models.running().is_empty());
    models.ready("a", listing(Some(4096)), upstream());
    assert_eq!(models.find("a").unwrap().upstream, Some(upstream()));
    assert_eq!(models.running(), ["a"]);
    models.failed("a", "gone");
    assert_eq!(models.find("a").unwrap().upstream, None);
    assert!(models.running().is_empty());
}

#[test]
fn s1_2_s10_3_a_start_up_model_waits_for_its_turn_until_its_load_begins_or_is_dropped() {
    let models = Models::new(["a".to_owned(), "b".to_owned(), "c".to_owned()], 0);
    models.waiting_for_start_up(&["a".to_owned(), "b".to_owned(), "x".to_owned()]);
    assert!(models.find("a").unwrap().waiting);
    assert!(!models.find("c").unwrap().waiting);
    assert_eq!(models.find("x"), None);
    models.loading("a");
    assert!(!models.find("a").unwrap().waiting);
    models.not_waiting("b");
    assert!(!models.find("b").unwrap().waiting);
    models.waiting_for_start_up(&["c".to_owned()]);
    models.failed("c", "no program");
    assert!(!models.find("c").unwrap().waiting);
}

#[test]
fn s1_17_s1_18_loading_a_model_whose_server_died_counts_one_restart() {
    let models = Models::new(["m".to_owned()], 0);
    assert!(!models.has_died("m"));
    models.failed("m", "model \"m\": file not found");
    assert!(!models.has_died("m"));
    // A load after an ordinary failure is no restart.
    assert!(models.try_begin("m", State::Loading));
    assert_eq!(models.restarts("m"), 0);
    models.failed("m", super::DIED);
    assert!(models.has_died("m"));
    assert!(models.try_begin("m", State::Loading));
    assert!(!models.has_died("m"));
    assert_eq!(models.restarts("m"), 1);
    // A second load while that one runs begins nothing and counts nothing.
    assert!(!models.try_begin("m", State::Loading));
    assert_eq!(models.restarts("m"), 1);
    assert!(models.unnoticed_exit("m").is_none());
}

#[test]
fn s1_19_an_abandoned_load_is_cancelled_and_ends_unloaded_with_no_bytes_loaded() {
    let models = Models::new(["m".to_owned(), "ready".to_owned()], 0);
    // Only a load still running is abandoned.
    models.abandon("ready");
    assert!(!models.is_cancelled("ready"));
    assert!(models.try_begin("m", State::Loading));
    models.load_bytes("m", 1000);
    models.loaded_bytes("m", 400);
    models.abandon("m");
    assert!(models.is_cancelled("m"));
    models.cancelled("m", true);
    assert_eq!(models.state("m"), Some((State::Unloaded, None)));
    assert_eq!(models.progress("m").map(|p| p.loaded), Some(0));
    // An unload's cancel keeps the loaded bytes (S-10.22).
    assert!(models.try_begin("m", State::Loading));
    models.loaded_bytes("m", 400);
    let _ = models.unload("m", false);
    models.cancelled("m", true);
    assert_eq!(models.progress("m").map(|p| p.loaded), Some(400));
}
