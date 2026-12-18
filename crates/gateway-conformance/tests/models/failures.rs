//! Model servers that fail, hang or die, and stopping them (S-1.3, S-1.7,
//! S-1.10, S-1.11, S-1.18, S-1.20, S-1.22, S-1.24).

use std::fs;
use std::time::Duration;

use gateway_conformance::GatewayCommand;
use gateway_conformance::discovery::log_path;
use gateway_conformance::http::post_shutdown;
use gateway_fakes::llama::{self, Control, Start};
use serde_json::json;

use super::tests::{
    finish, get, launch, listening, model_file, runs, setup, wait_for_list, wait_for_log,
    wait_for_runs, wait_until, wait_until_closed,
};

/// An exit status as the platform displays it in log messages.
fn exit_phrase(code: u8) -> String {
    if cfg!(windows) {
        format!("exit code: {code}")
    } else {
        format!("exit status: {code}")
    }
}

#[test]
fn s1_3_s1_10_a_server_that_exits_during_load_fails_with_its_last_output_and_the_next_model_loads()
{
    let control = Control {
        starts: vec![
            Start {
                crash_at_start: Some(4),
                ..Start::default()
            },
            Start::default(),
        ],
        ..Control::default()
    };
    let setup = setup(
        "a_server_that_exits_during_load",
        &control,
        &[("first", ""), ("second", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["second"]);
    let expected = format!(
        "model \"first\": llama-server exited during load ({}). Last output:",
        exit_phrase(4)
    );
    let log = wait_for_log(&setup.home, &expected);
    assert!(
        log.contains("fake-llama-server: crashing at start, as told"),
        "{log}"
    );
    assert!(
        log.lines()
            .any(|line| line.contains(" ERROR ") && line.contains("model \"first\"")),
        "{log}"
    );
    let status = get(&found, "/admin/status");
    assert_eq!(status["models"], json!(["second"]));
    assert_eq!(status["loading_models"], json!([]));
    finish(setup, gateway);
}

#[test]
fn s1_7_a_missing_model_file_starts_no_model_server() {
    let setup = setup(
        "a_missing_model_file",
        &Control::default(),
        &[("gone", "")],
        "",
    );
    let file = model_file(&setup.home, "gone");
    fs::remove_file(&file).unwrap();
    let (gateway, found) = launch(&setup);
    wait_for_log(
        &setup.home,
        &format!(
            "model \"gone\": file not found: {}",
            file.display().to_string().replace('\\', "/")
        ),
    );
    assert!(runs(&setup).is_empty());
    let status = get(&found, "/admin/status");
    assert_eq!(status["loading_models"], json!([]));
    assert_eq!(status["progress"], json!({"busy": false, "text": ""}));
    finish(setup, gateway);
}

#[test]
fn s1_11_s1_20_a_load_without_progress_fails_after_the_stall_limit_and_a_slow_one_after_the_whole_limit()
 {
    let control = Control {
        starts: vec![
            Start {
                never_ready: true,
                quiet_load: true,
                ..Start::default()
            },
            Start {
                never_ready: true,
                ..Start::default()
            },
        ],
        ..Control::default()
    };
    let setup = setup(
        "a_load_without_progress",
        &control,
        &[("stalled", ""), ("slow", "")],
        "[timeouts]\nload_stall_seconds = 1\nload_max_seconds = 3\n",
    );
    let (gateway, found) = launch(&setup);
    wait_for_log(
        &setup.home,
        "model \"stalled\": llama-server showed no sign of loading progress for 1 s. Last output:",
    );
    let log = wait_for_log(
        &setup.home,
        "model \"slow\": llama-server was not ready after 3 s. Last output:",
    );
    assert!(log.contains("load_tensors: loading model tensors"), "{log}");
    assert!(
        log.contains("llama-server stopped for model \"stalled\""),
        "{log}"
    );
    // Both half-started model servers were stopped.
    for run in wait_for_runs(&setup, 2) {
        wait_until_closed(run.args.port.unwrap(), Duration::from_secs(5));
    }
    assert_eq!(get(&found, "/v1/models")["data"], json!([]));
    finish(setup, gateway);
}

#[test]
fn s1_11_a_load_limit_of_zero_stops_start_up() {
    let setup = setup(
        "a_load_limit_of_zero",
        &Control::default(),
        &[],
        "[timeouts]\nload_stall_seconds = 0\n",
    );
    let finished = GatewayCommand::new(&setup.home)
        .env("RUNVIL_LLAMA_SERVER", &setup.program)
        .run(Duration::from_secs(30))
        .unwrap();
    assert!(!finished.status.success());
    let log = fs::read_to_string(log_path(&setup.home)).unwrap();
    assert!(
        log.contains("timeouts.load_stall_seconds must be at least 1"),
        "{log}"
    );
    setup.home.remove().unwrap();
}

#[test]
fn s1_18_a_model_whose_server_dies_while_ready_is_no_longer_listed() {
    let control = Control::every_start(Start {
        exit_after_ready_ms: Some(1500),
        ..Start::default()
    });
    let setup = setup("a_server_that_dies_while_ready", &control, &[("m", "")], "");
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["m"]);
    wait_for_list(&found, &[]);
    let expected = format!(
        "model \"m\": llama-server exited unexpectedly ({}). Last output:",
        exit_phrase(3)
    );
    wait_for_log(&setup.home, &expected);
    let status = get(&found, "/admin/status");
    assert_eq!(status["models"], json!([]));
    assert_eq!(status["loading_models"], json!([]));
    finish(setup, gateway);
}

#[test]
fn s1_22_model_servers_end_when_the_gateway_is_killed() {
    let setup = setup(
        "model_servers_end_with_the_gateway",
        &Control::default(),
        &[("m", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["m"]);
    let port = wait_for_runs(&setup, 1)[0].args.port.unwrap();
    assert!(listening(port));
    // A hard kill, by the Gateway's handle: no clean stop runs.
    gateway.kill().unwrap();
    wait_until_closed(port, Duration::from_secs(5));
    setup.home.remove().unwrap();
}

#[test]
fn s1_20_s1_24_a_clean_stop_stops_every_model_server_ones_still_loading_included() {
    let control = Control::every_start(Start {
        load_until_released: true,
        ..Start::default()
    });
    let setup = setup(
        "a_clean_stop_stops_model_servers",
        &control,
        &[("m", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    let port = wait_for_runs(&setup, 1)[0].args.port.unwrap();
    wait_until("the model loading", || {
        (get(&found, "/admin/status")["loading_models"] == json!(["m"])).then_some(())
    });
    let answer = post_shutdown(found.port, Some(&found.api_key)).unwrap();
    assert_eq!(answer.status, 202);
    let finished = gateway.wait(Duration::from_secs(30)).unwrap();
    assert!(finished.status.success());
    assert!(!listening(port));
    let log = fs::read_to_string(log_path(&setup.home)).unwrap();
    assert!(
        log.contains("llama-server stopped for model \"m\""),
        "{log}"
    );
    assert!(!log.contains(" ERROR "), "{log}");
    setup.home.remove().unwrap();
}

/// A profile naming a model twice, and two entries of one name, are
/// refused at start now (S-2.4, S-2.5; once the LATER.md item "loaded
/// once, with a warning").
#[test]
fn s2_4_s2_5_c12_5_a_model_named_twice_stops_the_start_with_the_reasons() {
    let setup = setup(
        "a_name_given_twice",
        &Control::default(),
        &[("dup", ""), ("dup", "")],
        "",
    );
    let finished = GatewayCommand::new(&setup.home)
        .env("RUNVIL_LLAMA_SERVER", &setup.program)
        .run(Duration::from_secs(30))
        .unwrap();
    assert!(!finished.status.success());
    let log = fs::read_to_string(log_path(&setup.home)).unwrap();
    assert!(log.contains("2 problem(s): "), "{log}");
    assert!(
        log.contains("model name \"dup\" is used more than once"),
        "{log}"
    );
    assert!(
        log.contains("profile \"default\" names \"dup\" more than once"),
        "{log}"
    );
    assert!(runs(&setup).is_empty());
    setup.home.remove().unwrap();
}

#[test]
fn s9_2_c5_2_a_model_whose_context_is_unknown_is_left_out_with_a_warning() {
    let control = Control::every_start(Start {
        context: 0,
        ..Start::default()
    });
    let setup = setup(
        "a_model_whose_context_is_unknown",
        &control,
        &[("m", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_log(
        &setup.home,
        "model \"m\": its context is unknown, so /v1/models does not list it",
    );
    assert_eq!(get(&found, "/v1/models")["data"], json!([]));
    assert_eq!(get(&found, "/admin/status")["models"], json!([]));
    finish(setup, gateway);
}

#[test]
fn s9_2_s6_21_props_that_cannot_be_read_are_asked_again_then_warned_about() {
    let control = Control::every_start(Start {
        props_error: true,
        ..Start::default()
    });
    let setup = setup(
        "props_that_cannot_be_read",
        &control,
        &[("m", "context = 2048\n")],
        "",
    );
    let (gateway, found) = launch(&setup);
    let list = wait_for_list(&found, &["m"]);
    assert_eq!(list["data"][0]["context"], 2048);
    assert_eq!(list["data"][0]["thinking"], "never");
    wait_for_log(
        &setup.home,
        "model \"m\": could not read llama-server's /props (",
    );
    let asked = llama::requests(&setup.state)
        .unwrap()
        .into_iter()
        .filter(|request| request.path() == "/props")
        .count();
    assert_eq!(asked, 3);
    finish(setup, gateway);
}

#[test]
fn s1_24_s1_18_a_clean_stop_of_a_ready_model_is_not_logged_as_a_crash() {
    let setup = setup(
        "a_clean_stop_of_a_ready_model",
        &Control::default(),
        &[("m", "")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["m"]);
    let answer = post_shutdown(found.port, Some(&found.api_key)).unwrap();
    assert_eq!(answer.status, 202);
    assert!(
        gateway
            .wait(Duration::from_secs(30))
            .unwrap()
            .status
            .success()
    );
    let log = fs::read_to_string(log_path(&setup.home)).unwrap();
    assert!(
        log.contains("llama-server stopped for model \"m\""),
        "{log}"
    );
    assert!(!log.contains("exited unexpectedly"), "{log}");
    setup.home.remove().unwrap();
}
