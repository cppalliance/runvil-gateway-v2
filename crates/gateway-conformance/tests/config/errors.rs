//! Part 37a-b: structured errors (E-1.5). Seen from outside: a refused
//! settings write lists every problem in `error.errors`, each with a JSON
//! Pointer into the body as sent (or `""` for the request as a whole), its
//! own message and a hint or null, beside the contract's `message`, `type`
//! and `code` (C-11.1), which keep their meaning.

use std::fs;

use gateway_conformance::GatewayCommand;
use gateway_conformance::discovery::start_live;
use gateway_conformance::http::{RawResponse, request};
use serde_json::{Value, json};

use super::staging::{config, dirty, file, finish, home_with, revised, send, stage, start};

/// `answer`'s `error` object, which keeps the contract's fields (C-11.1).
fn envelope(answer: &RawResponse) -> Value {
    let error = answer.json().unwrap()["error"].clone();
    for field in ["message", "type", "code"] {
        assert!(error[field].is_string(), "{field}: {error}");
    }
    error
}

/// The `(pointer, message, hint)` of each problem `error` lists.
fn listed(error: &Value) -> Vec<(String, String, Value)> {
    error["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no list: {error}"))
        .iter()
        .map(|item| {
            assert_eq!(item.as_object().unwrap().len(), 3, "{item}");
            (
                item["pointer"].as_str().unwrap().to_owned(),
                item["message"].as_str().unwrap().to_owned(),
                item["hint"].clone(),
            )
        })
        .collect()
}

/// The pointer and hint of the problem whose message starts with `start`.
fn find(found: &[(String, String, Value)], start: &str) -> (String, Value) {
    let (pointer, _, hint) = found
        .iter()
        .find(|(_, message, _)| message.starts_with(start))
        .unwrap_or_else(|| panic!("no {start:?} in {found:?}"));
    (pointer.clone(), hint.clone())
}

#[test]
fn e1_5_a_422_lists_every_problem_with_a_pointer_into_the_body() {
    let (home, gateway, found) = start("e1_5_a_422_lists_every_problem", &file(""));
    let mut edited = config(&found);
    edited["timeouts"] = json!({"load_stall_seconds": 0});
    edited["local"]["not_a_setting"] = json!(1);
    edited["local_model"] = json!([
        {"name": "a", "source": "C:/models/a.gguf"},
        {"name": "b", "source": "C:/models/b.gguf", "context": 0}
    ]);
    edited["endpoint"] = json!([
        {"id": "e", "protocol": "openai", "base_url": "https://e.example/v1", "api_key": "***"}
    ]);
    let answer = stage(&found, &edited);
    assert_eq!(answer.status, 422, "{}", answer.text());
    let error = envelope(&answer);
    assert_eq!(error["code"], "config_write_rejected");
    let problems = listed(&error);
    // `error.message` stays S-2.4's joined message of the same problems.
    let joined: Vec<&str> = problems
        .iter()
        .map(|(_, message, _)| message.as_str())
        .collect();
    let message = error["message"].as_str().unwrap();
    assert!(message.starts_with("in config file "), "{message}");
    assert!(message.ends_with(&joined.join("; ")), "{message}");
    for (start, pointer) in [
        (
            "timeouts.load_stall_seconds",
            "/config/timeouts/load_stall_seconds",
        ),
        (
            "unknown setting local.not_a_setting",
            "/config/local/not_a_setting",
        ),
        ("local_model \"b\"", "/config/local_model/1/context"),
        ("endpoint.e.api_key", "/config/endpoint/0/api_key"),
    ] {
        assert_eq!(find(&problems, start).0, pointer, "{start}");
    }
    assert_eq!(
        find(&problems, "timeouts.load_stall_seconds").1,
        Value::Null
    );
    assert!(find(&problems, "endpoint.e.api_key").1.is_string());
    assert!(!dirty(&found));
    finish(home, gateway);
}

#[test]
fn e1_5_hand_edit_and_environment_refusals_point_at_their_settings() {
    let home = home_with("e1_5_hand_edit_and_environment", &file(""));
    let hf_home = home.root().join("hf-home");
    fs::create_dir_all(&hf_home).unwrap();
    let command = GatewayCommand::new(&home).env("HF_HOME", &hf_home);
    let (gateway, found) = start_live(&home, command).unwrap();
    let good = config(&found);
    let mut edited = good.clone();
    edited["server"]["bind"] = json!("0.0.0.0:0");
    let error = envelope(&stage(&found, &edited));
    assert_eq!(error["code"], "config_write_rejected");
    let problems = listed(&error);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, "/config/server/bind");
    assert!(problems[0].2.is_string(), "{problems:?}");
    let mut edited = good;
    edited["hf"]["cache_dir"] = json!(home.root().join("other-cache").display().to_string());
    let error = envelope(&stage(&found, &edited));
    assert_eq!(error["code"], "set_by_environment");
    assert_eq!(listed(&error)[0].0, "/config/hf/cache_dir");
    assert!(!dirty(&found));
    finish(home, gateway);
}

#[test]
fn e1_5_refusals_about_the_whole_request_have_an_empty_pointer() {
    let (home, gateway, found) = start("e1_5_refusals_about_the_whole_request", &file(""));
    let whole = |answer: &RawResponse, status: u16| {
        assert_eq!(answer.status, status, "{}", answer.text());
        let error = envelope(answer);
        assert_eq!(
            listed(&error),
            [(
                String::new(),
                error["message"].as_str().unwrap().to_owned(),
                Value::Null
            )]
        );
    };
    let path = revised(&found, "/admin/config");
    whole(&send(&found, "PUT", &path, Some("not json")), 400);
    whole(&send(&found, "PUT", &path, Some("{}")), 400);
    let body = json!({"config": config(&found)}).to_string();
    whole(&send(&found, "PUT", "/admin/config", Some(&body)), 428);
    whole(
        &send(&found, "PUT", "/admin/config?revision=stale", Some(&body)),
        412,
    );
    whole(&send(&found, "POST", "/admin/config-apply", None), 428);
    whole(
        &send(&found, "POST", "/admin/config-revert?revision=stale", None),
        412,
    );
    finish(home, gateway);
}

#[test]
fn e1_5_an_apply_refusal_lists_its_problems_with_empty_pointers() {
    let (home, gateway, found) = start("e1_5_an_apply_refusal_lists", &file(""));
    // A cache folder whose parent is gone at apply (S-2.17; a staged write
    // may not add a `${NAME}` reference).
    let parent = home.root().join("e1-5-cache-parent");
    fs::create_dir_all(&parent).unwrap();
    let mut edited = config(&found);
    edited["hf"]["cache_dir"] = json!(parent.join("hub").display().to_string());
    let staged = stage(&found, &edited);
    assert_eq!(staged.status, 200, "{}", staged.text());
    // The apply sends no body, so every pointer is "".
    fs::remove_dir(&parent).unwrap();
    let answer = send(
        &found,
        "POST",
        &revised(&found, "/admin/config-apply"),
        None,
    );
    assert_eq!(answer.status, 422, "{}", answer.text());
    let problems = listed(&envelope(&answer));
    assert!(!problems.is_empty());
    assert!(problems.iter().all(|(pointer, _, _)| pointer.is_empty()));
    assert!(
        problems
            .iter()
            .any(|(_, message, _)| message.contains("The parent folder does not exist.")),
        "{problems:?}"
    );
    finish(home, gateway);
}

#[test]
fn e1_5_no_key_sent_is_in_a_refusal() {
    let (home, gateway, found) = start("e1_5_no_key_sent_is_in_a_refusal", &file(""));
    let marker = "hf_e1_5_outside_marker_never_shown";
    let mut edited = config(&found);
    edited["hf"]["token"] = json!(marker);
    edited["timeouts"] = json!({"keepalive_seconds": 0});
    edited["endpoint"] = json!([
        {"id": "e", "protocol": "nope", "base_url": "https://e.example/v1", "api_key": marker}
    ]);
    let answer = stage(&found, &edited);
    assert_eq!(answer.status, 422, "{}", answer.text());
    assert!(!answer.text().contains(marker), "{}", answer.text());
    assert!(!listed(&envelope(&answer)).is_empty());
    finish(home, gateway);
}

#[test]
fn e1_5_key_and_cross_site_refusals_on_settings_routes_list_the_whole_request() {
    let (home, gateway, found) = start("e1_5_key_and_cross_site_refusals", &file(""));
    let port = found.port;
    let bearer = found.bearer();
    let cases: [(&str, &str, Vec<&str>, u16); 4] = [
        (
            "GET",
            "/admin/config",
            vec!["Authorization: Bearer wrong-key"],
            401,
        ),
        (
            "PUT",
            "/admin/config",
            vec!["Authorization: Bearer wrong-key"],
            401,
        ),
        (
            "POST",
            "/admin/config-apply",
            vec![&bearer, "Origin: https://elsewhere.example"],
            403,
        ),
        (
            "GET",
            "/admin/config-dirty",
            vec![&bearer, "Origin: https://elsewhere.example"],
            403,
        ),
    ];
    for (method, path, headers, status) in cases {
        let answer = request(port, method, path, &headers).unwrap();
        assert_eq!(answer.status, status, "{method} {path}: {}", answer.text());
        let error = envelope(&answer);
        assert_eq!(
            listed(&error),
            [(
                String::new(),
                error["message"].as_str().unwrap().to_owned(),
                Value::Null
            )],
            "{method} {path}"
        );
    }
    // Other routes keep the contract's envelope alone (C-11.1).
    let answer = request(
        port,
        "GET",
        "/admin/profiles",
        &["Authorization: Bearer wrong-key"],
    )
    .unwrap();
    assert_eq!(answer.status, 401);
    assert!(envelope(&answer).get("errors").is_none());
    finish(home, gateway);
}
