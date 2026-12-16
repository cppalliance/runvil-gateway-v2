//! More of the processor fallback from outside (S-13.37, S-13.39): the
//! time limits' message, a cancelled start on the card and a failed load.
//! Split from `fallback.rs`.
#![cfg(windows)]

use std::fs;
use std::thread;
use std::time::Duration;

use gateway_conformance::GatewayCommand;
use gateway_conformance::http::post;
use gateway_fakes::llama::{Control, Start};
use serde_json::json;

use super::fallback::{
    LIBRARIES, card_crash, copies, end, home_with, launch, load, loaded, on_processor, starts,
    unload, wait_until,
};
use super::job::settings_with_a_model;
use super::update::phase;

/// S-13.37's message for a start on the card ended by its limits, before
/// `Last output:`.
fn cut_off(why: &str) -> String {
    format!(
        "model \"tiny\": llama-server did not finish starting on the auto-selected Vulkan build ({why}). If this keeps happening, switch llama.cpp to the processor-only build (from the Settings page, or runvil-gateway --install-llama-cpp --backend cpu) to run models without the Vulkan driver. Last output:"
    )
}

#[test]
fn s13_37_s13_36_a_card_start_ended_by_its_limits_says_so() {
    // A start that hangs without a word: no loading progress for the 2 s
    // window. One that keeps printing: the total limit (3 × 2 s).
    for (quiet, why) in [
        (true, "no loading progress"),
        (false, "startup time limit reached"),
    ] {
        let control = Control::every_start(Start {
            never_ready: true,
            quiet_load: quiet,
            ..Start::default()
        });
        let home = home_with("s13_37_ended_by_its_limits", &LIBRARIES, &control);
        settings_with_a_model(&home, "\n[timeouts]\nload_stall_seconds = 2\n");
        let (gateway, found) = launch(&home, GatewayCommand::new(&home));
        let answer = load(&found, false);
        assert_eq!(answer.status, 502, "{}", answer.text());
        let body = answer.json().unwrap();
        let message = body["error"]["message"].as_str().unwrap_or_default();
        assert!(message.starts_with(&cut_off(why)), "{message}");
        // No replay: the reading is never suspect yet (decision 166).
        assert_eq!(starts(&home).len(), 1);
        assert!(copies(&home).is_empty());
        end(home, gateway);
    }
}

#[test]
fn s13_37_s10_9_a_cancelled_card_start_is_not_replayed() {
    let control = Control::every_start(Start {
        load_until_released: true,
        ..Start::default()
    });
    let home = home_with("s13_37_cancelled_card_start", &LIBRARIES, &control);
    let (gateway, found) = launch(&home, GatewayCommand::new(&home));
    let port = found.port;
    let bearer = found.bearer();
    let loading = thread::spawn(move || {
        let body = json!({"model": "tiny"}).to_string();
        post(port, "/admin/load-model", &[&bearer], &body).unwrap()
    });
    wait_until("the card start is loading", || {
        phase(&found) == "loading" && starts(&home).len() == 1
    });
    unload(&found);
    let answer = loading.join().unwrap();
    assert_eq!(answer.status, 503, "{}", answer.text());
    assert_eq!(answer.json().unwrap()["error"]["code"], "load_cancelled");
    thread::sleep(Duration::from_millis(500));
    assert_eq!(starts(&home).len(), 1);
    assert!(copies(&home).is_empty());
    end(home, gateway);
}

#[test]
fn s13_39_a_failed_load_forgets_it() {
    let control = Control::every_start(card_crash());
    let home = home_with("s13_39_a_failed_load_forgets", &LIBRARIES, &control);
    let (gateway, found) = launch(&home, GatewayCommand::new(&home));
    loaded(&load(&found, false));
    assert_eq!(starts(&home).len(), 2);
    // A reload whose model file has gone fails before any model server
    // starts.
    let gguf = home.root().join("gguf").join("tiny.gguf");
    fs::remove_file(&gguf).unwrap();
    let answer = load(&found, true);
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(starts(&home).len(), 2);
    // With the file back, the next load tries the card again.
    fs::write(&gguf, b"GGUF for the fake").unwrap();
    let body = loaded(&load(&found, false));
    assert_eq!(body["cpu_fallback"], "vulkan_startup_crash", "{body}");
    let runs = starts(&home);
    assert_eq!(runs.len(), 4, "{runs:?}");
    assert!(!on_processor(&runs[2]), "{runs:?}");
    assert!(on_processor(&runs[3]), "{runs:?}");
    end(home, gateway);
}

#[test]
fn s13_35_s11_7_s10_29_layers_a_load_route_call_sets_are_never_replayed_on_the_processor() {
    // The own automatic Vulkan build crashes hard on the card, but the
    // call sets `gpu_layers` (a count, or -1): the placement is not
    // automatic, so the failed start is not replayed (S-13.35). Every
    // call decides its own layers (S-11.7), so they are given in the call.
    for layers in [99, -1] {
        let control = Control::every_start(card_crash());
        let home = home_with("s13_35_gpu_layers_set", &LIBRARIES, &control);
        let (gateway, found) = launch(&home, GatewayCommand::new(&home));
        let body = json!({"model": "tiny", "gpu_layers": layers}).to_string();
        let answer = post(found.port, "/admin/load-model", &[&found.bearer()], &body).unwrap();
        assert_eq!(answer.status, 502, "{layers}: {}", answer.text());
        let runs = starts(&home);
        assert_eq!(runs.len(), 1, "{layers}: {runs:?}");
        assert!(!on_processor(&runs[0]), "{runs:?}");
        assert!(copies(&home).is_empty(), "{:?}", copies(&home));
        end(home, gateway);
    }
}

#[test]
fn s13_35_s11_6_s10_29_an_entrys_gpu_layers_are_never_replayed_at_start_up() {
    // The start-up profile's load uses the entry's `gpu_layers` (S-11.6,
    // S-11.7): set by hand, its failed start on the card is not replayed.
    for layers in ["99", "-1"] {
        let control = Control::every_start(card_crash());
        let home = home_with("s13_35_entry_gpu_layers", &LIBRARIES, &control);
        let settings = gateway_conformance::discovery::settings_path(&home);
        let text = fs::read_to_string(&settings).unwrap();
        // The `tiny` entry is the file's last table.
        fs::write(
            &settings,
            format!(
                "{text}gpu_layers = {layers}

[[profile]]
name = \"default\"
models = [\"tiny\"]
"
            ),
        )
        .unwrap();
        gateway_conformance::select_profile(&settings, "default").unwrap();
        let (gateway, found) = launch(&home, GatewayCommand::new(&home));
        wait_until("the start-up load failing", || phase(&found) == "failed");
        thread::sleep(Duration::from_millis(500));
        let runs = starts(&home);
        assert_eq!(runs.len(), 1, "{layers}: {runs:?}");
        assert!(!on_processor(&runs[0]), "{runs:?}");
        assert!(copies(&home).is_empty(), "{:?}", copies(&home));
        end(home, gateway);
    }
}

#[test]
fn s13_35_layers_in_extra_args_or_env_are_never_replayed_on_the_processor() {
    // The own automatic Vulkan build crashes hard on the card, but the
    // model's `extra_args` or `env` place it by hand: not replayed.
    for lines in [
        "extra_args = [\"-ngl\", \"5\"]\n",
        "extra_args = [\"--n_gpu_layers=5\"]\n",
        "env = { LLAMA_ARG_N_GPU_LAYERS = \"5\" }\n",
    ] {
        let control = Control::every_start(card_crash());
        let home = home_with("s13_35_placed_by_extra_args", &LIBRARIES, &control);
        let settings = gateway_conformance::discovery::settings_path(&home);
        let text = fs::read_to_string(&settings).unwrap();
        // The `tiny` entry is the file's last table.
        fs::write(&settings, format!("{text}{lines}")).unwrap();
        let (gateway, found) = launch(&home, GatewayCommand::new(&home));
        let answer = load(&found, false);
        assert_eq!(answer.status, 502, "{lines}: {}", answer.text());
        let runs = starts(&home);
        assert_eq!(runs.len(), 1, "{lines}: {runs:?}");
        assert!(!on_processor(&runs[0]), "{runs:?}");
        assert!(copies(&home).is_empty(), "{:?}", copies(&home));
        end(home, gateway);
    }
}
