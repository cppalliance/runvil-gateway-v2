//! Named API keys, from outside (S-3.16, S-3.1, S-2.33): a key made with
//! the Gateway's key opens what that key opens, as a bearer header or in
//! `x-api-key`, until it is revoked or expires; the list never shows a key;
//! `api-keys.toml` holds no key; and a key never reaches `gateway.log`,
//! `GET /admin/config` or the log export. That another computer is refused
//! (S-3.4) is tested inside only: an outside test would listen where other
//! computers can reach it.

use std::fs;
use std::io::Read as _;

use gateway_conformance::discovery::{Discovery, log_path, start_live};
use gateway_conformance::http::RawResponse;
use gateway_conformance::{GatewayCommand, TestHome};
use serde_json::{Value, json};

use super::tests::{cookie, finish, send, start};

/// `POST /admin/api-keys` with the Gateway's key and `body`.
fn create(found: &Discovery, body: &Value) -> RawResponse {
    let headers = [found.bearer(), "Content-Type: application/json".to_owned()];
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    send(
        found,
        "POST",
        "/admin/api-keys",
        &headers,
        Some(&body.to_string()),
    )
}

/// `GET /admin/status` with `header`.
fn status_with(found: &Discovery, header: &str) -> RawResponse {
    send(found, "GET", "/admin/status", &[header], None)
}

/// The file the named keys live in.
fn keys_file(home: &TestHome) -> std::path::PathBuf {
    home.home().join(".runvil").join("api-keys.toml")
}

#[test]
fn s3_16_s3_1_a_named_key_works_until_it_is_revoked() {
    let (home, gateway, found) = start("s3_16_a_named_key_works_until_revoked");
    let made = create(&found, &json!({"name": "Hermes", "expires_at": null}));
    assert_eq!(made.status, 201, "{}", made.text());
    assert_eq!(made.header("cache-control"), Some("no-store"));
    let made = made.json().unwrap();
    let key = made["key"].as_str().unwrap().to_owned();
    let digits = key.strip_prefix("rvgw-").unwrap();
    assert_eq!(digits.len(), 48);
    let id = made["id"].as_str().unwrap().to_owned();
    let bearer = format!("Authorization: Bearer {key}");
    let header = format!("x-api-key: {key}");
    for credential in [&bearer, &header] {
        let answer = status_with(&found, credential);
        assert_eq!(answer.status, 200, "{credential}: {}", answer.text());
    }
    // The list never shows the key; the file holds only its hash.
    let listed = send(&found, "GET", "/admin/api-keys", &[&header], None);
    assert_eq!(listed.status, 200);
    let listed = listed.json().unwrap();
    assert!(!listed.to_string().contains(digits), "{listed}");
    assert_eq!(listed["keys"][0]["id"], id.as_str());
    assert_eq!(listed["keys"][0]["name"], "Hermes");
    assert_eq!(listed["keys"][0]["hint"], made["hint"]);
    assert_eq!(listed["keys"][0]["expired"], false);
    let file = fs::read_to_string(keys_file(&home)).unwrap();
    assert!(!file.contains(digits), "{file}");
    assert!(file.contains(&id), "{file}");
    // Revoked: refused at once, as any wrong key.
    let path = format!("/admin/api-keys/{id}");
    let revoked = send(&found, "DELETE", &path, &[&found.bearer()], None);
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    assert_eq!(revoked.json().unwrap(), json!({"revoked": id}));
    for credential in [&bearer, &header] {
        let answer = status_with(&found, credential);
        assert_eq!(answer.status, 401, "{credential}");
        assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
        assert_eq!(
            answer.json().unwrap(),
            json!({"error": {"message": "Incorrect API key provided.", "type": "authentication_error", "code": "unauthorized"}})
        );
    }
    let again = send(&found, "DELETE", &path, &[&found.bearer()], None);
    assert_eq!(again.status, 404);
    let again = again.json().unwrap();
    assert_eq!(again["error"]["code"], "api_key_not_found");
    assert_eq!(again["error"]["type"], "invalid_request_error");
    finish(home, gateway);
}

#[test]
fn s3_16_an_expired_key_is_refused_and_keys_outlive_a_restart() {
    let home = TestHome::new("s3_16_an_expired_key_is_refused").unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let made = create(
        &found,
        &json!({"name": "short", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(made.status, 201, "{}", made.text());
    let key = made.json().unwrap()["key"].as_str().unwrap().to_owned();
    let kept = create(&found, &json!({"name": "kept"}));
    let kept = kept.json().unwrap()["key"].as_str().unwrap().to_owned();
    gateway.kill().unwrap();
    // Its expiry, moved into the past by hand while the Gateway is stopped.
    let file = keys_file(&home);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("2099-01-01T00:00:00Z"), "{text}");
    fs::write(
        &file,
        text.replace("2099-01-01T00:00:00Z", "2001-01-01T00:00:00Z"),
    )
    .unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let answer = status_with(&found, &format!("Authorization: Bearer {key}"));
    assert_eq!(answer.status, 401);
    assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
    assert_eq!(
        answer.json().unwrap(),
        json!({"error": {"message": "This API key has expired.", "type": "authentication_error", "code": "unauthorized"}})
    );
    let answer = status_with(&found, &format!("x-api-key: {kept}"));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let listed = send(&found, "GET", "/admin/api-keys", &[&found.bearer()], None);
    let listed = listed.json().unwrap();
    assert_eq!(listed["keys"][0]["expired"], true);
    assert_eq!(listed["keys"][1]["expired"], false);
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s3_16_e1_5_a_bad_body_is_400_and_makes_no_key() {
    let (home, gateway, found) = start("s3_16_a_bad_body_is_400");
    let long = "x".repeat(65);
    for (body, pointer) in [
        (json!({}), "/name"),
        (json!({"name": "  "}), "/name"),
        (json!({"name": long}), "/name"),
        (
            json!({"name": "a", "expires_at": "next week"}),
            "/expires_at",
        ),
        (
            json!({"name": "a", "expires_at": "2001-01-01T00:00:00Z"}),
            "/expires_at",
        ),
        (json!({"name": "a", "scope": "owner"}), "/scope"),
    ] {
        let answer = create(&found, &body);
        assert_eq!(answer.status, 400, "{body}: {}", answer.text());
        let answer = answer.json().unwrap();
        assert_eq!(answer["error"]["code"], "malformed_request", "{body}");
        assert_eq!(answer["error"]["errors"][0]["pointer"], pointer, "{body}");
    }
    let listed = send(&found, "GET", "/admin/api-keys", &[&found.bearer()], None);
    assert_eq!(listed.json().unwrap(), json!({"keys": []}));
    assert!(!keys_file(&home).exists());
    finish(home, gateway);
}

#[test]
fn s3_16_s3_18_the_key_routes_need_a_key_and_refuse_other_websites() {
    let (home, gateway, found) = start("s3_16_the_key_routes_need_a_key");
    let body = json!({"name": "x"}).to_string();
    for (method, path, body) in [
        ("POST", "/admin/api-keys", Some(body.as_str())),
        ("GET", "/admin/api-keys", None),
        ("DELETE", "/admin/api-keys/0123456789abcdef", None),
    ] {
        let keyless = send(&found, method, path, &[], body);
        assert_eq!(keyless.status, 401, "{method} {path}");
        let other = send(
            &found,
            method,
            path,
            &[&found.bearer(), "Origin: http://evil.example"],
            body,
        );
        assert_eq!(other.status, 403, "{method} {path}");
        assert_eq!(other.json().unwrap()["error"]["code"], "origin_not_allowed");
    }
    let listed = send(&found, "GET", "/admin/api-keys", &[&found.bearer()], None);
    assert_eq!(listed.json().unwrap(), json!({"keys": []}));
    finish(home, gateway);
}

#[test]
fn s3_16_s3_15_a_named_key_never_reaches_the_log_the_settings_or_the_export() {
    let (home, gateway, found) = start("s3_16_a_named_key_never_reaches_the_log");
    let made = create(&found, &json!({"name": "secretive"}));
    let made = made.json().unwrap();
    let key = made["key"].as_str().unwrap().to_owned();
    let digits = key.strip_prefix("rvgw-").unwrap().to_owned();
    // Used, refused once revoked, and written into a model server's log
    // by a program that printed it.
    let bearer = format!("Authorization: Bearer {key}");
    assert_eq!(status_with(&found, &bearer).status, 200);
    let logs = home.home().join(".runvil").join("logs");
    fs::write(
        logs.join("llama-org_model-58001.log"),
        format!("started with {key}\n"),
    )
    .unwrap();
    let path = format!("/admin/api-keys/{}", made["id"].as_str().unwrap());
    assert_eq!(send(&found, "DELETE", &path, &[&bearer], None).status, 200);
    assert_eq!(status_with(&found, &bearer).status, 401);
    let config = send(&found, "GET", "/admin/config", &[&found.bearer()], None);
    assert_eq!(config.status, 200);
    assert!(!config.text().contains(&digits));
    let cookie = cookie(&found);
    let export = send(
        &found,
        "GET",
        "/admin/logs/export",
        &[&cookie, "Sec-Fetch-Site: same-origin"],
        None,
    );
    assert_eq!(export.status, 200);
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(export.body)).unwrap();
    for at in 0..archive.len() {
        let mut member = archive.by_index(at).unwrap();
        let mut text = String::new();
        member.read_to_string(&mut text).unwrap();
        assert!(!text.contains(&digits), "{text}");
    }
    gateway.kill().unwrap();
    let log = fs::read_to_string(log_path(&home)).unwrap();
    assert!(!log.contains(&digits), "{log}");
    assert!(log.contains(made["id"].as_str().unwrap()), "{log}");
    home.remove().unwrap();
}

#[test]
fn s3_16_s3_15_a_named_key_never_shows_in_the_request_monitor() {
    // A key-shaped text the provider says back, and the real key typed in
    // the prompt.
    let shaped = format!("rvgw-{}", "0123456789abcdef".repeat(3));
    let config = gateway_fakes::provider::ProviderConfig {
        reply: format!("you sent {shaped}"),
        ..gateway_fakes::provider::ProviderConfig::default()
    };
    let (home, gateway, found, provider) =
        super::provider::start_with_provider("s3_16_never_in_the_monitor", &config);
    let made = create(&found, &json!({"name": "chatty"}));
    let key = made.json().unwrap()["key"].as_str().unwrap().to_owned();
    let digits = key.strip_prefix("rvgw-").unwrap().to_owned();
    let bearer = format!("Authorization: Bearer {key}");
    for content in [format!("my key is {key}"), format!("and {shaped} too")] {
        let asked =
            json!({"model": "fake/chat", "messages": [{"role": "user", "content": content}]});
        let answer = send(
            &found,
            "POST",
            "/v1/chat/completions",
            &[&bearer, "Content-Type: application/json"],
            Some(&asked.to_string()),
        );
        assert_eq!(answer.status, 200, "{}", answer.text());
    }
    let cookie = cookie(&found);
    let page = [cookie.as_str(), "Sec-Fetch-Site: same-origin"];
    let listed = send(&found, "GET", "/admin/requests", &page, None);
    assert_eq!(listed.status, 200);
    let rows = listed.json().unwrap();
    let ids: Vec<String> = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 2, "{rows}");
    let mut texts = vec![listed.text()];
    for id in ids {
        let one = send(&found, "GET", &format!("/admin/requests/{id}"), &page, None);
        assert_eq!(one.status, 200, "{}", one.text());
        texts.push(one.text());
    }
    for text in &texts {
        assert!(!text.contains(&digits), "{text}");
        assert!(!text.contains(&shaped), "{text}");
    }
    assert!(
        texts.iter().any(|text| text.contains("<redacted>")),
        "{texts:?}"
    );
    super::provider::finish_with_provider(home, gateway, provider);
}
