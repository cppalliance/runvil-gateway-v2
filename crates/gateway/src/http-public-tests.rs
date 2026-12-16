//! Requests through the public address's listener (S-3.22, S-3.4, S-3.5,
//! S-3.18): treated as from another computer though they come from
//! `cloudflared` on this one. Always the key (a named key by its scope),
//! never keyless trust or the sign-in cookie, the routes for this computer
//! only refuse them, and only the public name is admitted in `Host`.
//! Repeated wrong keys from one caller lock it (the owner's decision 620,
//! `tunnel::tries`): the tests that send many refused requests give each a
//! caller of its own (`CF-Connecting-IP`).

use super::Listener;
use super::Served;
use super::respond;
use super::tests::gate;
use super::tests::real_table;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
const ADDRESS: &str = "https://calm-river.trycloudflare.com";
const NAME: &str = "calm-river.trycloudflare.com";

/// The main listener and the public one, sharing one Gateway whose tunnel
/// runs at [`ADDRESS`] when `running`.
fn listeners(running: bool) -> (Served, Served) {
    let state = Arc::new(gate(true));
    if running {
        state.tunnel.running_for_tests(ADDRESS);
    }
    let served = |listener| Served {
        policy: Arc::clone(&state.policy),
        state: Arc::clone(&state),
        table: real_table(),
        listener,
    };
    (served(Listener::Main), served(Listener::Public))
}

/// `method path` from loopback (as `cloudflared` connects) with `host`
/// and `headers`.
fn request(method: &str, path: &str, host: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The sign-in cookie, from the main listener.
async fn cookie(main: &Served) -> String {
    let response = respond(
        main,
        request("GET", "/auth?key=the-key", "127.0.0.1:8081", &[]),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let set = response.headers()["set-cookie"].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn s3_22_s3_5_only_the_public_name_is_admitted_in_host() {
    let (_, public) = listeners(true);
    let key = [("authorization", "Bearer the-key")];
    for host in [
        NAME,
        "CALM-River.TryCloudflare.com",
        "calm-river.trycloudflare.com:443",
    ] {
        let response = respond(&public, request("GET", "/v1/models", host, &key)).await;
        assert_eq!(response.status(), StatusCode::OK, "{host}");
    }
    for host in [
        "127.0.0.1:8081",
        "localhost:8081",
        "other.trycloudflare.com",
        "calm-river.trycloudflare.com:8443",
        "calm-river.trycloudflare.com.evil.example",
        "",
    ] {
        let response = respond(&public, request("GET", "/v1/models", host, &key)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{host}");
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    }
    // Once it stops, no name is admitted.
    let (_, stopped) = listeners(false);
    let response = respond(&stopped, request("GET", "/v1/models", NAME, &key)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn s3_22_s3_2_every_request_needs_the_key_never_trust_or_the_cookie() {
    let (main, public) = listeners(true);
    let cookie = cookie(&main).await;
    let origin = format!("https://{NAME}");
    for (n, (path, headers)) in [
        ("/health", vec![]),
        ("/v1/models", vec![]),
        ("/v1/models", vec![("sec-fetch-site", "same-origin")]),
        (
            "/admin/status",
            vec![
                ("cookie", cookie.as_str()),
                ("sec-fetch-site", "same-origin"),
            ],
        ),
        (
            "/admin/status",
            vec![
                ("cookie", cookie.as_str()),
                ("sec-fetch-site", "same-origin"),
                ("origin", origin.as_str()),
            ],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        // Each from a caller of its own, so none is locked (decision 620).
        let caller = format!("198.51.100.{n}");
        let headers = [headers.as_slice(), &[("cf-connecting-ip", caller.as_str())]].concat();
        let response = respond(&public, request("GET", path, NAME, &headers)).await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{path} {headers:?}"
        );
        assert_eq!(response.headers()["x-frame-options"], "DENY");
    }
    let wrong = [("authorization", "Bearer not-the-key")];
    let response = respond(&public, request("GET", "/health", NAME, &wrong)).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    for headers in [
        [("authorization", "Bearer the-key")],
        [("x-api-key", "the-key")],
    ] {
        let response = respond(&public, request("GET", "/health", NAME, &headers)).await;
        assert_eq!(response.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn s3_4_s3_22_routes_for_this_computer_refuse_it_with_a_bare_403() {
    let (_, public) = listeners(true);
    let key = ("authorization", "Bearer the-key");
    for (method, path, headers) in [
        ("GET", "/admin/config", vec![key]),
        ("POST", "/admin/identity", vec![key]),
        ("POST", "/shutdown", vec![key]),
        ("GET", "/auth?key=the-key", vec![key]),
        ("GET", "/admin/api-keys", vec![key]),
    ] {
        let response = respond(&public, request(method, path, NAME, &headers)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert!(body.is_empty(), "{method} {path}");
    }
}

#[tokio::test]
async fn s3_18_the_public_address_passes_the_cross_site_check_while_it_runs() {
    let origin = format!("https://{NAME}");
    let headers = [
        ("authorization", "Bearer the-key"),
        ("origin", origin.as_str()),
    ];
    let (main, public) = listeners(true);
    for served in [&main, &public] {
        let host = if served.listener == Listener::Main {
            "127.0.0.1:8081"
        } else {
            NAME
        };
        let response = respond(served, request("GET", "/v1/models", host, &headers)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
    }
    // The page's cookie never comes with it, even on the main listener.
    let cookie = cookie(&main).await;
    let page = [
        ("cookie", cookie.as_str()),
        ("sec-fetch-site", "same-origin"),
        ("origin", origin.as_str()),
    ];
    let response = respond(
        &main,
        request("GET", "/admin/status", "127.0.0.1:8081", &page),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    // Stopped, it is just another website.
    let (main, _) = listeners(false);
    let response = respond(
        &main,
        request("GET", "/v1/models", "127.0.0.1:8081", &headers),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn s3_22_without_the_key_every_path_and_method_is_refused_first() {
    let (_, public) = listeners(true);
    let listed = "http://app.example:3000";
    public.policy.allowed_sites.set(&[listed.to_owned()]);
    let preflight = [
        ("origin", listed),
        ("access-control-request-method", "POST"),
    ];
    // No key: 401 whatever the path, method or route, before the route is
    // looked for (the owner's rule: every request needs the key).
    for (n, (method, path, headers)) in [
        ("GET", "/no/such/path", vec![]),
        ("DELETE", "/v1/models", vec![]),
        ("OPTIONS", "/v1/chat/completions", preflight.to_vec()),
        ("OPTIONS", "/v1/models", vec![]),
        ("POST", "/admin/identity", vec![]),
        ("GET", "/auth?key=the-key", vec![]),
        ("GET", "/admin/config", vec![]),
    ]
    .into_iter()
    .enumerate()
    {
        // Each from a caller of its own, so none is locked (decision 620).
        let caller = format!("198.51.100.{n}");
        let headers = [headers.as_slice(), &[("cf-connecting-ip", caller.as_str())]].concat();
        let response = respond(&public, request(method, path, NAME, &headers)).await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
        assert!(
            !response
                .headers()
                .contains_key("access-control-allow-origin")
        );
    }
    // With it: the usual answers, and no preflight through it.
    let key = ("authorization", "Bearer the-key");
    for (method, path, headers, status) in [
        ("GET", "/no/such/path", vec![key], StatusCode::NOT_FOUND),
        (
            "DELETE",
            "/v1/models",
            vec![key],
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (
            "OPTIONS",
            "/v1/chat/completions",
            [preflight.as_slice(), &[key]].concat(),
            StatusCode::METHOD_NOT_ALLOWED,
        ),
    ] {
        let response = respond(&public, request(method, path, NAME, &headers)).await;
        assert_eq!(response.status(), status, "{method} {path}");
    }
}

/// `GET /v1/models` through `public` from `caller` with `key` (none when
/// empty).
async fn models_from(public: &Served, caller: &str, key: &str) -> axum::response::Response {
    let mut headers = vec![("cf-connecting-ip", caller)];
    let bearer = format!("Bearer {key}");
    if !key.is_empty() {
        headers.push(("authorization", bearer.as_str()));
    }
    respond(public, request("GET", "/v1/models", NAME, &headers)).await
}

#[tokio::test]
async fn d620_five_wrong_keys_lock_the_address_before_its_key_is_looked_at() {
    let (main, public) = listeners(true);
    for key in ["", "wrong", "", "wrong", "also-wrong"] {
        let response = models_from(&public, "203.0.113.7", key).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{key}");
    }
    for key in ["the-key", "wrong", ""] {
        let response = models_from(&public, "203.0.113.7", key).await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS, "{key}");
        let seconds: u64 = response.headers()["retry-after"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((59..=60).contains(&seconds), "{seconds}");
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert!(!response.headers().contains_key("www-authenticate"));
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"]["type"], "rate_limit_error");
        assert_eq!(body["error"]["code"], "too_many_wrong_keys");
        assert_eq!(
            body["error"]["message"],
            format!("Too many wrong API keys from your address: try again in {seconds} seconds.")
        );
    }
    // Another address, and the main listener, are unchanged.
    let response = models_from(&public, "198.51.100.4", "the-key").await;
    assert_eq!(response.status(), StatusCode::OK);
    for _ in 0..6 {
        let headers = [
            ("authorization", "Bearer wrong"),
            ("cf-connecting-ip", "198.51.100.9"),
        ];
        let response = respond(
            &main,
            request("GET", "/v1/models", "127.0.0.1:8081", &headers),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = models_from(&public, "198.51.100.9", "the-key").await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn d620_a_valid_key_resets_the_count_and_a_scope_refusal_is_not_a_failure() {
    use gateway_secrets::{KeyScope, NamedKeys};
    let scratch = crate::llama::scratch::Scratch::new("d620_scope_refusal_not_a_failure");
    let keys = NamedKeys::load(scratch.join("api-keys.toml"));
    let reader = keys.create("reader", KeyScope::Read, None).unwrap();
    let reader = format!("Bearer {}", reader.key.as_str());
    let state = Arc::new(super::tests::gate_with(8081, true, true, Arc::new(keys)));
    state.tunnel.running_for_tests(ADDRESS);
    let public = Served {
        policy: Arc::clone(&state.policy),
        state: Arc::clone(&state),
        table: real_table(),
        listener: Listener::Public,
    };
    let caller = ("cf-connecting-ip", "203.0.113.9");
    for _ in 0..3 {
        for _ in 0..4 {
            let response = models_from(&public, "203.0.113.9", "wrong").await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        let headers = [caller, ("authorization", reader.as_str())];
        let response = respond(
            &public,
            request("POST", "/admin/unload-model", NAME, &headers),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    for _ in 0..4 {
        let response = models_from(&public, "203.0.113.9", "wrong").await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = models_from(&public, "203.0.113.9", "the-key").await;
    assert_eq!(response.status(), StatusCode::OK);
    // Five wrong keys in a row still lock it.
    for _ in 0..5 {
        let response = models_from(&public, "203.0.113.9", "wrong").await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let response = models_from(&public, "203.0.113.9", "the-key").await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    // The reader's last use is saved in the background: wait for it before
    // the folder goes.
    assert!(state.named_keys().wait_for_saves(Duration::from_secs(10)));
}

#[tokio::test]
async fn d620_requests_naming_no_address_share_one_bucket() {
    let (_, public) = listeners(true);
    for headers in [
        vec![],
        vec![("cf-connecting-ip", "not an address")],
        vec![("authorization", "Bearer wrong")],
        vec![("cf-connecting-ip", "")],
        vec![("authorization", "Bearer wrong")],
    ] {
        let response = respond(&public, request("GET", "/v1/models", NAME, &headers)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
    let key = [("authorization", "Bearer the-key")];
    let response = respond(&public, request("GET", "/v1/models", NAME, &key)).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let response = models_from(&public, "198.51.100.4", "the-key").await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn d620_stopping_the_public_address_forgets_every_lock() {
    let (_, public) = listeners(true);
    for _ in 0..5 {
        models_from(&public, "203.0.113.7", "wrong").await;
    }
    let response = models_from(&public, "203.0.113.7", "the-key").await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    public.state.tunnel.stop();
    public.state.tunnel.running_for_tests(ADDRESS);
    let response = models_from(&public, "203.0.113.7", "the-key").await;
    assert_eq!(response.status(), StatusCode::OK);
}
