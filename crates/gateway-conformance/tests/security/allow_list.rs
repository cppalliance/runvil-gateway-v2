//! Allowing chosen websites, from outside (S-3.19, S-3.18): a website put
//! on `[server] cors_origins` is let through only once the change is
//! applied; its replies then carry its own origin in
//! `Access-Control-Allow-Origin` with `Vary: Origin`, and its preflight
//! `OPTIONS` answers 204 with S-3.19's headers. It must send the key:
//! keyless trust and the sign-in cookie never apply to it. Other websites
//! stay refused, named with the setting. That a route for this computer
//! only still refuses another computer is tested inside only
//! (`http-origin-tests.rs`): an outside test would listen where other
//! computers can reach it.

use gateway_conformance::discovery::Discovery;
use gateway_conformance::http::{RawConnection, RawResponse};
use serde_json::{Value, json};

use super::tests::{cookie, finish, send, start};

const APP: &str = "http://app.example:3000";

/// The settings' revision now (E-1.1).
fn revision(found: &Discovery) -> String {
    let answer = send(
        found,
        "GET",
        "/admin/config-dirty",
        &[&found.bearer()],
        None,
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// `method path` with the key and a JSON `body`, at the revision now.
fn write(found: &Discovery, method: &str, path: &str, body: &Value) -> RawResponse {
    let path = format!("{path}?revision={}", revision(found));
    let headers = [found.bearer(), "Content-Type: application/json".to_owned()];
    let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
    send(found, method, &path, &headers, Some(&body.to_string()))
}

/// Applies the staged changes (S-2.9).
fn apply(found: &Discovery) -> RawResponse {
    let path = format!("/admin/config-apply?revision={}", revision(found));
    send(
        found,
        "POST",
        &path,
        &[&found.bearer(), "Content-Length: 0"],
        None,
    )
}

/// The head of the answer to `OPTIONS path` with `headers`: a 204 has
/// no body, and so no `Content-Length` to read one by.
fn preflight(found: &Discovery, path: &str, headers: &[&str]) -> RawResponse {
    let port = found.port;
    let mut text =
        format!("OPTIONS {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    let mut connection = RawConnection::open(port).unwrap();
    connection.send(&text).unwrap();
    let head = connection.read_head().unwrap();
    assert_eq!(head.header("transfer-encoding"), None);
    assert!(matches!(head.header("content-length"), None | Some("0")));
    head
}

/// `GET path` with the key and `Origin: origin`.
fn from_site(found: &Discovery, path: &str, origin: &str) -> RawResponse {
    let origin = format!("Origin: {origin}");
    send(found, "GET", path, &[&found.bearer(), &origin], None)
}

#[test]
fn s3_19_a_listed_website_is_let_through_after_apply_with_its_headers() {
    let (home, gateway, found) = start("s3_19_a_listed_website_is_let_through_after_apply");
    let refusal = json!({"error": {
        "message": format!("Requests from {APP} are not allowed: add it to server.cors_origins to let that website call the Gateway."),
        "type": "authentication_error",
        "code": "origin_not_allowed",
    }});
    let before = from_site(&found, "/admin/status", APP);
    assert_eq!(before.status, 403);
    assert_eq!(before.json().unwrap(), refusal);
    // Staged: nothing changes yet.
    let staged = write(
        &found,
        "PATCH",
        "/admin/settings/server",
        &json!({"cors_origins": [APP]}),
    );
    assert_eq!(staged.status, 200, "{}", staged.text());
    let pending = from_site(&found, "/admin/status", APP);
    assert_eq!(pending.status, 403);
    assert_eq!(pending.json().unwrap(), refusal);
    // Applied: it takes effect at once, without a restart.
    let applied = apply(&found);
    assert_eq!(applied.status, 200, "{}", applied.text());
    assert_eq!(applied.json().unwrap()["restart_required"], false);
    for path in ["/admin/status", "/v1/models", "/health", "/admin/system"] {
        let answer = from_site(&found, path, APP);
        assert_eq!(answer.status, 200, "{path}: {}", answer.text());
        assert_eq!(answer.header("access-control-allow-origin"), Some(APP));
        assert_eq!(answer.header("vary"), Some("Origin"));
        assert_eq!(answer.header("access-control-allow-credentials"), None);
    }
    // Its preflight, as a browser sends it before a chat.
    let site = format!("Origin: {APP}");
    let asking = [
        site.as_str(),
        "Access-Control-Request-Method: POST",
        "Access-Control-Request-Headers: authorization, content-type",
    ];
    for path in ["/v1/chat/completions", "/admin/system"] {
        let preflight = preflight(&found, path, &asking);
        assert_eq!(preflight.status, 204, "{path}: {:?}", preflight.headers);
        for (name, value) in [
            ("access-control-allow-origin", APP),
            ("access-control-allow-methods", "GET, POST, PUT, DELETE"),
            (
                "access-control-allow-headers",
                "Authorization, Content-Type, x-api-key, X-Runvil-HF-Token",
            ),
            ("access-control-max-age", "600"),
            ("vary", "Origin"),
        ] {
            assert_eq!(preflight.header(name), Some(value), "{path} {name}");
        }
        assert_eq!(preflight.header("access-control-allow-credentials"), None);
    }
    // Other websites: still refused, with no permission to read it.
    for origin in ["http://evil.example", "https://app.example:3000", "null"] {
        let answer = from_site(&found, "/admin/status", origin);
        assert_eq!(answer.status, 403, "{origin}");
        assert_eq!(answer.header("access-control-allow-origin"), None);
        let preflight = send(
            &found,
            "OPTIONS",
            "/v1/models",
            &[&format!("Origin: {origin}")],
            None,
        );
        assert_eq!(preflight.status, 405, "{origin}");
    }
    finish(home, gateway);
}

#[test]
fn s3_19_a_listed_website_must_send_the_key() {
    let (home, gateway, found) = start("s3_19_a_listed_website_must_send_the_key");
    let applied = write(
        &found,
        "PATCH",
        "/admin/settings/server",
        &json!({"cors_origins": [APP]}),
    );
    assert_eq!(applied.status, 200, "{}", applied.text());
    let applied = apply(&found);
    assert_eq!(applied.status, 200, "{}", applied.text());
    let site = format!("Origin: {APP}");
    // Keyless from this computer, on the routes loopback trust opens.
    for path in ["/v1/models", "/config/"] {
        let answer = send(&found, "GET", path, &[&site], None);
        assert_eq!(answer.status, 401, "{path}: {}", answer.text());
        assert_eq!(
            answer.json().unwrap()["error"]["message"],
            "An API key is required: browser requests from other sites need a key."
        );
        // Its refusals carry its origin, never a permission for credentials.
        assert_eq!(answer.header("access-control-allow-origin"), Some(APP));
        assert_eq!(answer.header("access-control-allow-credentials"), None);
    }
    // The sign-in cookie, whatever the browser says of the request.
    let cookie = cookie(&found);
    for fetch_site in ["same-origin", "none", "same-site"] {
        let fetch = format!("Sec-Fetch-Site: {fetch_site}");
        let answer = send(
            &found,
            "GET",
            "/admin/status",
            &[&cookie, &fetch, &site],
            None,
        );
        assert_eq!(answer.status, 401, "{fetch_site}: {}", answer.text());
        assert_eq!(answer.header("access-control-allow-credentials"), None);
    }
    // The page itself keeps working beside it.
    let own = format!("Origin: http://127.0.0.1:{}", found.port);
    let page = [cookie.as_str(), "Sec-Fetch-Site: same-origin", own.as_str()];
    let answer = send(&found, "GET", "/admin/status", &page, None);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("access-control-allow-origin"), None);
    finish(home, gateway);
}
