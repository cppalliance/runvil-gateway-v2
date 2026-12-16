use super::asked;
use crate::http::AppState;
use crate::http::tests::call;
use crate::llama::scratch::Scratch;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use gateway_secrets::KeyScope;
use gateway_secrets::NamedKeys;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use time::Duration;
use time::OffsetDateTime;
/// A Gateway whose named keys live in a test's folder. Dropped before the
/// folder (declared after it), it waits for the saves of when keys were
/// last used still running in the background, so none writes into the
/// folder while it is removed.
struct Keyed(Arc<AppState>);

impl std::ops::Deref for Keyed {
    type Target = Arc<AppState>;

    fn deref(&self) -> &Arc<AppState> {
        &self.0
    }
}

impl Drop for Keyed {
    fn drop(&mut self) {
        let done = self
            .0
            .named_keys()
            .wait_for_saves(std::time::Duration::from_secs(10));
        assert!(done || std::thread::panicking(), "a save did not end");
    }
}

/// A Gateway whose named keys live in `scratch`.
fn gate_in(scratch: &Scratch) -> Keyed {
    Keyed(Arc::new(crate::http::tests::gate_with(
        8081,
        true,
        true,
        Arc::new(NamedKeys::load(scratch.join("api-keys.toml"))),
    )))
}

/// `method path` from this computer with `headers` and `body`.
fn from_here(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body.to_owned())).unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

const OWN: (&str, &str) = ("authorization", "Bearer the-key");

async fn body(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Makes a key named `name` with the Gateway's key; its answer.
async fn create(gate: &Arc<AppState>, sent: &Value) -> (StatusCode, Value, Option<String>) {
    let request = from_here("POST", "/admin/api-keys", &[OWN], &sent.to_string());
    let response = call(gate, request).await;
    let status = response.status();
    let cache = response
        .headers()
        .get("cache-control")
        .map(|value| value.to_str().unwrap().to_owned());
    (status, body(response).await, cache)
}

#[tokio::test]
async fn s3_16_create_list_and_revoke_through_the_routes() {
    let scratch = Scratch::new("s3_16_routes");
    let gate = gate_in(&scratch);
    let (status, made, cache) = create(
        &gate,
        &json!({"name": "Hermes", "expires_at": "2099-01-31T00:00:00Z"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(cache.as_deref(), Some("no-store"));
    let fields: Vec<&str> = made
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        fields,
        [
            "id",
            "name",
            "key",
            "hint",
            "scope",
            "created_at",
            "expires_at"
        ]
    );
    let key = made["key"].as_str().unwrap().to_owned();
    assert!(key.starts_with("rvgw-"));
    assert_eq!(made["name"], "Hermes");
    // Made without a scope: admin (E-1.17).
    assert_eq!(made["scope"], "admin");
    assert_eq!(made["expires_at"], "2099-01-31T00:00:00Z");
    OffsetDateTime::parse(
        made["created_at"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let (_, second, _) = create(
        &gate,
        &json!({"name": "Script", "scope": "read", "expires_at": null}),
    )
    .await;
    assert_eq!(second["scope"], "read");
    // The list: oldest first, never a key.
    let listed = call(&gate, from_here("GET", "/admin/api-keys", &[OWN], "")).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let listed = body(listed).await;
    let text = listed.to_string();
    assert!(!text.contains(&key[5..]), "{text}");
    assert_eq!(
        listed,
        json!({"keys": [
            {"id": made["id"], "name": "Hermes", "hint": made["hint"], "created_at": made["created_at"],
             "expires_at": "2099-01-31T00:00:00Z", "expired": false, "scope": "admin", "last_used_at": null},
            {"id": second["id"], "name": "Script", "hint": second["hint"], "created_at": second["created_at"],
             "expires_at": null, "expired": false, "scope": "read", "last_used_at": null},
        ]})
    );
    // Revoke: gone at once; again, 404.
    let path = format!("/admin/api-keys/{}", made["id"].as_str().unwrap());
    let revoked = call(&gate, from_here("DELETE", &path, &[OWN], "")).await;
    assert_eq!(revoked.status(), StatusCode::OK);
    assert_eq!(body(revoked).await, json!({"revoked": made["id"]}));
    let again = call(&gate, from_here("DELETE", &path, &[OWN], "")).await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
    let again = body(again).await;
    assert_eq!(again["error"]["code"], "api_key_not_found");
    assert_eq!(again["error"]["type"], "invalid_request_error");
    assert!(again["error"]["errors"].is_array(), "{again}");
}

#[tokio::test]
async fn s3_16_s3_1_a_named_key_opens_what_the_gateway_s_key_opens_until_revoked() {
    let scratch = Scratch::new("s3_16_opens");
    let gate = gate_in(&scratch);
    let (_, made, _) = create(&gate, &json!({"name": "app"})).await;
    let key = made["key"].as_str().unwrap();
    let bearer = format!("Bearer {key}");
    for header in [("authorization", bearer.as_str()), ("x-api-key", key)] {
        for (method, path) in [
            ("GET", "/admin/status"),
            ("GET", "/v1/models"),
            ("GET", "/admin/api-keys"),
        ] {
            let answer = call(&gate, from_here(method, path, &[header], "")).await;
            assert_eq!(answer.status(), StatusCode::OK, "{path} {header:?}");
        }
        // The log routes stay the page's (S-21.2).
        let logs = call(&gate, from_here("GET", "/admin/requests", &[header], "")).await;
        assert_eq!(logs.status(), StatusCode::FORBIDDEN);
        assert_eq!(body(logs).await["error"]["code"], "sign_in_required");
    }
    let path = format!("/admin/api-keys/{}", made["id"].as_str().unwrap());
    let revoked = call(&gate, from_here("DELETE", &path, &[("x-api-key", key)], "")).await;
    assert_eq!(revoked.status(), StatusCode::OK);
    for header in [("authorization", bearer.as_str()), ("x-api-key", key)] {
        let answer = call(&gate, from_here("GET", "/admin/status", &[header], "")).await;
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(answer.headers()["www-authenticate"], "Bearer");
        assert_eq!(
            body(answer).await["error"]["message"],
            "Incorrect API key provided."
        );
    }
}

#[tokio::test]
async fn s3_16_an_expired_named_key_is_401_this_api_key_has_expired() {
    let scratch = Scratch::new("s3_16_expired_route");
    let keys = NamedKeys::load(scratch.join("api-keys.toml"));
    let soon = OffsetDateTime::now_utc() + Duration::seconds(1);
    let created = keys.create("soon", KeyScope::Admin, Some(soon)).unwrap();
    drop(keys);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let gate = gate_in(&scratch);
    let key = created.key.as_str();
    for path in ["/admin/status", "/v1/models", "/admin/requests"] {
        let answer = call(&gate, from_here("GET", path, &[("x-api-key", key)], "")).await;
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer.headers()["www-authenticate"], "Bearer");
        let error = body(answer).await;
        assert_eq!(
            error["error"]["message"], "This API key has expired.",
            "{path}"
        );
        assert_eq!(error["error"]["code"], "unauthorized");
        assert_eq!(error["error"]["type"], "authentication_error");
    }
    let listed = body(call(&gate, from_here("GET", "/admin/api-keys", &[OWN], "")).await).await;
    assert_eq!(listed["keys"][0]["expired"], true);
}

#[tokio::test]
async fn s3_16_s2_33_a_file_that_cannot_be_written_is_500_and_changes_nothing() {
    let scratch = Scratch::new("s3_16_write_500");
    std::fs::write(scratch.join("blocked"), "a file").unwrap();
    let gate = Arc::new(crate::http::tests::gate_with(
        8081,
        true,
        true,
        Arc::new(NamedKeys::load(
            scratch.join("blocked").join("api-keys.toml"),
        )),
    ));
    let (status, answer, _) = create(&gate, &json!({"name": "x"})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(answer["error"]["code"], "config_write_error");
    assert!(!answer.to_string().contains("rvgw-"), "{answer}");
    let listed = body(call(&gate, from_here("GET", "/admin/api-keys", &[OWN], "")).await).await;
    assert_eq!(listed, json!({"keys": []}));
}

#[test]
fn s3_16_e1_5_a_bad_body_is_400_listing_every_problem() {
    let now = OffsetDateTime::now_utc();
    let long = "x".repeat(65);
    let longest = "é".repeat(64);
    assert!(asked(json!({"name": longest}).to_string().as_bytes(), now).is_ok());
    // E-1.17: the three scopes, or none (admin).
    for (sent, scope) in [
        (json!({"name": "a"}), KeyScope::Admin),
        (json!({"name": "a", "scope": null}), KeyScope::Admin),
        (json!({"name": "a", "scope": "read"}), KeyScope::Read),
        (json!({"name": "a", "scope": "stage"}), KeyScope::Stage),
        (json!({"name": "a", "scope": "admin"}), KeyScope::Admin),
    ] {
        let (_, found, _) = asked(sent.to_string().as_bytes(), now).unwrap();
        assert_eq!(found, scope, "{sent}");
    }
    assert!(
        asked(
            br#"{"name": "a", "expires_at": " 2099-01-01T00:00:00+02:00 "}"#,
            now
        )
        .is_ok()
    );
    for (sent, pointers) in [
        ("[]".to_owned(), vec![""]),
        ("not json".to_owned(), vec![""]),
        ("{}".to_owned(), vec!["/name"]),
        (json!({"name": "  "}).to_string(), vec!["/name"]),
        (json!({"name": ""}).to_string(), vec!["/name"]),
        (json!({"name": long}).to_string(), vec!["/name"]),
        (json!({"name": 5}).to_string(), vec!["/name"]),
        (
            json!({"name": "a", "expires_at": "tomorrow"}).to_string(),
            vec!["/expires_at"],
        ),
        (
            json!({"name": "a", "expires_at": "2001-01-01T00:00:00Z"}).to_string(),
            vec!["/expires_at"],
        ),
        (
            json!({"name": "a", "expires_at": 5}).to_string(),
            vec!["/expires_at"],
        ),
        (
            json!({"name": "a", "scope": "owner"}).to_string(),
            vec!["/scope"],
        ),
        (json!({"name": "a", "scope": 5}).to_string(), vec!["/scope"]),
        (
            json!({"expires_at": "x", "extra": 1}).to_string(),
            vec!["/extra", "/name", "/expires_at"],
        ),
    ] {
        let refused = asked(sent.as_bytes(), now).unwrap_err();
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST, "{sent}");
        assert_eq!(refused.code(), "malformed_request", "{sent}");
        let object = refused.object();
        let found: Vec<&str> = object["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|problem| problem["pointer"].as_str().unwrap())
            .collect();
        assert_eq!(found, pointers, "{sent}");
    }
}

#[tokio::test]
async fn s3_16_e1_5_the_route_answers_a_bad_body_with_its_problems() {
    let scratch = Scratch::new("s3_16_bad_body_route");
    let gate = gate_in(&scratch);
    let (status, answer, _) = create(&gate, &json!({"name": ""})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"]["code"], "malformed_request");
    assert_eq!(answer["error"]["errors"][0]["pointer"], "/name");
    assert!(!scratch.join("api-keys.toml").exists());
}

/// The key a create with `scope` makes.
async fn key_with(gate: &Arc<AppState>, scope: &str) -> String {
    let (status, made, _) = create(gate, &json!({"name": scope, "scope": scope})).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    made["key"].as_str().unwrap().to_owned()
}

/// `method path` with `key`: its status and body (null when not JSON).
async fn with_key(
    gate: &Arc<AppState>,
    key: &str,
    method: &str,
    path: &str,
) -> (StatusCode, Value) {
    let bearer = format!("Bearer {key}");
    let headers = [("authorization", bearer.as_str())];
    let answer = call(gate, from_here(method, path, &headers, "{}")).await;
    let status = answer.status();
    let bytes = axum::body::to_bytes(answer.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Whether `answer` is E-1.18's refusal for `scope` and `asked`.
fn scope_refused(status: StatusCode, answer: &Value, scope: &str, asked: &str) -> bool {
    let message = format!("This API key's scope ({scope}) does not allow this: {asked}.");
    status == StatusCode::FORBIDDEN
        && answer["error"]["code"] == "api_key_scope_refused"
        && answer["error"]["type"] == "authentication_error"
        && answer["error"]["message"] == message.as_str()
}

#[tokio::test]
async fn e1_18_e1_17_a_key_is_refused_what_its_scope_does_not_allow() {
    let scratch = Scratch::new("e1_18_scopes_at_the_gate");
    let gate = gate_in(&scratch);
    let read = key_with(&gate, "read").await;
    let stage = key_with(&gate, "stage").await;
    let admin = key_with(&gate, "admin").await;
    let refused = [
        (&read, "PUT", "/admin/config", "read"),
        (&read, "POST", "/admin/config-apply", "read"),
        (&read, "POST", "/admin/config-revert", "read"),
        (&read, "GET", "/admin/api-keys", "read"),
        (&read, "POST", "/admin/load-model", "read"),
        (&stage, "POST", "/admin/config-apply", "stage"),
        (&stage, "POST", "/admin/api-keys", "stage"),
        (&stage, "GET", "/admin/api-keys", "stage"),
        (&stage, "PUT", "/admin/secrets/hf.token", "stage"),
        (&stage, "PUT", "/admin/hf/token", "stage"),
        (&stage, "POST", "/shutdown", "stage"),
    ];
    for (key, method, path, scope) in refused {
        let (status, answer) = with_key(&gate, key, method, path).await;
        let pattern = if path.starts_with("/admin/secrets/") {
            "/admin/secrets/{name}"
        } else {
            path
        };
        let asked = format!("{method} {pattern}");
        assert!(
            scope_refused(status, &answer, scope, &asked),
            "{scope} {asked}: {status} {answer}"
        );
        // The routes of ENHANCEMENTS.md section 1 list the problem (E-1.5).
        let listed = !matches!(path, "/admin/load-model" | "/shutdown");
        assert_eq!(answer["error"]["errors"].is_array(), listed, "{answer}");
    }
    // What each scope may do passes the gate (the route then answers).
    for (key, method, path) in [
        (&read, "GET", "/admin/status"),
        (&read, "GET", "/admin/config-log"),
        (&read, "PUT", "/admin/config?dry_run=true"),
        (&read, "POST", "/admin/hf/token/validate"),
        (&stage, "PUT", "/admin/config"),
        (&stage, "POST", "/admin/config-revert"),
        (&admin, "POST", "/admin/config-apply"),
        (&admin, "GET", "/admin/api-keys"),
    ] {
        let (status, answer) = with_key(&gate, key, method, path).await;
        assert_ne!(
            answer["error"]["code"], "api_key_scope_refused",
            "{method} {path}: {status} {answer}"
        );
    }
    // `?dry_run=false` is a real write.
    let (status, answer) = with_key(&gate, &read, "PUT", "/admin/config?dry_run=false").await;
    assert!(
        scope_refused(status, &answer, "read", "PUT /admin/config"),
        "{answer}"
    );
}

#[tokio::test]
async fn e1_17_the_list_shows_when_a_key_last_admitted_a_request() {
    let scratch = Scratch::new("e1_17_last_used");
    let gate = gate_in(&scratch);
    let read = key_with(&gate, "read").await;
    let last_used = |gate: Arc<AppState>| async move {
        let listed = call(&gate, from_here("GET", "/admin/api-keys", &[OWN], "")).await;
        body(listed).await["keys"][0]["last_used_at"].clone()
    };
    // A refused request is no use.
    let (status, _) = with_key(&gate, &read, "POST", "/admin/config-apply").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(last_used(Arc::clone(&gate)).await, Value::Null);
    let (status, _) = with_key(&gate, &read, "GET", "/admin/status").await;
    assert_eq!(status, StatusCode::OK);
    let used = last_used(Arc::clone(&gate)).await;
    let used = OffsetDateTime::parse(
        used.as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(used.second(), 0);
    assert!(OffsetDateTime::now_utc() - used < Duration::minutes(2));
}
