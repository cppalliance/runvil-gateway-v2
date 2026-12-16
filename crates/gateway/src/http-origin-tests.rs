//! The cross-site check through the real route table (S-3.18): a request
//! whose `Origin` is not the Gateway's own address is refused on every
//! route, whatever key or cookie it carries, before the route runs;
//! requests without `Origin` and the page's own requests are unaffected.

use super::Served;
use super::respond;
use super::tests::served;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use std::net::SocketAddr;
const HERE: &str = "127.0.0.1:5000";
const ELSEWHERE: &str = "192.168.1.20:5000";

/// `method path` from `peer` with `headers` (a `Host` naming this computer
/// unless `headers` has one) and `body`.
fn request(
    method: &str,
    path: &str,
    peer: &str,
    headers: &[(&str, &str)],
    body: &'static str,
) -> Request {
    let mut builder = Request::builder().method(method).uri(path);
    if !headers.iter().any(|(name, _)| *name == "host") {
        builder = builder.header("host", "127.0.0.1:8081");
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body)).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn json(response: Response) -> serde_json::Value {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&body).unwrap()
}

/// The cookie `/auth` sets with the right key, as `name=value`.
async fn signed_in(served: &Served) -> String {
    let response = respond(served, request("GET", "/auth?key=the-key", HERE, &[], "")).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let set = response.headers()["set-cookie"].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

/// One route of each kind: open, key or cookie, for this computer with the
/// key or cookie, the page's (no key from this computer), the sign-in link
/// (its own checks), and routes that change something.
const ROUTES: [(&str, &str, &str); 12] = [
    ("GET", "/health", ""),
    ("GET", "/v1/models", ""),
    ("GET", "/v1/models/", ""),
    ("GET", "/v1/models/org/name:Q4_K_M", ""),
    ("GET", "/admin/model-chat-template?model=m", ""),
    ("GET", "/admin/status", ""),
    ("GET", "/admin/system", ""),
    ("GET", "/config/", ""),
    ("GET", "/auth?key=the-key", ""),
    ("POST", "/admin/unload-model", r#"{"model": "m"}"#),
    (
        "POST",
        "/v1/chat/completions",
        r#"{"model": "m", "messages": []}"#,
    ),
    ("POST", "/shutdown", ""),
];

#[tokio::test]
async fn s3_18_a_request_from_another_website_is_refused_on_every_route_kind() {
    let served = served(true);
    let cookie = signed_in(&served).await;
    let credentials = [
        vec![],
        vec![("authorization", "Bearer the-key")],
        vec![("x-api-key", "the-key")],
        vec![
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "cross-site"),
        ],
        vec![
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "same-origin"),
        ],
    ];
    let origins = [
        "http://evil.example",
        "https://evil.example:8081",
        "null",
        "http://127.0.0.1:8082",
        "http://localhost:8081",
        "ftp://127.0.0.1:8081",
        "http://127.0.0.1:8081/",
        "",
    ];
    for (method, path, body) in ROUTES {
        for credential in &credentials {
            for origin in origins {
                // An empty origin is named as `""` (S-3.18, D-136).
                let named = if origin.is_empty() { "\"\"" } else { origin };
                let mut headers = credential.clone();
                headers.push(("origin", origin));
                headers.push(("content-type", "application/json"));
                let response = respond(&served, request(method, path, HERE, &headers, body)).await;
                assert_eq!(
                    response.status(),
                    StatusCode::FORBIDDEN,
                    "{method} {path} {headers:?}"
                );
                assert!(response.headers().get("www-authenticate").is_none());
                assert!(response.headers().get("set-cookie").is_none());
                assert_eq!(
                    json(response).await,
                    serde_json::json!({"error": {
                        "message": refused(named),
                        "type": "authentication_error",
                        "code": "origin_not_allowed",
                    }}),
                    "{method} {path} {headers:?}"
                );
            }
        }
    }
    // The route never ran: no stop was asked for.
    assert!(!*served.state.stop.watch().borrow());
}

#[tokio::test]
async fn s3_18_every_origin_header_must_be_the_gateway_s_own() {
    let served = served(true);
    let headers = [
        ("authorization", "Bearer the-key"),
        ("origin", "http://127.0.0.1:8081"),
        ("origin", "http://evil.example"),
    ];
    let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json(response).await["error"]["message"],
        refused("http://evil.example")
    );
}

#[tokio::test]
async fn s3_18_the_gateway_s_own_address_and_requests_without_origin_pass() {
    let served = served(true);
    let cookie = signed_in(&served).await;
    let bearer = ("authorization", "Bearer the-key");
    let page = [
        ("cookie", cookie.as_str()),
        ("sec-fetch-site", "same-origin"),
    ];
    for headers in [
        // Programs, curl, the Harness client and Workshop send no Origin.
        vec![bearer],
        vec![bearer, ("content-type", "application/json")],
        // The page itself, as the browser sends its calls.
        page.to_vec(),
        [&page[..], &[("origin", "http://127.0.0.1:8081")]].concat(),
        [&page[..], &[("origin", "https://127.0.0.1:8081")]].concat(),
        [&page[..], &[("origin", " HTTP://127.0.0.1:8081 ")]].concat(),
        vec![bearer, ("origin", "http://127.0.0.1:8081")],
    ] {
        let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
        assert_eq!(response.status(), StatusCode::OK, "{headers:?}");
    }
    // The page opened as localhost: its Host and Origin both say so.
    let headers = [
        ("host", "LocalHost:8081"),
        ("origin", "http://localhost:8081"),
    ];
    let response = respond(&served, request("GET", "/config/", HERE, &headers, "")).await;
    assert_eq!(response.status(), StatusCode::OK);
    // Without Origin, a keyless request is still judged by S-3.2.
    let response = respond(
        &served,
        request(
            "GET",
            "/config/",
            HERE,
            &[("sec-fetch-site", "cross-site")],
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn s3_18_earlier_answers_come_first() {
    let served = served(true);
    let evil = ("origin", "http://evil.example");
    // Another computer: the bare 403 of S-3.4.
    let response = respond(
        &served,
        request("GET", "/admin/system", ELSEWHERE, &[evil], ""),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()["content-length"], "0");
    // A path no route serves: 404; a method a path does not take,
    // `OPTIONS` included: 405.
    let response = respond(&served, request("GET", "/nope", HERE, &[evil], "")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    for method in ["OPTIONS", "DELETE"] {
        let response = respond(&served, request(method, "/v1/models", HERE, &[evil], "")).await;
        assert_eq!(
            response.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{method}"
        );
    }
    // A wrong Host: the bare 403 of S-3.5.
    let response = respond(
        &served,
        request(
            "GET",
            "/health",
            HERE,
            &[("host", "evil.example:8081"), evil],
            "",
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()["content-length"], "0");
}

/// S-3.18's refusal of `named`, which names the allow-list (S-3.19).
pub(super) fn refused(named: &str) -> String {
    format!(
        "Requests from {named} are not allowed: add it to server.cors_origins to let that website call the Gateway."
    )
}

/// A Gateway whose allow-list holds `listed`.
fn listing(listed: &[&str]) -> Served {
    let served = served(true);
    let listed: Vec<String> = listed.iter().map(|&origin| origin.to_owned()).collect();
    served.policy.allowed_sites.set(&listed);
    served
}

const APP: &str = "http://app.example:3000";

#[tokio::test]
async fn s3_19_a_listed_website_passes_and_gets_its_own_origin_back() {
    let served = listing(&[APP, "https://Other.Example"]);
    let bearer = ("authorization", "Bearer the-key");
    for (origin, path) in [
        (APP, "/admin/status"),
        ("HTTP://APP.EXAMPLE:3000", "/v1/models"),
        ("https://other.example", "/health"),
    ] {
        let headers = [bearer, ("origin", origin)];
        let response = respond(&served, request("GET", path, HERE, &headers, "")).await;
        assert_eq!(response.status(), StatusCode::OK, "{origin} {path}");
        // Its origin as the browser sent it, which the browser compares.
        let found = response.headers();
        assert_eq!(found["access-control-allow-origin"], origin);
        assert_eq!(found["vary"], "Origin");
        assert!(found.get("access-control-allow-credentials").is_none());
    }
    // A refusal for a listed site carries its origin too, so it can read
    // why.
    let site = [("origin", APP)];
    let response = respond(&served, request("GET", "/admin/status", HERE, &site, "")).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()["access-control-allow-origin"], APP);
}

#[tokio::test]
async fn s3_19_s3_18_an_unlisted_null_or_empty_origin_is_refused_naming_the_list() {
    let served = listing(&[APP, "http://plain.example"]);
    let bearer = ("authorization", "Bearer the-key");
    for (origin, named) in [
        ("http://evil.example", "http://evil.example"),
        ("http://app.example", "http://app.example"),
        ("https://app.example:3000", "https://app.example:3000"),
        ("http://app.example:3000/", "http://app.example:3000/"),
        // A default port written out is not the same as none.
        ("http://plain.example:80", "http://plain.example:80"),
        ("null", "null"),
        ("", "\"\""),
    ] {
        let headers = [bearer, ("origin", origin)];
        let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{origin}");
        let found = response.headers();
        assert!(found.get("access-control-allow-origin").is_none());
        assert_eq!(
            json(response).await,
            serde_json::json!({"error": {
                "message": refused(named),
                "type": "authentication_error",
                "code": "origin_not_allowed",
            }}),
            "{origin}"
        );
    }
    // A listed origin beside an unlisted one: the unlisted one is named.
    let headers = [bearer, ("origin", APP), ("origin", "http://evil.example")];
    let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        json(response).await["error"]["message"],
        refused("http://evil.example")
    );
}

#[tokio::test]
async fn s3_19_keyless_trust_and_the_cookie_never_apply_to_a_listed_site() {
    let served = listing(&[APP]);
    let cookie = signed_in(&served).await;
    let site = ("origin", APP);
    for fetch_site in ["same-origin", "none", "cross-site"] {
        let page = [
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", fetch_site),
            site,
        ];
        for path in ["/admin/status", "/admin/system", "/admin/logs"] {
            let response = respond(&served, request("GET", path, HERE, &page, "")).await;
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "{path} {fetch_site}"
            );
        }
    }
    // Keyless from this computer, on the routes loopback trust opens.
    for path in ["/v1/models", "/config/"] {
        for headers in [vec![site], vec![site, ("sec-fetch-site", "same-origin")]] {
            let response = respond(&served, request("GET", path, HERE, &headers, "")).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(
                json(response).await["error"]["message"],
                "An API key is required: browser requests from other sites need a key.",
                "{path}"
            );
        }
        // With the key it is served.
        let headers = [site, ("authorization", "Bearer the-key")];
        let response = respond(&served, request("GET", path, HERE, &headers, "")).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    // The Gateway's own address stays its own even when listed: the page
    // keeps its cookie and trust.
    let served = listing(&["http://127.0.0.1:8081"]);
    let cookie = signed_in(&served).await;
    let page = [
        ("cookie", cookie.as_str()),
        ("sec-fetch-site", "same-origin"),
        ("origin", "http://127.0.0.1:8081"),
    ];
    let response = respond(&served, request("GET", "/admin/status", HERE, &page, "")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let own = [("origin", "http://127.0.0.1:8081")];
    let response = respond(&served, request("GET", "/v1/models", HERE, &own, "")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("access-control-allow-origin")
            .is_none()
    );
}

#[tokio::test]
async fn s3_19_a_preflight_from_a_listed_site_answers_204() {
    let served = listing(&[APP]);
    let site = ("origin", APP);
    let asks = [
        vec![site],
        vec![
            site,
            ("access-control-request-method", "POST"),
            (
                "access-control-request-headers",
                "authorization, content-type",
            ),
        ],
    ];
    for path in [
        "/v1/chat/completions",
        "/v1/models",
        "/admin/system",
        "/health",
    ] {
        for headers in &asks {
            let response = respond(&served, request("OPTIONS", path, HERE, headers, "")).await;
            assert_eq!(response.status(), StatusCode::NO_CONTENT, "{path}");
            let found = response.headers();
            assert_eq!(found["access-control-allow-origin"], APP);
            let methods = "GET, POST, PUT, DELETE";
            assert_eq!(found["access-control-allow-methods"], methods);
            let allowed = "Authorization, Content-Type, x-api-key, X-Runvil-HF-Token";
            assert_eq!(found["access-control-allow-headers"], allowed);
            assert_eq!(found["access-control-max-age"], "600");
            assert_eq!(found["vary"], "Origin");
            assert!(found.get("access-control-allow-credentials").is_none());
        }
    }
    // Not listed, or no Origin at all: 405 as before (S-3.12); a path no
    // route serves: 404.
    for headers in [vec![], vec![("origin", "http://evil.example")]] {
        let response = respond(
            &served,
            request("OPTIONS", "/v1/models", HERE, &headers, ""),
        )
        .await;
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
        let found = response.headers();
        assert!(found.get("access-control-allow-origin").is_none());
    }
    let response = respond(&served, request("OPTIONS", "/nope", HERE, &[site], "")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    // A route for this computer only stays so (S-3.4): another computer
    // gets the bare 403, preflight or not.
    for method in ["OPTIONS", "GET"] {
        let headers = [site, ("authorization", "Bearer the-key")];
        let response = respond(
            &served,
            request(method, "/admin/system", ELSEWHERE, &headers, ""),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method}");
        assert_eq!(response.headers()["content-length"], "0");
    }
}

#[tokio::test]
async fn s3_19_the_list_is_replaced_at_once_when_set() {
    let served = listing(&[APP]);
    let headers = [("authorization", "Bearer the-key"), ("origin", APP)];
    let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
    assert_eq!(response.status(), StatusCode::OK);
    served.policy.allowed_sites.set(&[]);
    let response = respond(&served, request("GET", "/admin/status", HERE, &headers, "")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
