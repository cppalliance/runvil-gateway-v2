use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use serde_json::json;
/// `name` made ready.
fn ready(models: &Models, name: &str) {
    let listing = Listing {
        context: Some(4096),
        thinking: Thinking::Switchable,
        own_limit: None,
        fields: Fields::default(),
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready(name, listing, upstream));
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn s4_13_the_router_list_gives_every_local_model_by_public_name_with_its_state() {
    let models = Models::new(names(&["a", "b", "c", "d"]), 0);
    ready(&models, "a");
    models.loading("b");
    models.failed("c", "it broke");
    models.loading("d");
    models.downloading("d");
    models.loading("extra");
    // The library's order, a model found by its file among them.
    let order = names(&["a", "b", "c", "d", "C:/models/Found-Q4_K_M.gguf"]);
    let list = serde_json::to_value(models.router_list(&order)).unwrap();
    let row =
        |id: &str, value: &str| json!({"id": id, "object": "model", "status": {"value": value}});
    assert_eq!(
        list,
        json!({"object": "list", "data": [
            row("a", "loaded"),
            row("b", "loading"),
            row("c", "failed"),
            row("d", "loading"),
            row("Found-Q4_K_M", "unloaded"),
            row("extra", "loading"),
        ]})
    );
    let empty = serde_json::to_value(Models::new([], 0).router_list(&[])).unwrap();
    assert_eq!(empty, json!({"object": "list", "data": []}));
}

#[test]
fn s4_13_s9_9_each_public_name_is_listed_once_for_the_model_it_reaches() {
    let models = Models::new(names(&["Exact"]), 0);
    // Of two files with one public name, the loaded one; else the first;
    // an exact name before a file's public name (S-9.10).
    ready(&models, "D:/b/Found.gguf");
    ready(&models, "C:/e/Exact.gguf");
    let order = names(&[
        "Exact",
        "C:/a/Found.gguf",
        "D:/b/Found.gguf",
        "C:/c/Same.gguf",
        "D:/d/Same.gguf",
        "C:/e/Exact.gguf",
    ]);
    let list = serde_json::to_value(models.router_list(&order)).unwrap();
    let row =
        |id: &str, value: &str| json!({"id": id, "object": "model", "status": {"value": value}});
    assert_eq!(
        list["data"],
        json!([
            row("Exact", "unloaded"),
            row("Found", "loaded"),
            row("Same", "unloaded"),
        ])
    );
}

#[test]
fn s4_15_health_names_the_entries_in_file_order_then_the_others_not_unloaded() {
    let models = Models::new(names(&["b", "a"]), 0);
    models.loading("a");
    models.failed("C:/models/Found.gguf", "it broke");
    models.know("idle");
    ready(&models, "other");
    models.loading("fetching");
    models.downloading("fetching");
    let entries = names(&["b", "a", "never-known"]);
    let shown: Vec<(String, &str)> = models.health_models(&entries);
    let expected: Vec<(String, &str)> = [
        ("b", "unloaded"),
        ("a", "loading"),
        ("never-known", "unloaded"),
        ("Found", "failed"),
        ("other", "ready"),
        ("fetching", "downloading"),
    ]
    .into_iter()
    .map(|(id, state)| (id.to_owned(), state))
    .collect();
    assert_eq!(shown, expected);
}
