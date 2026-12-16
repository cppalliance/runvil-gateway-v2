//! Who may connect, through the real route table: the routes programs on
//! this computer may use without a key and the messages for the others
//! (C-10.2, S-3.2, S-3.6), `[server] trust_loopback = false`, the routes
//! for this computer only (C-10.4, S-3.4) and the home-network listener
//! (S-2.28). "Another computer" is a peer address put on the request here:
//! no test listens on an address other computers could reach, which could
//! make Windows ask about its firewall.

use super::Listener;
use super::Served;
use super::registry::Access;
use super::respond;
use super::tests::real_table;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use std::net::SocketAddr;
use std::sync::Arc;
const HERE: &str = "127.0.0.1:5000";
const ELSEWHERE: &str = "192.168.1.20:5000";
const KEY: (&str, &str) = ("authorization", "Bearer the-key");

const NEEDS_THE_KEY: &str = "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray.";
const NOT_FROM_HERE: &str = "An API key is required: the request did not come from this computer.";
const MISSING: &str = "Missing API key: send Authorization: Bearer <key>.";

/// The Gateway's routes behind `listener`, with `trust_loopback`.
fn served(listener: Listener, trust_loopback: bool) -> Served {
    let state = Arc::new(super::tests::gate_with(
        8081,
        true,
        trust_loopback,
        Arc::new(gateway_secrets::NamedKeys::for_tests()),
    ));
    Served {
        policy: Arc::clone(&state.policy),
        state,
        table: real_table(),
        listener,
    }
}

/// `method path` from `peer` with `headers`, naming `host`, with an empty
/// body.
fn request(method: &str, path: &str, peer: &str, host: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn answer(
    served: &Served,
    method: &str,
    path: &str,
    peer: &str,
    headers: &[(&str, &str)],
) -> Response {
    respond(
        served,
        request(method, path, peer, "127.0.0.1:8081", headers),
    )
    .await
}

/// The error's message, or `None` for a body that is not the envelope.
async fn message(response: Response) -> Option<String> {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).ok()?;
    value["error"]["message"].as_str().map(str::to_owned)
}

/// A path that `pattern` matches.
fn path_of(pattern: &str) -> String {
    pattern
        .split('/')
        .map(|part| {
            if part.starts_with("{*") {
                "app.js"
            } else if part.starts_with('{') {
                "x"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The routes S-3.2 lets a program on this computer use without a key, as
/// far as they are built, and the two that need nothing at all; and the
/// `/docs` page, admitted like the page (E-2.4, decision 520,
/// SPEC-QUESTIONS.md row 54): its data still needs the key or the cookie;
/// and the identity proof (S-3.17).
const KEYLESS: [&str; 22] = [
    "/v1/chat/completions",
    "/v1/chat/completions/count_tokens",
    // Old-style completions and Responses (S-3.2, S-4.4, S-4.9).
    "/v1/completions",
    "/v1/responses",
    // Anthropic Messages and their count (S-3.2, S-4.6, S-4.7).
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/tokenize",
    "/detokenize",
    "/props",
    "/props/",
    // llama-server's router list (S-4.13); loading through it needs the key.
    "/models",
    "/models/",
    "/v1/tools/web_search",
    "/v1/models",
    "/v1/models/",
    "/v1/models/{*id}",
    "/health",
    "/config",
    "/config/",
    "/config/{*rest}",
    "/docs",
    "/admin/identity",
];

#[tokio::test]
async fn s3_2_s3_6_only_the_spec_s_routes_let_a_program_here_in_without_a_key() {
    let served = served(Listener::Main, true);
    for route in served.table.routes() {
        let path = path_of(route.pattern);
        let response = answer(&served, route.method, &path, HERE, &[]).await;
        let status = response.status();
        if KEYLESS.contains(&route.pattern) {
            assert_ne!(status, StatusCode::UNAUTHORIZED, "{} {path}", route.method);
        } else if route.pattern == "/auth" {
            // The sign-in link checks its own `?key=` (S-3.3).
            assert_eq!(status, StatusCode::UNAUTHORIZED);
        } else {
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{} {path}", route.method);
            assert_eq!(response.headers()["www-authenticate"], "Bearer");
            assert_eq!(
                message(response).await.as_deref(),
                Some(NEEDS_THE_KEY),
                "{} {path}",
                route.method
            );
        }
    }
}

#[tokio::test]
async fn s3_2_the_model_routes_answer_a_program_here_without_a_key() {
    let served = served(Listener::Main, true);
    for headers in [
        &[][..],
        &[("sec-fetch-site", "none")][..],
        &[("sec-fetch-site", "same-origin")][..],
        &[("origin", "http://127.0.0.1:8081")][..],
    ] {
        let list = answer(&served, "GET", "/v1/models", HERE, headers).await;
        assert_eq!(list.status(), StatusCode::OK, "{headers:?}");
        let mut chat = request(
            "POST",
            "/v1/chat/completions",
            HERE,
            "127.0.0.1:8081",
            headers,
        );
        *chat.body_mut() = Body::from(r#"{"model": "nothing-here", "messages": []}"#);
        let chat = respond(&served, chat).await;
        // Exact names only (S-3.2): no such model, so 404 and nothing more.
        assert_eq!(chat.status(), StatusCode::NOT_FOUND, "{headers:?}");
    }
    let refused = answer(
        &served,
        "GET",
        "/v1/models",
        HERE,
        &[("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        message(refused).await.as_deref(),
        Some("An API key is required: cross-site browser requests need a key.")
    );
    // A key that is presented is judged by itself (C-10.3).
    let wrong = answer(
        &served,
        "GET",
        "/v1/models",
        HERE,
        &[("authorization", "Bearer nope")],
    )
    .await;
    assert_eq!(
        message(wrong).await.as_deref(),
        Some("Incorrect API key provided.")
    );
}

#[tokio::test]
async fn s3_2_another_computer_always_needs_the_key() {
    let served = served(Listener::Main, true);
    for (method, path) in [
        ("GET", "/v1/models"),
        ("GET", "/admin/status"),
        ("POST", "/v1/chat/completions"),
    ] {
        let keyless = answer(&served, method, path, ELSEWHERE, &[]).await;
        assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(
            message(keyless).await.as_deref(),
            Some(NOT_FROM_HERE),
            "{path}"
        );
    }
    let keyed = answer(&served, "GET", "/v1/models", ELSEWHERE, &[KEY]).await;
    assert_eq!(keyed.status(), StatusCode::OK);
    let cross = answer(
        &served,
        "GET",
        "/admin/status",
        HERE,
        &[("sec-fetch-site", "same-site")],
    )
    .await;
    assert_eq!(
        message(cross).await.as_deref(),
        Some("An API key is required: cross-site browser requests need a key.")
    );
}

#[tokio::test]
async fn s3_2_with_trust_loopback_off_only_health_and_the_sign_in_link_need_no_key() {
    let served = served(Listener::Main, false);
    for (method, path) in [
        ("GET", "/v1/models"),
        ("POST", "/v1/chat/completions"),
        ("GET", "/config/"),
        ("GET", "/config/app.js"),
        ("GET", "/admin/status"),
    ] {
        let keyless = answer(&served, method, path, HERE, &[]).await;
        assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(message(keyless).await.as_deref(), Some(MISSING), "{path}");
    }
    // The identity proof still needs none (S-3.17, decision 619): its
    // empty body is refused, not the caller.
    assert_eq!(
        answer(&served, "POST", "/admin/identity", HERE, &[])
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        answer(&served, "GET", "/health", HERE, &[]).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        answer(&served, "GET", "/auth?key=the-key", HERE, &[])
            .await
            .status(),
        StatusCode::FOUND
    );
    for path in ["/v1/models", "/config/"] {
        let keyed = answer(&served, "GET", path, HERE, &[KEY]).await;
        assert_eq!(keyed.status(), StatusCode::OK, "{path}");
    }
}

/// Whether S-3.4 keeps `method pattern` to this computer: the contract's
/// list (C-10.4) and the spec's management routes, as far as they are
/// built. `/admin/profiles` itself is the contract's list (C-7.1), which
/// any admitted peer may read; adding a profile there (E-1.12) is a
/// management route like `/admin/profiles/{name}` (decision of 14.6).
fn this_computer_only(method: &str, pattern: &str) -> bool {
    if pattern == "/admin/profiles" {
        return method == "POST";
    }
    let exact = [
        "/shutdown",
        "/config",
        "/auth",
        "/admin/config",
        "/admin/env",
        "/admin/system",
        "/admin/reveal",
        "/admin/orphans",
        "/admin/model-info",
        "/admin/identity",
        "/admin/test-endpoint",
        "/admin/model-path",
        "/admin/download-progress",
        "/admin/download-transport",
        "/admin/config-log",
        "/docs",
        "/mcp",
    ];
    let starts = [
        "/config/",
        "/admin/config",
        "/admin/hf/",
        "/admin/cloud-models",
        "/admin/api-keys",
        "/admin/endpoints",
        "/admin/providers",
        "/admin/library",
        "/admin/folders",
        "/admin/caches",
        "/admin/adapters",
        "/admin/logs",
        "/admin/requests",
        "/admin/downloads",
        "/admin/modelscope/",
        "/admin/llama/",
        "/admin/engines",
        "/admin/settings",
        "/admin/local-models",
        "/admin/aliases",
        "/admin/secrets",
        "/admin/stt-models",
        "/admin/profiles/",
    ];
    let models = pattern.starts_with("/admin/models")
        && ![
            "/admin/model-info",
            "/admin/model-path",
            "/admin/model-chat-template",
        ]
        .contains(&pattern);
    exact.contains(&pattern) || starts.iter().any(|start| pattern.starts_with(start)) || models
}

#[tokio::test]
async fn s3_4_the_routes_for_this_computer_only_are_the_spec_s_and_refuse_others_first() {
    let served = served(Listener::Main, true);
    for route in served.table.routes() {
        let kept = !matches!(
            route.access,
            Access::Open | Access::KeyOrCookie | Access::KeyOrLoopbackTrust
        );
        assert_eq!(
            kept,
            this_computer_only(route.method, route.pattern),
            "{} {}",
            route.method,
            route.pattern
        );
        if kept {
            let path = path_of(route.pattern);
            for headers in [&[][..], &[KEY][..]] {
                let response = answer(&served, route.method, &path, ELSEWHERE, headers).await;
                assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
                assert_eq!(response.headers()["content-length"], "0", "{path}");
            }
        }
    }
}

#[tokio::test]
async fn s2_28_s3_4_s3_5_the_home_network_listener_counts_as_another_computer() {
    let served = served(Listener::HomeNetwork, true);
    // From this computer's own address too: what counts is the listener.
    for peer in [HERE, ELSEWHERE] {
        // No `Host` check there (S-3.5): any name is fine.
        for host in ["192.168.1.5:8090", "my-pc.home:8090", "127.0.0.1:8090"] {
            let health = respond(&served, request("GET", "/health", peer, host, &[])).await;
            assert_eq!(health.status(), StatusCode::OK, "{host}");
            let keyless = respond(&served, request("GET", "/v1/models", peer, host, &[])).await;
            assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(message(keyless).await.as_deref(), Some(NOT_FROM_HERE));
            let keyed = respond(&served, request("GET", "/v1/models", peer, host, &[KEY])).await;
            assert_eq!(keyed.status(), StatusCode::OK);
            for path in ["/config/", "/admin/system", "/auth?key=the-key"] {
                let page = respond(&served, request("GET", path, peer, host, &[KEY])).await;
                assert_eq!(page.status(), StatusCode::FORBIDDEN, "{path}");
            }
        }
    }
    // The main listener still checks the name.
    let main = served_main();
    let foreign = respond(
        &main,
        request("GET", "/health", HERE, "192.168.1.5:8090", &[]),
    )
    .await;
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn s2_28_s3_18_another_site_s_origin_is_refused_through_the_home_network_listener() {
    let served = served(Listener::HomeNetwork, true);
    let host = "192.168.1.5:8090";
    for credential in [&[][..], &[KEY][..]] {
        for (method, path) in [
            ("GET", "/health"),
            ("GET", "/v1/models"),
            ("POST", "/v1/chat/completions"),
            ("GET", "/admin/status"),
        ] {
            let mut headers = credential.to_vec();
            headers.push(("origin", "http://evil.example"));
            let refused = respond(&served, request(method, path, ELSEWHERE, host, &headers)).await;
            assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(
                message(refused).await.as_deref(),
                Some(super::origin_tests::refused("http://evil.example").as_str()),
                "{path}"
            );
        }
    }
    // The address it was reached at is its own (D-137).
    let own = [KEY, ("origin", "http://192.168.1.5:8090")];
    let mut reached = request("GET", "/v1/models", ELSEWHERE, host, &own);
    let arrived: SocketAddr = host.parse().unwrap();
    reached
        .extensions_mut()
        .insert(super::host::Arrived(arrived));
    let admitted = respond(&served, reached).await;
    assert_eq!(admitted.status(), StatusCode::OK);
}

fn served_main() -> Served {
    served(Listener::Main, true)
}

#[tokio::test]
async fn s13_28_s3_4_s3_2_the_release_notes_need_this_computer_and_the_key() {
    let served = served(Listener::Main, true);
    let path = "/admin/llama/release-notes";
    // Another computer: 403, with or without the key (S-3.4).
    for headers in [&[][..], &[KEY][..]] {
        let response = answer(&served, "GET", path, ELSEWHERE, headers).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    // This computer without the key: 401 (S-3.2); with it: the answer.
    let keyless = answer(&served, "GET", path, HERE, &[]).await;
    assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(message(keyless).await.as_deref(), Some(NEEDS_THE_KEY));
    let keyed = answer(&served, "GET", path, HERE, &[KEY]).await;
    assert_eq!(keyed.status(), StatusCode::OK);
}

#[tokio::test]
async fn c10_4_s19_20_s19_21_s19_30_s19_31_s19_36_s19_38_folder_model_place_and_cache_routes_from_another_computer_are_403()
 {
    let served = served_main();
    for (method, path) in [
        ("POST", "/admin/reveal"),
        ("GET", "/admin/model-path?model=acme/Tiny-GGUF"),
        // The folder browser and suggestions (S-19.20, S-19.21).
        ("GET", "/admin/folders?path=~"),
        ("GET", "/admin/folders/suggested"),
        // The cache sizes (S-19.36, S-19.37).
        ("GET", "/admin/caches?refresh=1"),
        ("GET", "/admin/caches/hf_hub"),
        // Clear (S-19.38).
        ("POST", "/admin/caches/clear"),
    ] {
        // Another computer: a bare 403, with or without the key, before
        // anything is looked at (C-10.4, S-3.4).
        for headers in [&[][..], &[KEY][..]] {
            let response = answer(&served, method, path, ELSEWHERE, headers).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(response.headers()["content-length"], "0", "{path}");
        }
        // This computer without the key: 401 (S-3.2).
        let keyless = answer(&served, method, path, HERE, &[]).await;
        assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(message(keyless).await.as_deref(), Some(NEEDS_THE_KEY));
    }
}

#[tokio::test]
async fn s19_27_c10_4_orphans_is_empty_here_and_403_from_another_computer() {
    let served = served_main();
    let path = "/admin/orphans";
    for headers in [&[][..], &[KEY][..]] {
        let response = answer(&served, "GET", path, ELSEWHERE, headers).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers()["content-length"], "0");
    }
    let keyless = answer(&served, "GET", path, HERE, &[]).await;
    assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED);
    let keyed = answer(&served, "GET", path, HERE, &[KEY]).await;
    assert_eq!(keyed.status(), StatusCode::OK);
    let body = axum::body::to_bytes(keyed.into_body(), 64 * 1024)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value, serde_json::json!({"orphans": [], "total_bytes": 0}));
}
