//! Downloads and loads of the same repo (S-18.21), a load's own row in the
//! download list (S-18.16), and a downloaded model loaded while the Gateway
//! runs, in the model list and the progress stream (S-10.4, C-7.4), with
//! 32,768 tokens of context or its own smaller limit and a note (C-5.3,
//! S-11.4).

use std::time::{Duration, Instant};

use gateway_conformance::events::EventStream;
use gateway_conformance::http::{post, request, send_post};
use gateway_fakes::hf::{self, FileOptions, HfConfig};
use gateway_fakes::llama::{self, Control, Start};
use serde_json::{Value, json};

use super::tests::{
    FILE, MODEL, REPO, finish, hf_root, library_row, refusal, rows, setup, start, wait_for,
};

/// A GGUF header (version 3) with an architecture and its context.
fn gguf(architecture: &str, context: u32) -> Vec<u8> {
    let mut kv = Vec::new();
    let mut key = |name: &str, kind: u32, value: &[u8]| {
        kv.extend(u64::try_from(name.len()).unwrap().to_le_bytes());
        kv.extend(name.as_bytes());
        kv.extend(kind.to_le_bytes());
        kv.extend(value);
    };
    let mut text = u64::try_from(architecture.len())
        .unwrap()
        .to_le_bytes()
        .to_vec();
    text.extend(architecture.as_bytes());
    key("general.architecture", 8, &text);
    key(
        &format!("{architecture}.context_length"),
        4,
        &context.to_le_bytes(),
    );
    let mut out = b"GGUF".to_vec();
    out.extend(3u32.to_le_bytes());
    out.extend(0u64.to_le_bytes());
    out.extend(2u64.to_le_bytes());
    out.extend(kv);
    out
}

#[test]
fn c5_3_s11_4_s12_37_a_download_loads_with_32768_tokens_or_its_own_smaller_limit_and_a_note() {
    // Old bug https://github.com/cppalliance/runvil/issues/171: a small
    // model that supports 32K was started with 4,096 tokens, so Workshop
    // refused it.
    let setup = setup(
        "c5_3_a_download_loads_with_32768_tokens",
        1_000,
        &HfConfig::default(),
        "",
    );
    let root = hf_root(&setup.home);
    let big = "acme/Big-GGUF:Q8_0";
    let small = "acme/Small-GGUF:Q8_0";
    // A header that cannot be read loads with 32,768 too, not the model
    // server's own size.
    let junk = "acme/Junk-GGUF:Q8_0";
    hf::add_file(
        &root,
        "acme/Big-GGUF",
        "Big-Q8_0.gguf",
        &gguf("qwen3", 131_072),
    )
    .unwrap();
    hf::add_file(
        &root,
        "acme/Small-GGUF",
        "Small-Q8_0.gguf",
        &gguf("qwen3", 8192),
    )
    .unwrap();
    hf::add_file(&root, "acme/Junk-GGUF", "Junk-Q8_0.gguf", b"not a header").unwrap();
    let found = &setup.found;
    let key = found.bearer();
    for (id, source) in [(1, big), (2, small), (3, junk)] {
        let answer = start(found, &[&key], &json!({"source": source}));
        assert_eq!(answer.status, 202, "{}", answer.text());
        let done = wait_for(found, id, |row| row["status"] != json!("running"));
        assert_eq!(done["status"], "done", "{done}");
    }
    let note = "This model's own limit is 8,192 tokens, below the 32,768 that Workshop's chat \
                needs, so Workshop's chat may not accept it.";
    for (name, context, warning) in [
        (big, 32_768, Value::Null),
        (small, 8192, json!(note)),
        (junk, 32_768, Value::Null),
    ] {
        let body = json!({"model": name}).to_string();
        let answer = post(found.port, "/admin/load-model", &[&key], &body).unwrap();
        assert_eq!(answer.status, 200, "{}", answer.text());
        let loaded = answer.json().unwrap();
        assert_eq!(loaded["context"], context, "{loaded}");
        assert_eq!(loaded["memory_warning"], warning, "{loaded}");
        // Workshop's chat reads `context` in the model list (C-5.3).
        let list = request(found.port, "GET", "/v1/models", &[&key]).unwrap();
        let list = list.json().unwrap();
        let entry = list["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == json!(name))
            .unwrap()
            .clone();
        assert_eq!(entry["context"], context, "{entry}");
        // The Local page's row carries the same note while loaded (S-9.7).
        let row = library_row(found, name).unwrap();
        assert_eq!(row["memory_warning"], warning, "{row}");
    }
    // The model servers were started with that context.
    let state = setup.home.root().join("llama-state");
    let sizes: Vec<Option<u32>> = llama::runs(&state)
        .unwrap()
        .into_iter()
        .filter(|run| run.start.is_some())
        .map(|run| run.args.ctx_size)
        .collect();
    assert_eq!(sizes, [Some(32_768), Some(8192), Some(32_768)]);
    finish(setup);
}

/// A `[[local_model]]` named `mine` whose source is [`MODEL`].
const MINE: &str =
    "[[local_model]]\nname = \"mine\"\nsource = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\ncontext = 4096\n";

/// Waits until `rows` satisfy `done`; the rows then.
fn wait_rows(
    found: &gateway_conformance::discovery::Discovery,
    done: impl Fn(&[Value]) -> bool,
) -> Vec<Value> {
    let started = Instant::now();
    loop {
        let listed = rows(found);
        if done(&listed) {
            return listed;
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{listed:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Reads `/admin/progress` until a `data:` block satisfies `done`; its JSON.
fn wait_progress(events: &mut EventStream, done: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no such progress"
        );
        let block = events
            .next_block(Duration::from_secs(30))
            .unwrap()
            .expect("the progress stream ended");
        if let Some(text) = block.strip_prefix("data: ") {
            let event: Value = serde_json::from_str(text).unwrap();
            if done(&event) {
                return event;
            }
        }
    }
}

#[test]
fn s10_4_c7_4_s10_23_s9_1_a_downloaded_model_once_loaded_is_listed_and_shown_at_once() {
    // Old bug https://github.com/cppalliance/runvil-workshop/issues/17
    // (ISSUES-SURVEY.md): a model downloaded
    // through the Gateway and running did not appear in Workshop's model
    // menu without a restart.
    let setup = setup(
        "s10_4_a_downloaded_model_once_loaded",
        50_000,
        &HfConfig::default(),
        "",
    );
    let found = &setup.found;
    let key = found.bearer();
    let answer = start(found, &[&key], &json!({"source": MODEL}));
    assert_eq!(answer.status, 202, "{}", answer.text());
    let done = wait_for(found, 1, |row| row["status"] != json!("running"));
    assert_eq!(done["status"], "done", "{done}");
    // The model server's load is held until the test lets it go.
    let state = setup.home.root().join("llama-state");
    let held = Start {
        load_until_released: true,
        ..Start::default()
    };
    llama::write_control(&state, &Control::every_start(held)).unwrap();
    let mut events = EventStream::open(found.port, "/admin/progress", &[&key]).unwrap();
    assert_eq!(events.head().status, 200);
    wait_progress(&mut events, |_| true);
    // Two loads of it at once share one load (S-10.4).
    let body = json!({"model": MODEL}).to_string();
    let mut first = send_post(found.port, "/admin/load-model", &[&key], &body).unwrap();
    let mut second = send_post(found.port, "/admin/load-model", &[&key], &body).unwrap();
    let busy = wait_progress(&mut events, |event| event["busy"] == json!(true));
    let text = busy["text"].as_str().unwrap();
    assert!(text.starts_with("Starting "), "{busy}");
    let models = |found: &gateway_conformance::discovery::Discovery| -> Vec<String> {
        let answer = request(found.port, "GET", "/v1/models", &[&found.bearer()]).unwrap();
        answer.json().unwrap()["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(models(found).is_empty());
    llama::release_load(&state).unwrap();
    for connection in [&mut first, &mut second] {
        let answer = connection.read_response().unwrap();
        assert_eq!(answer.status, 200, "{}", answer.text());
        let loaded = answer.json().unwrap();
        assert_eq!(loaded["status"], "loaded", "{loaded}");
        assert_eq!(loaded["model"], MODEL, "{loaded}");
        // Listed as soon as the load answers, without a restart, and its
        // repo's plain name after it (S-9.22).
        assert_eq!(models(found), [MODEL, REPO], "{loaded}");
    }
    let started: Vec<_> = llama::runs(&state)
        .unwrap()
        .into_iter()
        .filter(|run| run.start.is_some())
        .collect();
    assert_eq!(started.len(), 1, "{started:?}");
    let status = request(found.port, "GET", "/admin/status", &[&key]).unwrap();
    assert_eq!(status.json().unwrap()["models"], json!([MODEL]));
    // The progress stream says the load has ended (S-10.23).
    wait_progress(&mut events, |event| {
        *event == json!({"busy": false, "text": ""})
    });
    drop(events);
    finish(setup);
}

#[test]
fn s18_21_s18_16_a_download_and_a_load_of_one_repo_never_run_together() {
    let mut config = HfConfig::default();
    for (file, rate) in [(FILE, 40_000), ("Qwen3-4B-Q8_0.gguf", 100)] {
        config.files.insert(
            format!("{REPO}/{file}"),
            FileOptions {
                bytes_per_second: Some(rate),
                ..FileOptions::default()
            },
        );
    }
    let setup = setup("s18_21_downloads_and_loads", 400_000, &config, MINE);
    let found = &setup.found;
    let key = found.bearer();
    // A load fetching its files has its own row (S-18.16).
    let mut loading = send_post(
        found.port,
        "/admin/load-model",
        &[&key],
        "{\"model\": \"mine\"}",
    )
    .unwrap();
    let listed = wait_rows(found, |rows| {
        rows.iter()
            .any(|row| row["started_by"] == "load" && row["bytes_done"].as_u64().unwrap_or(0) > 0)
    });
    let load = &listed[0];
    assert_eq!(load["id"], Value::Null);
    assert_eq!(load["source"], MODEL);
    assert_eq!(load["status"], "running");
    assert_eq!(load["model"], "mine");
    assert_eq!(load["error"], Value::Null);
    assert!(load["bytes_total"].as_u64().unwrap() >= 400_000, "{load}");
    // While it loads, no download of its repo, any version (S-18.21).
    let answer = start(
        found,
        &[&key],
        &json!({"source": "qwen/qwen3-4b-gguf:Q8_0"}),
    );
    assert_eq!(
        refusal(&answer),
        (
            409,
            "model_load_in_progress".to_owned(),
            "A model load for 'qwen/qwen3-4b-gguf' is in progress and may be downloading it. Wait for the load to finish (or cancel it), then start the download.".to_owned()
        )
    );
    // An unload cancels the load; its row goes.
    let answer = post(
        found.port,
        "/admin/unload-model",
        &[&key],
        "{\"model\": \"mine\"}",
    )
    .unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(loading.read_response().unwrap().status, 503);
    wait_rows(found, <[Value]>::is_empty);
    // While a job writes another version of the repo, a load of a version
    // not on the computer fails before fetching anything.
    let answer = start(
        found,
        &[&key],
        &json!({"source": "Qwen/Qwen3-4B-GGUF:Q8_0"}),
    );
    assert_eq!(answer.status, 202, "{}", answer.text());
    wait_for(found, 1, |row| row["bytes_done"].as_u64().unwrap() > 0);
    let answer = post(
        found.port,
        "/admin/load-model",
        &[&key],
        "{\"model\": \"mine\"}",
    )
    .unwrap();
    assert_eq!(
        refusal(&answer),
        (
            502,
            "model_load_failed".to_owned(),
            "model \"mine\": 'Qwen/Qwen3-4B-GGUF' is currently being downloaded by the download manager".to_owned()
        )
    );
    // Only the job's row: the refused load fetched nothing.
    let listed = rows(found);
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["id"], 1);
    finish(setup);
}

#[test]
fn s8_2_s10_2_s18_2_a_streamed_request_whose_load_downloads_is_not_turned_into_a_stream() {
    // A slow download: an early stream would send its head and keep-alives
    // at once, as the plain path sends nothing until the load ends.
    let mut config = HfConfig::default();
    config.files.insert(
        format!("{REPO}/{FILE}"),
        FileOptions {
            bytes_per_second: Some(30_000),
            ..FileOptions::default()
        },
    );
    let extra =
        format!("{MINE}\n[local]\nload_on_request = true\n\n[timeouts]\nkeepalive_seconds = 1\n");
    let setup = setup("s8_2_a_download_is_not_streamed", 120_000, &config, &extra);
    let found = &setup.found;
    let body = json!({"model": "mine", "stream": true,
        "messages": [{"role": "user", "content": "hi"}]});
    let started = Instant::now();
    let mut stream = EventStream::post(
        found.port,
        "/v1/chat/completions",
        &[&found.bearer()],
        &body.to_string(),
    )
    .unwrap();
    // The head came only once the load had ended, and no keep-alive came.
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(stream.head().status, 200);
    let first = stream.next_block(Duration::from_secs(10)).unwrap().unwrap();
    assert!(first.starts_with("data: {"), "{first}");
    finish(setup);
}
