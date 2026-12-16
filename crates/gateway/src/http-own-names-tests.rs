//! Which names earn trust where the `Host` check does not apply (D-137,
//! S-3.2, S-3.5, S-3.18): the main listener bound to an address other
//! computers reach (here: the `Host` check off, as for `bind = "0.0.0.0"`),
//! and the home-network listener (S-2.28). A `Host` names this computer
//! only when it is `127.0.0.1`, `[::1]`, `localhost` or the address the
//! request arrived at, with the listener's port. Any other `Host` is still
//! served (C-1.5), but never makes an `Origin` the Gateway's own and never
//! lets a request in without a key. The caller is on this computer, as when
//! a website's own name is pointed at this computer (DNS rebinding).
//!
//! Tested inside only: an outside test would have to listen where other
//! computers can reach it, which could make Windows ask about its firewall.
//! On loopback, where the `Host` check refuses
//! every other name, nothing changes; the outside tests check that.

use super::Listener;
use super::Served;
use super::host::Arrived;
use super::respond;
use super::tests::gate;
use super::tests::real_table;
use super::tests::served;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use std::net::SocketAddr;
use std::sync::Arc;
/// A program on this computer.
const HERE: &str = "127.0.0.1:5000";
/// The address the main listener was reached at.
const ARRIVED: &str = "192.168.1.5:8081";
const KEY: (&str, &str) = ("authorization", "Bearer the-key");
const OTHER_SITES: &str = "An API key is required: browser requests from other sites need a key.";

/// The `Host`s that name this computer, reached at [`ARRIVED`].
const OWN: [&str; 5] = [
    "127.0.0.1:8081",
    "localhost:8081",
    "LocalHost:8081",
    "[::1]:8081",
    "192.168.1.5:8081",
];

/// `Host`s that do not, reached at [`ARRIVED`].
const FOREIGN: [&str; 20] = [
    "evil.example:8081",
    "rebind.evil.example:8081",
    "localhost.evil.example:8081",
    "localhost.:8081",
    "192.168.1.5.:8081",
    "LOCALHOST.:8081",
    "127.0.0.1",
    "localhost",
    "[::1]",
    "192.168.1.5",
    "127.0.0.1:8082",
    "192.168.1.5:8090",
    "192.168.1.6:8081",
    "192.168.001.005:8081",
    "127.1:8081",
    "2130706433:8081",
    "[::2]:8081",
    "0.0.0.0:8081",
    "::1:8081",
    "",
];

/// The main listener bound off loopback.
fn off_loopback() -> Served {
    served(false)
}

/// `method path` from `peer`, arrived at `arrived`, naming `host` when
/// given, with `headers` and `body`.
fn request(
    (method, path): (&str, &str),
    (peer, arrived): (&str, &str),
    host: Option<&str>,
    headers: &[(&str, &str)],
    body: &'static str,
) -> Request {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(host) = host {
        builder = builder.header("host", host);
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body)).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    let arrived: SocketAddr = arrived.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request.extensions_mut().insert(Arrived(arrived));
    request
}

/// `method path` from a program here, through the main listener reached at
/// [`ARRIVED`], naming `host`.
async fn here(
    served: &Served,
    (method, path): (&str, &str),
    host: &str,
    headers: &[(&str, &str)],
) -> Response {
    let body = if method == "POST" {
        r#"{"model": "nothing-here", "messages": []}"#
    } else {
        ""
    };
    let mut headers = headers.to_vec();
    if method == "POST" {
        headers.push(("content-type", "application/json"));
    }
    respond(
        served,
        request((method, path), (HERE, ARRIVED), Some(host), &headers, body),
    )
    .await
}

async fn message(response: Response) -> Option<String> {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).ok()?;
    value["error"]["message"].as_str().map(str::to_owned)
}

/// The routes a program on this computer may use without a key, as far as
/// they are built: model chat, the model list and the page.
const KEYLESS: [(&str, &str); 4] = [
    ("GET", "/v1/models"),
    ("POST", "/v1/chat/completions"),
    ("GET", "/config/"),
    ("GET", "/config/app.js"),
];

#[tokio::test]
async fn s3_2_s3_5_off_loopback_this_computer_s_names_let_a_program_in_without_a_key() {
    let served = off_loopback();
    for host in OWN {
        let origin = format!("http://{host}");
        let secure = format!("https://{}", host.to_ascii_lowercase());
        for headers in [
            vec![],
            vec![("sec-fetch-site", "same-origin")],
            vec![("origin", origin.as_str())],
            vec![("origin", secure.as_str())],
        ] {
            for route in KEYLESS {
                let response = here(&served, route, host, &headers).await;
                let expected = if route.0 == "POST" {
                    // Exact names only (S-3.2): no such model.
                    StatusCode::NOT_FOUND
                } else {
                    StatusCode::OK
                };
                assert_eq!(response.status(), expected, "{route:?} {host} {headers:?}");
            }
        }
    }
}

#[tokio::test]
async fn s3_2_s3_5_off_loopback_other_names_never_let_a_program_in_without_a_key() {
    let served = off_loopback();
    for host in FOREIGN {
        // Not refused for its name (C-1.5): open routes and the key work.
        let health = here(&served, ("GET", "/health"), host, &[]).await;
        assert_eq!(health.status(), StatusCode::OK, "{host}");
        for route in [("GET", "/v1/models"), ("GET", "/admin/status")] {
            let keyed = here(&served, route, host, &[KEY]).await;
            assert_eq!(keyed.status(), StatusCode::OK, "{route:?} {host}");
        }
        let auth = here(&served, ("GET", "/auth?key=the-key"), host, &[]).await;
        assert_eq!(auth.status(), StatusCode::FOUND, "{host}");
        // But nothing comes in without the key.
        for route in KEYLESS {
            for headers in [&[][..], &[("sec-fetch-site", "none")][..]] {
                let response = here(&served, route, host, headers).await;
                assert_eq!(
                    response.status(),
                    StatusCode::UNAUTHORIZED,
                    "{route:?} {host}"
                );
                assert_eq!(response.headers()["www-authenticate"], "Bearer");
                assert_eq!(
                    message(response).await.as_deref(),
                    Some(OTHER_SITES),
                    "{route:?} {host}"
                );
            }
        }
    }
    // No `Host` at all, two of them, or an absolute target naming another.
    let requests = [
        request(("GET", "/v1/models"), (HERE, ARRIVED), None, &[], ""),
        request(
            ("GET", "/v1/models"),
            (HERE, ARRIVED),
            Some("127.0.0.1:8081"),
            &[("host", "evil.example:8081")],
            "",
        ),
        request(
            ("GET", "http://evil.example:8081/v1/models"),
            (HERE, ARRIVED),
            Some("127.0.0.1:8081"),
            &[],
            "",
        ),
    ];
    for request in requests {
        let response = respond(&served, request).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(message(response).await.as_deref(), Some(OTHER_SITES));
    }
}

/// The sign-in cookie, as `name=value`.
async fn signed_in(served: &Served) -> String {
    let response = here(served, ("GET", "/auth?key=the-key"), "127.0.0.1:8081", &[]).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let set = response.headers()["set-cookie"].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn s3_18_off_loopback_an_origin_matching_a_foreign_host_is_refused_on_every_route_kind() {
    let served = off_loopback();
    let cookie = signed_in(&served).await;
    let credentials = [
        vec![],
        vec![KEY],
        vec![("x-api-key", "the-key")],
        vec![
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "same-origin"),
        ],
    ];
    // One route of each kind: open, the model list and chat, key or
    // cookie, this computer only, the page, the sign-in link, and routes
    // that change something.
    let routes = [
        ("GET", "/health"),
        ("GET", "/v1/models"),
        ("POST", "/v1/chat/completions"),
        ("GET", "/admin/status"),
        ("GET", "/admin/system"),
        ("GET", "/config/"),
        ("GET", "/auth?key=the-key"),
        ("POST", "/admin/unload-model"),
        ("POST", "/shutdown"),
    ];
    for host in ["evil.example:8081", "192.168.1.6:8081", "localhost.:8081"] {
        for scheme in ["http", "https"] {
            let origin = format!("{scheme}://{host}");
            for route in routes {
                for credential in &credentials {
                    let mut headers = credential.clone();
                    headers.push(("origin", origin.as_str()));
                    let response = here(&served, route, host, &headers).await;
                    assert_eq!(
                        response.status(),
                        StatusCode::FORBIDDEN,
                        "{route:?} {headers:?}"
                    );
                    assert!(response.headers().get("set-cookie").is_none());
                    assert_eq!(
                        message(response).await,
                        Some(super::origin_tests::refused(&origin)),
                        "{route:?} {headers:?}"
                    );
                }
            }
        }
    }
    // The route never ran: no stop was asked for.
    assert!(!*served.state.stop.watch().borrow());
}

#[tokio::test]
async fn s3_18_off_loopback_this_computer_s_names_are_the_gateway_s_own_origin() {
    let served = off_loopback();
    let cookie = signed_in(&served).await;
    for host in OWN {
        let origin = format!("http://{host}");
        for credential in [
            vec![KEY],
            vec![
                ("cookie", cookie.as_str()),
                ("sec-fetch-site", "same-origin"),
            ],
        ] {
            let mut headers = credential.clone();
            headers.push(("origin", origin.as_str()));
            let response = here(&served, ("GET", "/admin/status"), host, &headers).await;
            assert_eq!(response.status(), StatusCode::OK, "{headers:?}");
        }
    }
    // The origin must still be exactly the `Host`.
    let mixed = [KEY, ("origin", "http://127.0.0.1:8081")];
    let response = here(&served, ("GET", "/admin/status"), "localhost:8081", &mixed).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn s2_28_s3_18_through_the_home_network_listener_only_this_computer_s_names_are_its_own_origin()
 {
    let state = Arc::new(gate(true));
    let served = Served {
        policy: Arc::clone(&state.policy),
        state,
        table: real_table(),
        listener: Listener::HomeNetwork,
    };
    // From another computer, reached at this computer's home address.
    let get = |host: &str, origin: &str| {
        request(
            ("GET", "/v1/models"),
            ("192.168.1.20:5000", "192.168.1.5:8090"),
            Some(host),
            &[KEY, ("origin", origin)],
            "",
        )
    };
    // Its own port, not the main listener's.
    for host in ["192.168.1.5:8090", "127.0.0.1:8090", "localhost:8090"] {
        let response = respond(&served, get(host, &format!("http://{host}"))).await;
        assert_eq!(response.status(), StatusCode::OK, "{host}");
    }
    for host in [
        "my-pc.home:8090",
        "evil.example:8090",
        "192.168.1.5:8081",
        "192.168.1.6:8090",
    ] {
        let origin = format!("http://{host}");
        let response = respond(&served, get(host, &origin)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{host}");
        assert_eq!(
            message(response).await,
            Some(super::origin_tests::refused(&origin))
        );
    }
}

#[tokio::test]
async fn s3_5_s3_2_on_loopback_the_address_a_request_arrived_at_changes_nothing() {
    let served = served(true);
    let at = "127.0.0.1:8081";
    for host in ["127.0.0.1:8081", "localhost:8081", "[::1]:8081"] {
        let origin = format!("http://{host}");
        let headers = [("origin", origin.as_str())];
        let list = request(("GET", "/v1/models"), (HERE, at), Some(host), &headers, "");
        assert_eq!(
            respond(&served, list).await.status(),
            StatusCode::OK,
            "{host}"
        );
    }
    // Every other name is refused before anything else (S-3.5).
    for host in ["127.0.0.2:8081", "evil.example:8081", "localhost.:8081"] {
        let health = request(("GET", "/health"), (HERE, at), Some(host), &[], "");
        let response = respond(&served, health).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{host}");
        assert_eq!(response.headers()["content-length"], "0");
    }
}
