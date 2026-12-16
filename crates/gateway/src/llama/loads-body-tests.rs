use super::Call;
use super::LoadRequest;
use super::Loads;
use super::settings;
use crate::hf::Whose;
use crate::llama::models::Given;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::settings::GpuLayers;
use crate::settings::LocalModel;
use crate::settings::Written;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
/// The settings `body` gives.
fn call(body: &Value) -> Call {
    settings(body.as_object().unwrap())
}

/// The layers `value` gives for `gpu_layers`, or its problem.
fn layers(value: &Value) -> Result<GpuLayers, Vec<String>> {
    let call = call(&json!({ "model": "m", "gpu_layers": value }));
    if call.problems.is_empty() {
        Ok(call.layers)
    } else {
        Err(call.problems)
    }
}

const LAYERS: &str = "`gpu_layers` must be \"auto\" or a whole number from -1 to 2147483647";

#[test]
fn s11_2_every_problem_is_listed_in_s11_1_s_order() {
    let call = call(&json!({
        "model": "m",
        "chat_template": 5,
        "memory_mapping": "swap",
        "cache_ram": -2,
        "ctx_checkpoints": 257,
        "n_ubatch": true,
        "n_batch": 0,
        "cache_type_v": [],
        "cache_type_k": 1,
        "gpu_layers": "many",
    }));
    assert_eq!(
        call.problems,
        [
            LAYERS,
            "`cache_type_k` must be a string",
            "`cache_type_v` must be a string",
            "`n_batch` must be a whole number from 1 to 65536",
            "`n_ubatch`: Expected a number, got a boolean.",
            "`ctx_checkpoints` must be a whole number from 0 to 256",
            "`cache_ram` must be a whole number from -1 to 1048576",
            "`memory_mapping` must be one of auto, none, mmap, mlock, mmap-mlock, direct-io",
            "`chat_template` must be a string",
        ]
    );
    let call = super::settings(
        json!({ "gpu_layers": true, "n_batch": 70_000, "n_ubatch": 7.0, "chat_template": "x".repeat(524_289) })
            .as_object()
            .unwrap(),
    );
    assert_eq!(
        call.problems,
        [
            "`gpu_layers`: Expected a number, got a boolean.",
            "`n_batch` must be a whole number from 1 to 65536",
            "`n_ubatch` must be a whole number from 1 to 65536",
            "Chat template exceeds the 524288-byte limit.",
        ]
    );
}

#[test]
fn s11_1_the_load_route_takes_its_yes_keys_and_ignores_the_others() {
    let call = call(&json!({
        "model": "m",
        "gpu_layers": 7,
        "cache_type_k": " Q8_0 ",
        "cache_type_v": "turbo",
        "n_batch": 65_536,
        "n_ubatch": 1,
        "ctx_checkpoints": 0,
        "cache_ram": -1,
        "memory_mapping": " MMAP ",
        "chat_template": "{{ messages }}",
        "context": "not a number",
        "flash_attention": "no",
        "extra_args": 3,
    }));
    assert!(call.problems.is_empty(), "{:?}", call.problems);
    assert_eq!(call.layers, GpuLayers::Layers(7));
    let text = |text: &str| Some(Written::Text(text.to_owned()));
    assert_eq!(
        call.given,
        Some(Given {
            cache_type_k: text(" Q8_0 "),
            cache_type_v: text("turbo"),
            n_batch: Some(65_536),
            n_ubatch: Some(1),
            ctx_checkpoints: Some(0),
            cache_ram: Some(-1),
            memory_mapping: text(" MMAP "),
            chat_template: text("{{ messages }}"),
        })
    );
}

#[test]
fn s11_7_gpu_layers_is_read_loosely_as_a_whole_number() {
    for (value, want) in [
        (json!(7), 7),
        (json!(0), 0),
        (json!(7.0), 7),
        (json!(1e3), 1000),
        (json!(" 7 "), 7),
        (json!("7.00"), 7),
        (json!("+7"), 7),
        (json!("1_000"), 1000),
        (json!("2147483647"), 2_147_483_647),
    ] {
        assert_eq!(layers(&value), Ok(GpuLayers::Layers(want)), "{value}");
    }
    for value in [
        json!(7.5),
        json!("7.5"),
        json!("7.01"),
        json!("seven"),
        json!(""),
        json!("1__0"),
        json!("_1"),
        json!("1_"),
        json!("1e3"),
        json!("0x7"),
        json!(".0"),
        json!("99999999999999999999"),
        json!(1e20),
        json!(2_147_483_648_u64),
        json!(-2),
        json!("-2"),
        json!("AUTO"),
        json!([]),
        json!({}),
    ] {
        assert_eq!(layers(&value), Err(vec![LAYERS.to_owned()]), "{value}");
    }
}

#[test]
fn s10_29_s11_7_minus_one_auto_null_and_left_out() {
    assert_eq!(layers(&json!(-1)), Ok(GpuLayers::LlamaCpp));
    assert_eq!(layers(&json!("-1")), Ok(GpuLayers::LlamaCpp));
    assert_eq!(layers(&json!(-1.0)), Ok(GpuLayers::LlamaCpp));
    assert_eq!(layers(&json!("auto")), Ok(GpuLayers::Auto));
    assert_eq!(layers(&Value::Null), Ok(GpuLayers::Auto));
    assert_eq!(call(&json!({ "model": "m" })).layers, GpuLayers::Auto);
}

#[test]
fn s10_6_a_call_gives_settings_only_when_it_sets_one_besides_the_layers() {
    for body in [
        json!({ "model": "m" }),
        json!({ "model": "m", "gpu_layers": 3 }),
        json!({ "model": "m", "n_batch": null, "cache_type_k": null }),
        // Blank: not set (S-11.18).
        json!({ "model": "m", "chat_template": "  \n" }),
    ] {
        let call = call(&body);
        assert!(call.problems.is_empty(), "{body}");
        assert_eq!(call.given, None, "{body}");
    }
    let given = call(&json!({ "model": "m", "n_batch": 8 })).given;
    assert_eq!(given.and_then(|given| given.n_batch), Some(8));
}

#[test]
fn e2_2_the_documented_body_reads_as_the_route_reads_it() {
    let body = json!({
        "model": "m",
        "reload": true,
        "keep_loaded": false,
        "allow_partial_fit": false,
        "gpu_layers": 12,
        "cache_type_k": "q8_0",
        "cache_type_v": "q8_0",
        "n_batch": 512,
        "n_ubatch": 128,
        "ctx_checkpoints": 4,
        "cache_ram": 0,
        "memory_mapping": "mmap",
        "chat_template": "{{ messages }}",
    });
    let typed: LoadRequest = serde_json::from_value(body.clone()).unwrap();
    let call = call(&body);
    let given = call.given.unwrap();
    let text = |text: Option<String>| text.map(Written::Text);
    assert!(matches!(typed.gpu_layers, Some(super::Layers::Number(12))));
    assert_eq!(call.layers, GpuLayers::Layers(12));
    assert_eq!(text(typed.cache_type_k), given.cache_type_k);
    assert_eq!(text(typed.cache_type_v), given.cache_type_v);
    assert_eq!(typed.n_batch, given.n_batch);
    assert_eq!(typed.n_ubatch, given.n_ubatch);
    assert_eq!(typed.ctx_checkpoints, given.ctx_checkpoints);
    assert_eq!(typed.cache_ram, given.cache_ram);
    assert_eq!(text(typed.memory_mapping), given.memory_mapping);
    assert_eq!(text(typed.chat_template), given.chat_template);
    let typed: LoadRequest =
        serde_json::from_value(json!({"model": "m", "gpu_layers": "auto"})).unwrap();
    assert!(matches!(typed.gpu_layers, Some(super::Layers::Text(text)) if text == "auto"));
}

/// Loads of `m`, a `[[local_model]]` whose file is missing, with batch 64.
fn loads(models: &Models) -> Arc<Loads> {
    let entry = LocalModel {
        name: "m".to_owned(),
        source: "C:/missing/m.gguf".to_owned(),
        n_batch: Some(64),
        ..LocalModel::default()
    };
    let library = Arc::new(
        crate::library::Library::new(PathBuf::new(), vec![entry], models.clone()).unwrap(),
    );
    Arc::new(Loads::for_tests(models.clone(), library))
}

/// The batch size `m`'s next load uses.
fn batch(models: &Models) -> Option<u32> {
    let entry = LocalModel {
        n_batch: Some(64),
        ..LocalModel::default()
    };
    models.in_effect("m", entry).n_batch
}

#[tokio::test]
async fn s11_2_s10_6_refused_settings_stop_load_and_remember_nothing() {
    let models = Models::new(["m".to_owned()], 0);
    let loads = loads(&models);
    let earlier = models.called("m", GpuLayers::Layers(2), None);
    earlier.end(true);
    let refused = loads
        .load_calling(
            "m",
            (false, Whose::Nobody),
            (
                call(&json!({ "model": "m", "n_batch": 0, "gpu_layers": false })),
                false,
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        refused.object(),
        json!({
            "message": "`gpu_layers`: Expected a number, got a boolean.; `n_batch` must be a whole number from 1 to 65536",
            "type": "invalid_request_error",
            "code": "invalid_load_settings",
        })
    );
    assert_eq!(
        models.in_effect("m", LocalModel::default()).gpu_layers,
        GpuLayers::Layers(2)
    );
    assert_eq!(
        models.state("m").map(|(state, _)| state),
        Some(State::Unloaded)
    );
    // The model is found first (S-10.5's order).
    let missing = loads
        .load_calling(
            "nope",
            (false, Whose::Nobody),
            (call(&json!({ "model": "nope", "n_batch": 0 })), false),
        )
        .await
        .unwrap_err();
    assert_eq!(missing.code(), "model_not_found");
}

#[tokio::test]
async fn s11_21_a_call_s_template_that_cannot_be_used_is_one_of_its_problems() {
    let models = Models::new(["m".to_owned()], 0);
    let loads = loads(&models);
    let refused = loads
        .load_calling(
            "m",
            (false, Whose::Nobody),
            (
                call(&json!({
                    "model": "m",
                    "n_ubatch": 0,
                    "chat_template": "{% with x = 1 %}{{ x }}{% endwith %}",
                })),
                false,
            ),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), "invalid_load_settings");
    let message = refused.object()["message"].as_str().unwrap().to_owned();
    assert!(
        message.starts_with(
            "`n_ubatch` must be a whole number from 1 to 65536; Chat template can't be used: Line 1: 'with' can't be used"
        ),
        "{message}"
    );
    assert_eq!(batch(&models), Some(64));
    assert_eq!(
        models.state("m").map(|(state, _)| state),
        Some(State::Unloaded)
    );
}

#[tokio::test]
async fn s10_6_a_failed_call_puts_the_earlier_settings_back() {
    let models = Models::new(["m".to_owned()], 0);
    let loads = loads(&models);
    loads.program_found(Err("no llama-server was found".to_owned()));
    let earlier = models.called(
        "m",
        GpuLayers::Layers(2),
        Some(Given {
            n_batch: Some(512),
            ..Given::default()
        }),
    );
    earlier.end(true);
    let failed = loads
        .load_calling(
            "m",
            (false, Whose::Nobody),
            (call(&json!({ "model": "m", "n_batch": 8 })), false),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.code(), "model_load_failed");
    assert_eq!(batch(&models), Some(512));
    assert_eq!(
        models.in_effect("m", LocalModel::default()).gpu_layers,
        GpuLayers::Layers(2)
    );
}

/// Waits until `m`'s next load would use the batch `size`.
async fn until_batch(models: &Models, size: u32) {
    for _ in 0..500 {
        if batch(models) == Some(size) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("never batch {size}");
}

#[tokio::test]
async fn s10_9_s10_4_an_unload_ends_calls_that_are_only_waiting() {
    let models = Models::new(["m".to_owned()], 0);
    let loads = loads(&models);
    // Start-up has not found the program yet: no load runs; the first
    // call waits for it, the second behind the first.
    let calling = |batch: u32| {
        let loads = Arc::clone(&loads);
        tokio::spawn(async move {
            loads
                .load_calling(
                    "m",
                    (false, Whose::Nobody),
                    (call(&json!({ "model": "m", "n_batch": batch })), false),
                )
                .await
        })
    };
    let first = calling(128);
    until_batch(&models, 128).await;
    let second = calling(256);
    until_batch(&models, 256).await;
    assert_eq!(
        loads.unload("m", false).await.unwrap(),
        ("m".to_owned(), false)
    );
    let second = second.await.unwrap().unwrap_err();
    assert_eq!(second.code(), "load_cancelled");
    loads.program_found(Ok(PathBuf::from("C:/missing/llama-server.exe")));
    let first = first.await.unwrap().unwrap_err();
    assert_eq!(first.code(), "load_cancelled");
    assert_eq!(
        first.object()["message"],
        "model \"m\": loading was cancelled"
    );
    // Nothing loaded; both calls' settings dropped.
    assert_eq!(
        models.state("m").map(|(state, _)| state),
        Some(State::Unloaded)
    );
    assert_eq!(batch(&models), Some(64));
}

#[tokio::test]
async fn s10_7_s10_6_a_call_that_would_restart_a_model_answering_is_refused_and_keeps_nothing() {
    use crate::llama::models::{Fields, FileFacts, Listing, Upstream};
    let models = Models::new(["m".to_owned()], 0);
    let loads = loads(&models);
    loads.program_found(Ok(PathBuf::from("llama-server")));
    let entry = LocalModel {
        name: "m".to_owned(),
        source: "C:/missing/m.gguf".to_owned(),
        n_batch: Some(64),
        ..LocalModel::default()
    };
    models.launched("m", &entry);
    let listing = Listing {
        context: Some(4096),
        thinking: crate::llama::template_check::Thinking::Never,
        own_limit: None,
        fields: Fields::of(&entry, false),
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("m", listing, upstream));
    let answering = models.request("m");
    // Its start would differ: refused, nothing stopped or kept.
    let refused = loads
        .load_calling(
            "m",
            (false, Whose::Nobody),
            (call(&json!({ "model": "m", "n_batch": 128 })), false),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(refused.code(), "model_busy");
    assert_eq!(batch(&models), Some(64));
    assert_eq!(
        models.state("m").map(|(state, _)| state),
        Some(State::Ready)
    );
    // The same start: answered at once, even while it answers.
    let same = loads
        .load_calling(
            "m",
            (false, Whose::Nobody),
            (call(&json!({ "model": "m" })), false),
        )
        .await
        .unwrap();
    assert_eq!(same.name, "m");
    drop(answering);
}
