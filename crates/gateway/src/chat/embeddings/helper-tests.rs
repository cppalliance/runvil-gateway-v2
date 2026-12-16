//! Which model answers an embeddings request and the default embedding
//! helper (S-15.32, S-15.36, S-15.37), through the real route table. The
//! model servers are stand-ins on this computer; no model is downloaded.

use crate::chat::fake_server::Answer;
use crate::chat::fake_server::Log;
use crate::chat::fake_server::SERVER_KEY;
use crate::chat::fake_server::asked;
use crate::chat::fake_server::json_reply;
use crate::chat::fake_server::model_server;
use crate::chat::fake_server::text;
use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::ModelKind;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use serde_json::Value;
use serde_json::json;
use std::sync::Arc;
const DEFAULT: &str = "unsloth/bge-small-en-v1.5";

/// A gate whose models, library and loads share their states.
fn shared() -> Arc<AppState> {
    let gate = gate(true);
    // No model server program exists in a unit test: a load fails at once.
    gate.loads
        .program_found(Err("no model server in a unit test".to_owned()));
    Arc::new(gate)
}

/// What the model server answers: one vector of width 3.
fn vectors() -> Answer {
    Arc::new(|_, _, _| {
        json_reply(
            200,
            &json!({"object": "list", "model": "emb", "usage": {"prompt_tokens": 1, "total_tokens": 1},
            "data": [{"object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3]}]}),
        )
    })
}

/// `name` is ready on `port`, of `kind`.
fn ready(gate: &AppState, name: &str, port: u16, kind: ModelKind) {
    let listing = Listing {
        context: Some(512),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields {
            kind,
            ..Fields::default()
        },
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port,
        key: SERVER_KEY.to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(gate.models.ready(name, listing, upstream));
}

/// The helper added and running on `port`.
fn running_helper(gate: &AppState, port: u16) -> String {
    let name = gate.loads.add_helper(0);
    ready(gate, &name, port, ModelKind::Embedding);
    name
}

async fn ask(gate: &Arc<AppState>, body: &Value) -> (u16, Value) {
    let request = asked("POST", "/v1/embeddings", Some(&body.to_string()), true);
    let answer = call(gate, request).await;
    let status = answer.status().as_u16();
    (status, serde_json::from_str(&text(answer).await).unwrap())
}

fn requests(log: &Log) -> usize {
    log.lock().unwrap().len()
}

#[tokio::test]
async fn s15_32_the_embedding_model_named_in_any_of_its_forms_is_the_helper() {
    let (port, log) = model_server(vectors()).await;
    let gate = shared();
    let name = running_helper(&gate, port);
    assert_eq!(name, DEFAULT);
    for model in [
        DEFAULT,
        "UNSLOTH/bge-small-en-v1.5",
        "unsloth/bge-small-en-v1.5-GGUF",
        "unsloth/bge-small-en-v1.5-gguf:f16",
    ] {
        let (status, _) = ask(&gate, &json!({"model": model, "input": "a"})).await;
        assert_eq!(status, 200, "{model}");
    }
    assert_eq!(requests(&log), 4);
}

#[tokio::test]
async fn s15_32_a_model_with_exactly_the_embedding_model_s_name_answers_as_configured() {
    let (port, log) = model_server(vectors()).await;
    let gate = shared();
    let entry: crate::settings::LocalModel = toml::from_str(&format!(
        "name = \"{DEFAULT}\"\nsource = \"C:/m.gguf\"\nkind = \"embedding\"\n"
    ))
    .unwrap();
    gate.library.set_local_models(vec![entry]);
    ready(&gate, DEFAULT, port, ModelKind::Embedding);
    let (status, _) = ask(&gate, &json!({"model": DEFAULT, "input": "a"})).await;
    assert_eq!(status, 200);
    assert_eq!(requests(&log), 1);
    // No helper is added beside it, also for a request with no model.
    let (status, _) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(status, 200);
    assert_eq!(gate.models.helper_name(), None);
}

#[tokio::test]
async fn s15_32_a_model_known_not_to_make_embeddings_is_answered_by_the_helper_and_not_loaded() {
    let (chat_port, chat_log) = model_server(vectors()).await;
    let (port, log) = model_server(vectors()).await;
    let gate = shared();
    ready(&gate, "chat", chat_port, ModelKind::Chat);
    running_helper(&gate, port);
    let (status, _) = ask(&gate, &json!({"model": "chat", "input": "a"})).await;
    assert_eq!(status, 200);
    assert_eq!((requests(&log), requests(&chat_log)), (1, 0));
    // Its entry says so while it is not loaded: still the helper, and the
    // named model is not loaded.
    let entry: crate::settings::LocalModel = toml::from_str(
        "name = \"ranker\"\nsource = \"org/ranker-GGUF:Q4_K_M\"\nkind = \"classifier\"\n",
    )
    .unwrap();
    gate.models.know("ranker");
    gate.library.set_local_models(vec![entry]);
    let (status, _) = ask(&gate, &json!({"model": "ranker", "input": "a"})).await;
    assert_eq!(status, 200);
    assert_eq!(requests(&log), 2);
    assert_eq!(
        gate.models.state("ranker").map(|(state, _)| state.name()),
        Some("unloaded")
    );
}

#[tokio::test]
async fn s15_32_with_no_model_the_first_loaded_embedding_model_answers() {
    let (chat_port, chat_log) = model_server(vectors()).await;
    let (helper_port, helper_log) = model_server(vectors()).await;
    let gate = shared();
    running_helper(&gate, helper_port);
    ready(&gate, "chat", chat_port, ModelKind::Chat);
    for body in [json!({"input": "a"}), json!({"model": "", "input": "a"})] {
        let (status, _) = ask(&gate, &body).await;
        assert_eq!(status, 200, "{body}");
    }
    assert_eq!((requests(&helper_log), requests(&chat_log)), (2, 0));
}

#[tokio::test]
async fn s15_32_with_no_model_and_no_embedding_model_loaded_the_helper_adds_itself() {
    // Exactly one model, a chat model: the helper (its load fails here,
    // because no model server program exists in a unit test).
    let (chat_port, chat_log) = model_server(vectors()).await;
    let gate = shared();
    ready(&gate, "chat", chat_port, ModelKind::Chat);
    let (status, body) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(requests(&chat_log), 0);
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));

    // Several models: the helper.
    let gate = shared();
    ready(&gate, "a", chat_port, ModelKind::Chat);
    ready(&gate, "b", chat_port, ModelKind::Chat);
    let (status, _) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(status, 502);
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));

    // None at all: the helper.
    let gate = shared();
    let (status, _) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(status, 502);
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));
    assert_eq!(requests(&chat_log), 0);
}

#[tokio::test]
async fn s15_32_the_only_model_known_is_asked_as_named_when_its_kind_is_not_known() {
    let gate = shared();
    gate.models.know("m");
    let (status, body) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (503, Some("model_not_loaded"))
    );
    assert_eq!(gate.models.helper_name(), None);
}

#[tokio::test]
async fn s15_37_the_first_request_adds_the_helper_and_loads_it_though_load_on_request_is_off() {
    let gate = shared();
    assert!(!gate.loads.loading().load_on_request);
    let (status, body) = ask(&gate, &json!({"model": DEFAULT, "input": "a"})).await;
    // A load was begun: with no model server program it failed.
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (502, Some("model_load_failed"))
    );
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));
    let entries = gate.library.local_models();
    let helper = entries.iter().find(|entry| entry.name == DEFAULT).unwrap();
    // Its source is what is downloaded; it has no other settings but its kind.
    assert_eq!(helper.source, "unsloth/bge-small-en-v1.5-GGUF:F16");
    assert_eq!(helper.kind.as_deref(), Some("embedding"));
    assert_eq!(helper.context, None);
}

#[tokio::test]
async fn s15_37_requests_arriving_together_on_first_use_all_get_the_same_helper() {
    let gate = shared();
    let names: Vec<String> = futures_util::future::join_all((0..8).map(|_| {
        let gate = Arc::clone(&gate);
        async move {
            tokio::spawn(async move { gate.loads.add_helper(-1) })
                .await
                .unwrap()
        }
    }))
    .await;
    assert!(names.iter().all(|name| name == DEFAULT));
    let entries = gate.library.local_models();
    assert_eq!(
        entries.iter().filter(|entry| entry.name == DEFAULT).count(),
        1
    );
    assert_eq!(gate.models.names(), [DEFAULT]);
    // The layers decided by the first stay.
    assert_eq!(gate.models.helper_layers(DEFAULT), Some(-1));
    assert_eq!(gate.loads.add_helper(0), DEFAULT);
    assert_eq!(gate.models.helper_layers(DEFAULT), Some(-1));
}

#[tokio::test]
async fn s15_37_an_apply_of_the_model_list_keeps_the_helper_in_it() {
    let gate = shared();
    gate.loads.add_helper(0);
    gate.library.set_local_models(Vec::new());
    assert!(
        gate.library
            .local_models()
            .iter()
            .any(|entry| entry.name == DEFAULT)
    );
    // The entry of a configured model of that name takes its place.
    let entry: crate::settings::LocalModel =
        toml::from_str(&format!("name = \"{DEFAULT}\"\nsource = \"C:/m.gguf\"\n")).unwrap();
    gate.library.set_local_models(vec![entry]);
    let entries = gate.library.local_models();
    let same: Vec<_> = entries
        .iter()
        .filter(|entry| entry.name == DEFAULT)
        .collect();
    assert_eq!(same.len(), 1);
    assert_eq!(same[0].source, "C:/m.gguf");
}

#[tokio::test]
async fn s15_32_a_form_of_the_embedding_model_adds_the_helper_when_none_is_there_yet() {
    for model in [
        "unsloth/bge-small-en-v1.5-GGUF",
        "unsloth/bge-small-en-v1.5-gguf:f16",
        "UNSLOTH/BGE-SMALL-EN-V1.5",
    ] {
        let gate = shared();
        let (status, body) = ask(&gate, &json!({"model": model, "input": "a"})).await;
        // The helper was added and its load begun (it fails here: no
        // model server program), not a 404 for a name nobody has.
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (502, Some("model_load_failed")),
            "{model}"
        );
        assert_eq!(
            gate.models.helper_name().as_deref(),
            Some(DEFAULT),
            "{model}"
        );
    }
}

#[tokio::test]
async fn s15_32_the_helper_is_no_known_model_so_the_only_configured_one_still_answers() {
    let gate = shared();
    let entry: crate::settings::LocalModel = toml::from_str(
        "name = \"own\"
source = \"C:/m.gguf\"
kind = \"embedding\"
",
    )
    .unwrap();
    gate.library.set_local_models(vec![entry]);
    gate.models.know("own");
    // Before: the one model known, asked as named (not loaded here).
    let (status, body) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (503, Some("model_not_loaded"))
    );
    // A request naming the default adds the helper.
    let (status, _) = ask(&gate, &json!({"model": DEFAULT, "input": "a"})).await;
    assert_eq!(status, 502);
    assert!(gate.models.helper_name().is_some());
    // The same answer as before: still the configured model.
    let (status, body) = ask(&gate, &json!({"input": "a"})).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (503, Some("model_not_loaded"))
    );
}

#[tokio::test]
async fn s15_37_an_apply_takes_a_helper_that_no_longer_matches_off_the_list() {
    let gate = shared();
    gate.loads.add_helper(0);
    // Nothing changed: it stays.
    assert_eq!(gate.loads.apply_embedding(false, &[]), None);
    assert_eq!(gate.models.helper_name().as_deref(), Some(DEFAULT));
    // The model or device changed: off the list and no longer the helper.
    assert_eq!(
        gate.loads.apply_embedding(true, &[]).as_deref(),
        Some(DEFAULT)
    );
    assert_eq!(gate.models.helper_name(), None);
    assert!(
        !gate
            .library
            .local_models()
            .iter()
            .any(|entry| entry.name == DEFAULT)
    );
    // While it is going, a new helper of that name is not added over it.
    gate.loads.add_helper(0);
    assert_eq!(gate.models.helper_name(), None);
    assert!(gate.library.local_models().is_empty());
    // Once it is forgotten, the next need adds a new one.
    gate.models.forget(DEFAULT);
    gate.loads.add_helper(-1);
    assert_eq!(gate.models.helper_layers(DEFAULT), Some(-1));
}

#[tokio::test]
async fn s15_37_a_configured_entry_of_the_helper_s_name_makes_it_an_ordinary_model() {
    let gate = shared();
    gate.loads.add_helper(0);
    let entry: crate::settings::LocalModel =
        toml::from_str(&format!("name = \"{DEFAULT}\"\nsource = \"C:/m.gguf\"\n")).unwrap();
    gate.library.set_local_models(vec![entry.clone()]);
    assert_eq!(gate.loads.apply_embedding(true, &[entry]), None);
    assert_eq!(gate.models.helper_layers(DEFAULT), None);
    assert!(gate.loads.embedding_configured());
}

#[tokio::test]
async fn s10_13_a_request_holding_a_replaced_helper_that_would_start_it_again_gets_503() {
    let gate = shared();
    let name = gate.loads.add_helper(0);
    gate.loads.apply_embedding(true, &[]);
    let error = super::loaded(&gate, &clock(), &name).await.unwrap_err();
    assert_eq!(error.status().as_u16(), 503);
    assert_eq!(error.code(), "model_busy");
    assert_eq!(
        error.message(),
        format!("`{DEFAULT}` was just removed or replaced; try again")
    );
}

#[tokio::test]
async fn s10_13_a_new_request_waits_for_the_replaced_helper_to_go_then_adds_a_new_one() {
    let gate = shared();
    gate.loads.add_helper(0);
    gate.loads.apply_embedding(true, &[]);
    let waiting = {
        let gate = Arc::clone(&gate);
        tokio::spawn(async move { super::name(&gate, &clock()).await })
    };
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(!waiting.is_finished());
    gate.models.forget(DEFAULT);
    let name = tokio::time::timeout(std::time::Duration::from_secs(10), waiting)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(name, DEFAULT);
    assert!(gate.models.helper_layers(DEFAULT).is_some());
}

/// The clocks of a request now, with the limits in effect.
fn clock() -> crate::chat::limits::Clock {
    crate::chat::limits::Clock::start(
        crate::chat::Limits::from_seconds(1, 1, 120),
        tokio::time::Instant::now(),
    )
}

#[tokio::test]
async fn s8_5_s15_37_the_wait_for_a_replaced_helper_ends_at_the_first_word_limit() {
    let gate = shared();
    gate.loads.add_helper(0);
    gate.loads.apply_embedding(true, &[]);
    // Nothing ever forgets the old helper: the wait ends at the limit,
    // with the answer S-8.5 gives.
    let error = super::name(&gate, &clock()).await.unwrap_err();
    assert_eq!(error.status().as_u16(), 504);
    assert_eq!(error.code(), "first_token_timeout");
}

#[tokio::test]
async fn s10_27_a_removed_configured_model_is_not_answered_as_a_replaced_helper() {
    let gate = shared();
    let entry: crate::settings::LocalModel = toml::from_str(
        "name = \"own\"
source = \"C:/m.gguf\"
kind = \"embedding\"
",
    )
    .unwrap();
    gate.library.set_local_models(vec![entry]);
    gate.models.know("own");
    gate.models.removing("own");
    let (_, body) = ask(&gate, &json!({"model": "own", "input": "a"})).await;
    assert_ne!(body["error"]["code"], "model_busy", "{body}");
}
