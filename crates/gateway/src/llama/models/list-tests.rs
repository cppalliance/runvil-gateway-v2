use super::super::FileFacts;
use super::super::Listing;
use super::super::Models;
use super::super::State;
use super::super::Upstream;
use crate::llama::models::Fields;
use crate::llama::template_check::Thinking;
use crate::settings::online::OnlineModel;
use serde_json::Value;
use serde_json::json;
/// A file found on disk, named by its location (S-9.8).
const FILE_A: &str = "C:\\Users\\me\\.runvil\\models\\Qwen3-8B-Q4_K_M.gguf";
/// Another file with the same public name, elsewhere.
const FILE_B: &str = "D:/scan/Qwen3-8B-Q4_K_M.GGUF";

fn listing(file: FileFacts) -> Listing {
    Listing {
        context: Some(4096),
        thinking: Thinking::Switchable,
        own_limit: None,
        fields: Fields::default(),
        file,
    }
}

fn upstream() -> Upstream {
    Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

/// `models` with each of `names` ready.
fn ready(models: &Models, names: &[&str]) {
    for name in names {
        models.ready(name, listing(FileFacts::default()), upstream());
    }
}

fn ids(body: &[u8]) -> Vec<String> {
    let list: Value = serde_json::from_slice(body).unwrap();
    list["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect()
}

fn online(name: &str) -> OnlineModel {
    OnlineModel {
        name: name.to_owned(),
        kind: "chat".to_owned(),
        description: String::new(),
        context: Some(8192),
        thinking: "never".to_owned(),
        upstream: name.to_owned(),
        endpoint: "e".to_owned(),
        capabilities: serde_json::Map::new(),
    }
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn s9_2_s9_9_a_model_named_by_its_location_is_listed_by_its_public_name() {
    let models = Models::new(["entry".to_owned()], 0);
    ready(&models, &["entry", FILE_A]);
    let order = strings(&["entry", FILE_A]);
    let body = models.list_with(&[], &order, &[], &[]).unwrap();
    assert_eq!(ids(&body), ["entry", "Qwen3-8B-Q4_K_M"]);
    let text = String::from_utf8(body).unwrap();
    assert!(!text.contains("models"), "no path: {text}");
    // `/admin/status`'s `models` follows the list (S-10.24).
    assert_eq!(
        models.listed_now(&order, &[], &[], &[]).0,
        ["entry", "Qwen3-8B-Q4_K_M"]
    );
}

#[test]
fn s9_1_the_entries_come_first_then_the_other_local_models_in_the_librarys_order() {
    // Loaded in another order than the library's.
    let models = Models::new(["second".to_owned(), "first".to_owned()], 0);
    ready(
        &models,
        &["z/found:Q8_0", "first", "a/found:Q4_0", "second"],
    );
    let order = strings(&["second", "first", "a/found:Q4_0", "z/found:Q8_0"]);
    let body = models.list_with(&[], &order, &[], &[]).unwrap();
    // Each repo's plain name follows its quant's entry (S-9.22).
    assert_eq!(
        ids(&body),
        [
            "second",
            "first",
            "a/found:Q4_0",
            "a/found",
            "z/found:Q8_0",
            "z/found"
        ]
    );
    // A model the library's last list does not hold yet comes last, in
    // the order it loaded.
    let body = models
        .list_with(&[], &strings(&["second", "first"]), &[], &[])
        .unwrap();
    assert_eq!(
        ids(&body),
        [
            "second",
            "first",
            "z/found:Q8_0",
            "z/found",
            "a/found:Q4_0",
            "a/found"
        ]
    );
}

#[test]
fn s9_4_s9_9_one_entry_per_id_the_one_a_request_reaches() {
    // Two ready files with one public name: the first in the library's
    // order stays, in its own place.
    let models = Models::new(Vec::<String>::new(), 0);
    ready(&models, &[FILE_B, "other", FILE_A]);
    let order = strings(&[FILE_A, "other", FILE_B]);
    let body = models.list_with(&[], &order, &[], &[]).unwrap();
    assert_eq!(ids(&body), ["Qwen3-8B-Q4_K_M", "other"]);
    // A model whose own name is that text wins, even when it is not
    // listed (not loaded): requests naming the text reach it.
    let models = Models::new(["Qwen3-8B-Q4_K_M".to_owned()], 0);
    ready(&models, &[FILE_A]);
    let order = strings(&["Qwen3-8B-Q4_K_M", FILE_A]);
    let body = models.list_with(&[], &order, &[], &[]).unwrap();
    assert_eq!(ids(&body), Vec::<String>::new());
    // So does a model the library knows by that name but never loaded.
    let models = Models::new(Vec::<String>::new(), 0);
    ready(&models, &[FILE_A]);
    let order = strings(&["Qwen3-8B-Q4_K_M", FILE_A]);
    assert!(ids(&models.list_with(&[], &order, &[], &[]).unwrap()).is_empty());
    // And an online model of that name.
    let models = Models::new(Vec::<String>::new(), 0);
    ready(&models, &[FILE_A]);
    let order = strings(&[FILE_A]);
    let online = [online("Qwen3-8B-Q4_K_M")];
    let body = models.list_with(&online, &order, &[], &[]).unwrap();
    assert_eq!(ids(&body), ["Qwen3-8B-Q4_K_M"]);
    let list: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(list["data"][0]["owned_by"], "e", "the online model's entry");
    assert!(models.listed_now(&order, &online, &[], &[]).0.is_empty());
}

#[test]
fn s9_2_s9_16_quant_and_native_context_come_after_the_contracts_fields_when_known() {
    let models = Models::new(["known".to_owned(), "unknown".to_owned()], 7);
    models.ready(
        "known",
        listing(FileFacts {
            embedding: false,
            quant: Some("Q4_K_M".to_owned()),
            native_context: Some(40_960),
        }),
        upstream(),
    );
    ready(&models, &["unknown"]);
    let body = models
        .list_with(&[], &strings(&["known", "unknown"]), &[], &[])
        .unwrap();
    let text = String::from_utf8(body).unwrap();
    assert!(
        text.contains(r#"{"id":"known","object":"model","created":7,"owned_by":"runvil-gateway","kind":"chat","description":"","context":4096,"thinking":"switchable","images":false,"parallel_tool_calls":true,"quant":"Q4_K_M","native_context":40960}"#),
        "{text}"
    );
    assert!(
        text.contains(r#""id":"unknown","object":"model","created":7,"owned_by":"runvil-gateway","kind":"chat","description":"","context":4096,"thinking":"switchable","images":false,"parallel_tool_calls":true}"#),
        "left out when not known: {text}"
    );
}

#[test]
fn s9_5_quant_and_native_context_are_left_out_of_a_big_list() {
    let names: Vec<String> = (0..300).map(|n| format!("{n:0>200}")).collect();
    let models = Models::new(names.clone(), 5);
    for name in &names {
        let file = FileFacts {
            embedding: false,
            quant: Some("Q8_0".to_owned()),
            native_context: Some(4096),
        };
        models.ready(name, listing(file), upstream());
    }
    let list: Value =
        serde_json::from_slice(&models.list_with(&[], &names, &[], &[]).unwrap()).unwrap();
    assert!(list["data"][0].get("quant").is_none());
    assert!(list["data"][0].get("native_context").is_none());
}

#[tokio::test]
async fn s9_1_a_list_that_cannot_be_built_is_500_blocking_task_failed() {
    let response = super::super::routes::answer(Err("the states could not be read".to_owned()));
    assert_eq!(response.status(), 500);
    let body = axum::body::to_bytes(response.into_body(), 1 << 16)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        body["error"],
        json!({
            "message": "listing models failed: the states could not be read",
            "type": "server_error",
            "code": "blocking_task_failed",
        })
    );
    // Never an empty body in its place; a built list answers 200.
    let response = super::super::routes::answer(Ok(b"{}".to_vec()));
    assert_eq!(response.status(), 200);
}

#[test]
fn s9_2_s6_21_a_model_found_to_be_an_embedding_model_by_its_file_is_listed_so() {
    let models = Models::new(["vectors".to_owned(), "told".to_owned()], 0);
    let file = FileFacts {
        embedding: true,
        quant: None,
        native_context: None,
    };
    let fields = Fields::of(&crate::settings::LocalModel::default(), file.embedding);
    let thinking = Thinking::of(
        fields.kind.never_thinks(),
        None,
        Some("{{ enable_thinking }}"),
    );
    models.ready(
        "vectors",
        Listing {
            context: Some(2048),
            thinking,
            own_limit: None,
            fields,
            file: file.clone(),
        },
        upstream(),
    );
    // An entry's own `kind` comes first.
    let told = crate::settings::LocalModel {
        kind: Some("chat".to_owned()),
        ..crate::settings::LocalModel::default()
    };
    let fields = Fields::of(&told, file.embedding);
    models.ready(
        "told",
        Listing {
            context: Some(2048),
            thinking: Thinking::of(fields.kind.never_thinks(), None, None),
            own_limit: None,
            fields,
            file,
        },
        upstream(),
    );
    let list: Value = serde_json::from_slice(
        &models
            .list_with(&[], &strings(&["vectors", "told"]), &[], &[])
            .unwrap(),
    )
    .unwrap();
    assert_eq!(list["data"][0]["kind"], "embedding");
    assert_eq!(list["data"][0]["thinking"], "never");
    assert_eq!(list["data"][0]["parallel_tool_calls"], false);
    assert_eq!(list["data"][1]["kind"], "chat");
    assert!(
        models
            .find("vectors")
            .is_some_and(|found| found.state == State::Ready)
    );
}

fn alias(name: &str, model: &str) -> crate::settings::Alias {
    crate::settings::Alias {
        name: name.to_owned(),
        model: model.to_owned(),
    }
}

#[test]
fn s9_4_s9_1_s9_12_alias_entries_copy_their_model_with_alias_for_after_the_others() {
    let models = Models::new(["entry".to_owned(), "cold".to_owned()], 7);
    ready(&models, &["entry", FILE_A]);
    let order = strings(&["entry", "cold", FILE_A]);
    let aliases = [
        alias("talk", "entry"),
        alias("ghost", "nowhere"),
        alias("sleepy", "cold"),
        alias("far", "gpt"),
        alias("hand", "Qwen3-8B-Q4_K_M"),
    ];
    let online = [online("gpt")];
    let body = models.list_with(&online, &order, &aliases, &[]).unwrap();
    // Aliases come last, in `[[alias]]` order; one whose model is not
    // listed (matches nothing, or is not loaded) has no entry.
    assert_eq!(
        ids(&body),
        ["entry", "Qwen3-8B-Q4_K_M", "gpt", "talk", "far", "hand"]
    );
    let list: Value = serde_json::from_slice(&body).unwrap();
    let data = list["data"].as_array().unwrap();
    for (alias_at, model_at) in [(3, 0), (4, 2), (5, 1)] {
        let mut copied = data[alias_at].clone();
        assert_eq!(copied["alias_for"], data[model_at]["id"], "{copied}");
        let object = copied.as_object_mut().unwrap();
        object.remove("alias_for");
        object.insert("id".to_owned(), data[model_at]["id"].clone());
        assert_eq!(copied, data[model_at], "a copy of its model's entry");
    }
    assert!(data[0].get("alias_for").is_none());
    // `/admin/status`'s `models` stays the local models' ids (accepted
    // decision for 16.34).
    assert_eq!(
        models.listed_now(&order, &online, &aliases, &[]).0,
        ["entry", "Qwen3-8B-Q4_K_M"]
    );
}

#[test]
fn s9_4_s9_10_an_alias_wins_over_a_file_s_public_name() {
    let models = Models::new(["entry".to_owned()], 0);
    ready(&models, &["entry", FILE_A]);
    let order = strings(&["entry", FILE_A]);
    // In any letter case: a request naming the file's public name reaches
    // the alias's model, so the file's entry is left out.
    for name in ["Qwen3-8B-Q4_K_M", "QWEN3-8B-Q4_K_M"] {
        let aliases = [alias(name, "entry")];
        let body = models.list_with(&[], &order, &aliases, &[]).unwrap();
        assert_eq!(ids(&body), ["entry", name]);
        assert_eq!(models.listed_now(&order, &[], &aliases, &[]).0, ["entry"]);
    }
}

#[test]
fn s9_5_alias_for_is_left_out_of_a_big_list() {
    let names: Vec<String> = (0..300).map(|n| format!("{n:0>200}")).collect();
    let models = Models::new(names.clone(), 5);
    ready(
        &models,
        &names.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let aliases = [alias("talk", &names[0])];
    let list: Value =
        serde_json::from_slice(&models.list_with(&[], &names, &aliases, &[]).unwrap()).unwrap();
    let entry = list["data"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(entry["id"], "talk");
    assert!(entry.get("alias_for").is_none(), "{entry}");
}

#[test]
fn s10_27_s9_1_a_removed_entry_still_answering_stays_listed_until_it_stops() {
    let models = Models::new(["m".to_owned()], 0);
    ready(&models, &["m"]);
    models.removing("m");
    // The apply took it out of the library's order.
    assert_eq!(ids(&models.list_with(&[], &[], &[], &[]).unwrap()), ["m"]);
}

#[test]
fn s9_22_s9_4_a_repo_s_plain_name_follows_its_preferred_quant_s_entry() {
    let q4 = "acme/Tiny-GGUF:Q4_K_M";
    let q8 = "acme/Tiny-GGUF:Q8_0";
    let models = Models::new([q8.to_owned(), q4.to_owned(), "entry".to_owned()], 7);
    let file = FileFacts {
        embedding: false,
        quant: Some("from the header".to_owned()),
        native_context: Some(40_960),
    };
    models.ready(q4, listing(file), upstream());
    ready(&models, &["entry"]);
    let order = strings(&[q8, q4, "entry"]);
    let aliases = [alias("tiny", "acme/Tiny-GGUF")];
    let body = models.list_with(&[], &order, &aliases, &[]).unwrap();
    assert_eq!(ids(&body), [q4, "acme/Tiny-GGUF", "entry", "tiny"]);
    let list: Value = serde_json::from_slice(&body).unwrap();
    let data = list["data"].as_array().unwrap();
    // A copy of its quant's entry, with the quant in `quant`.
    let mut copied = data[1].clone();
    assert_eq!(copied["quant"], "Q4_K_M", "{copied}");
    let object = copied.as_object_mut().unwrap();
    object.insert("id".to_owned(), json!(q4));
    object.insert("quant".to_owned(), json!("from the header"));
    assert_eq!(copied, data[0]);
    // An alias of the plain name copies the quant's entry.
    assert_eq!(data[3]["alias_for"], q4, "{}", data[3]);
    // `/admin/status`'s `models` stays the models' own ids.
    assert_eq!(
        models.listed_now(&order, &[], &aliases, &[]).0,
        [q4, "entry"]
    );
    // Only when the preferred quant is listed.
    let models = Models::new([q8.to_owned(), q4.to_owned()], 7);
    ready(&models, &[q8]);
    let body = models.list_with(&[], &order, &[], &[]).unwrap();
    assert_eq!(ids(&body), [q8]);
    // A model named exactly so keeps the name.
    let models = Models::new([q4.to_owned(), "acme/Tiny-GGUF".to_owned()], 7);
    ready(&models, &[q4]);
    let order = strings(&[q4, "acme/Tiny-GGUF"]);
    assert_eq!(ids(&models.list_with(&[], &order, &[], &[]).unwrap()), [q4]);
}

#[test]
fn s9_4_c5_2_a_speech_id_another_entry_already_has_is_left_out() {
    let models = Models::new(["entry".to_owned()], 7);
    ready(&models, &["entry"]);
    let order = strings(&["entry"]);
    let aliases = [alias("quick", "entry")];
    let online = [online("gpt")];
    let speech = strings(&["entry", "gpt", "quick", "ears"]);
    let body = models
        .list_with(&online, &order, &aliases, &speech)
        .unwrap();
    // Only `ears` is new; the others keep their own entries (S-9.4).
    assert_eq!(ids(&body), ["entry", "gpt", "ears", "quick"]);
    let list: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        list["data"][2],
        json!({"id": "ears", "object": "model", "kind": "transcription"})
    );
}
