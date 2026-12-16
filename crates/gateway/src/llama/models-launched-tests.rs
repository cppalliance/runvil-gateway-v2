use super::Fields;
use super::Listing;
use super::Models;
use super::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::LocalModel;
fn entry(context: u32) -> LocalModel {
    LocalModel {
        name: "m".to_owned(),
        source: "C:/models/m.gguf".to_owned(),
        context: Some(context),
        ..LocalModel::default()
    }
}

fn ready(models: &Models, launched: &LocalModel) {
    models.launched("m", launched);
    let listing = Listing {
        context: launched.context,
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::of(launched, false),
        file: super::FileFacts::default(),
    };
    let upstream = Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("m", listing, upstream));
}

#[test]
fn s10_7_reload_required_follows_the_settings_in_effect() {
    let models = Models::new(["m".to_owned()], 0);
    let started = entry(8192);
    // Not running: never.
    assert!(!models.reload_required("m", Some(&entry(4096))));
    ready(&models, &started);
    assert!(!models.reload_required("m", Some(&started)));
    // An apply changed its context: it keeps running, and shows it.
    assert!(models.reload_required("m", Some(&entry(4096))));
    // A list field that changes at apply is not a load setting.
    let warmer = LocalModel {
        default_temperature: Some(0.2),
        ..started.clone()
    };
    assert!(!models.reload_required("m", Some(&warmer)));
    // No entry now (removed, unloaded at once): no flag.
    assert!(!models.reload_required("m", None));
    // Loaded again with the new settings: the flag clears.
    ready(&models, &entry(4096));
    assert!(!models.reload_required("m", Some(&entry(4096))));
}

#[test]
fn s2_9_s9_2_a_default_temperature_changes_the_list_at_once() {
    let models = Models::new(["m".to_owned()], 0);
    ready(&models, &entry(8192));
    let warmer = LocalModel {
        default_temperature: Some(0.2),
        ..entry(8192)
    };
    models.refresh_listing("m", &warmer);
    let list: serde_json::Value = serde_json::from_slice(&models.list_body()).unwrap();
    assert_eq!(list["data"][0]["default_temperature"], 0.2);
}

#[test]
fn s10_7_a_new_model_file_needs_a_reload_and_a_new_pin_does_not() {
    let models = Models::new(["m".to_owned()], 0);
    let started = entry(8192);
    ready(&models, &started);
    let moved = LocalModel {
        source: "C:/models/other.gguf".to_owned(),
        ..started.clone()
    };
    assert!(models.reload_required("m", Some(&moved)));
    let pinned = LocalModel {
        sha256: Some("ab".repeat(32)),
        ..started.clone()
    };
    assert!(!models.reload_required("m", Some(&pinned)));
}

#[test]
fn s2_9_s9_2_an_apply_keeps_what_the_file_said() {
    let models = Models::new(["m".to_owned()], 0);
    let started = entry(8192);
    models.launched("m", &started);
    let file = super::FileFacts {
        embedding: true,
        quant: Some("F16".to_owned()),
        native_context: Some(2048),
    };
    let listing = Listing {
        context: started.context,
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::of(&started, file.embedding),
        file,
    };
    let upstream = Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("m", listing, upstream));
    let described = LocalModel {
        description: Some("vectors".to_owned()),
        ..started
    };
    models.refresh_listing("m", &described);
    let list: serde_json::Value = serde_json::from_slice(&models.list_body()).unwrap();
    assert_eq!(list["data"][0]["kind"], "embedding");
    assert_eq!(list["data"][0]["description"], "vectors");
    assert_eq!(list["data"][0]["quant"], "F16");
    assert_eq!(list["data"][0]["native_context"], 2048);
}

#[test]
fn s21_21_serving_lists_ready_models_with_their_context_and_slots() {
    let models = Models::new(["m".to_owned(), "other".to_owned()], 0);
    assert!(models.serving().is_empty());
    let mut started = entry(8192);
    started.parallel = Some(3);
    ready(&models, &started);
    models.loading("other");
    assert_eq!(models.serving(), vec![("m".to_owned(), Some(8192), 3)]);
    // Without `parallel`, one slot until S-8.11's reported count (decision of 17.5).
    ready(&models, &entry(4096));
    assert_eq!(models.serving(), vec![("m".to_owned(), Some(4096), 1)]);
}

#[test]
fn s11_23_a_changed_env_or_extra_args_counts_in_the_compared_load_settings() {
    let models = Models::new(["m".to_owned()], 0);
    let started = entry(8192);
    ready(&models, &started);
    let with_env: LocalModel = toml::from_str(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\ncontext = 8192\nenv = { RGW_A = \"1\" }\n",
    )
    .unwrap();
    assert!(models.reload_required("m", Some(&with_env)));
    let with_args = LocalModel {
        extra_args: vec!["--threads".to_owned(), "3".to_owned()],
        ..started.clone()
    };
    assert!(models.reload_required("m", Some(&with_args)));
}

#[test]
fn s11_18_s11_19_s10_7_a_changed_chat_template_shows_reload_required() {
    use crate::settings::Written;
    let models = Models::new(["m".to_owned()], 0);
    let with = |template: Option<&str>, file: Option<&str>| LocalModel {
        chat_template: template.map(|text| Written::Text(text.to_owned())),
        chat_template_file: file.map(|text| Written::Text(text.to_owned())),
        ..entry(8192)
    };
    ready(&models, &with(Some("{{ a }}"), None));
    assert!(!models.reload_required("m", Some(&with(Some("{{ a }}"), None))));
    assert!(models.reload_required("m", Some(&with(Some("{{ b }}"), None))));
    assert!(models.reload_required("m", Some(&with(None, None))));
    // Blank is not set: no change from none.
    ready(&models, &with(None, None));
    assert!(!models.reload_required("m", Some(&with(Some("  "), None))));
    assert!(models.reload_required("m", Some(&with(None, Some("t.jinja")))));
}

#[test]
fn s11_3_s10_7_settings_that_start_the_model_server_the_same_way_are_the_same() {
    use crate::settings::{GpuLayers, Written};
    let models = Models::new(["m".to_owned()], 0);
    let started = entry(8192);
    ready(&models, &started);
    // -1 gives the same options as "auto" today (S-10.29).
    let llama_cpp = LocalModel {
        gpu_layers: GpuLayers::LlamaCpp,
        ..started.clone()
    };
    assert!(!models.reload_required("m", Some(&llama_cpp)));
    // A memory format the model server is not given passes nothing (S-11.2).
    let unknown = LocalModel {
        cache_type_k: Some(Written::Text("nonsense".to_owned())),
        ..started.clone()
    };
    assert!(!models.reload_required("m", Some(&unknown)));
    // A `chat_template` takes the place of `chat_template_file` (S-11.18).
    let template = |file: Option<&str>| LocalModel {
        chat_template: Some(Written::Text("{{ a }}".to_owned())),
        chat_template_file: file.map(|file| Written::Text(file.to_owned())),
        ..started.clone()
    };
    ready(&models, &template(None));
    assert!(!models.reload_required("m", Some(&template(Some("t.jinja")))));
    // Layers chosen by hand give other options.
    let by_hand = LocalModel {
        gpu_layers: GpuLayers::Layers(3),
        ..template(None)
    };
    assert!(models.reload_required("m", Some(&by_hand)));
}

#[test]
#[cfg(windows)]
fn s1_20_s1_24_the_stop_sequence_waits_for_a_model_server_start_under_way() {
    use std::path::Path;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use crate::llama::models::{Models, State};
    use crate::llama::scratch::Scratch;
    use crate::progress::Progress;
    use gateway_llama::test_support::StopGate as Gate;
    use gateway_llama::{
        ChildrenRecord as Record, LaunchSpec, LoadLimits as Limits, LoadOptions, Ports, STOPPING,
        start_server as start,
    };

    let scratch = Scratch::new("server-start-under-way");
    let file = scratch.join("m.gguf");
    std::fs::write(&file, b"GGUF").unwrap();
    let record = Record::in_folder(&scratch.join("run"));
    let models = Models::new(["m".to_owned()], 0);
    models.try_begin("m", State::Loading);
    let gate = Arc::new(Gate::default());
    models.hold_starts(Arc::clone(&gate));
    let loading = std::thread::spawn({
        let (models, record, logs) = (models.clone(), record.clone(), scratch.join("logs"));
        move || {
            let (ports, progress, options, secrets) = (
                Ports::default(),
                Progress::new(),
                LoadOptions::default(),
                gateway_platform::Secrets::default(),
            );
            let task = progress.begin("Starting m");
            let launch = LaunchSpec::new(
                Path::new("ping"),
                "m",
                &file,
                &options,
                None,
                &logs,
                &secrets,
                &ports,
                Limits {
                    stall: Duration::from_secs(30),
                    max: Duration::from_secs(30),
                },
                0,
                &task,
                &record,
            );
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(start(&launch, &models))
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
    });
    let recorded_children = || -> usize {
        let text = std::fs::read_to_string(scratch.join("run").join("gateway.children.json"))
            .unwrap_or_else(|_| "[]".to_owned());
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value.as_array().map_or_else(
            || value["model_servers"].as_array().unwrap().len(),
            std::vec::Vec::len,
        )
    };
    gate.wait_reached();
    assert_eq!(recorded_children(), 1);
    let (sender, returned) = mpsc::channel();
    let stopping = std::thread::spawn({
        let models = models.clone();
        move || {
            models.stop_all();
            let _ = sender.send(());
        }
    });
    assert!(
        returned.recv_timeout(Duration::from_millis(500)).is_err(),
        "the stop sequence returned while a model server start was under way"
    );
    gate.release();
    returned.recv_timeout(Duration::from_secs(10)).unwrap();
    stopping.join().unwrap();
    assert_eq!(recorded_children(), 0);
    assert_eq!(loading.join().unwrap(), Err(STOPPING.to_owned()));
}
