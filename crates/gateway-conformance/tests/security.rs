//! The owner's security checks of milestone 8.1, from outside: every route
//! that changes something refuses the sign-in cookie unless the browser
//! says the request came from the page itself (S-3.3) and refuses keyless
//! requests from other sites (S-3.2, S-3.6; since sprint 9 with S-3.18's
//! 403); a body marked as another type
//! than JSON is refused with 415 while a body with no type, or Workshop's
//! `application/json`, is read; and a
//! client that stops half-way through its request's headers is cut off
//! after 120 seconds, while a kept-alive connection left idle longer than
//! Workshop's client keeps one is still served.
//! The cross-site check for every request (S-3.18) is in
//! `security/cross_site.rs`; the public address (S-3.21, S-3.22) in
//! `security/public_address.rs`, `security/public_download.rs`,
//! `security/public_requests.rs` and `security/public_turn_on.rs`, and the
//! wrong-key slow-down through it (the owner's decision 620) in
//! `security/public_tries.rs`.

#[cfg(test)]
#[path = "security/changing.rs"]
mod changing;

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::io::{ErrorKind, Read as _, Write as _};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::time::{Duration, Instant};

    use gateway_conformance::discovery::{Discovery, start_live};
    use gateway_conformance::http::{RawConnection, RawResponse, exchange, request};
    use gateway_conformance::{GatewayCommand, RunningGateway, TestHome};
    use serde_json::json;

    pub(super) fn start(test: &str) -> (TestHome, RunningGateway, Discovery) {
        let home = TestHome::new(test).unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        (home, gateway, found)
    }

    pub(super) fn finish(home: TestHome, gateway: RunningGateway) {
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    /// The sign-in cookie `/auth` sets, as a `Cookie:` header.
    pub(super) fn cookie(found: &Discovery) -> String {
        let path = format!("/auth?key={}", found.api_key);
        let answer = request(found.port, "GET", &path, &[]).unwrap();
        assert_eq!(answer.status, 302);
        let set = answer.header("set-cookie").unwrap();
        format!("Cookie: {}", set.split(';').next().unwrap())
    }

    /// `method path` with `headers` and, when given, `body` (with its
    /// `Content-Length`, and no `Content-Type` unless `headers` has one).
    pub(super) fn send(
        found: &Discovery,
        method: &str,
        path: &str,
        headers: &[&str],
        body: Option<&str>,
    ) -> RawResponse {
        let port = found.port;
        let mut text =
            format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
        for header in headers {
            text.push_str(header);
            text.push_str("\r\n");
        }
        if let Some(body) = body {
            write!(text, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        } else {
            text.push_str("\r\n");
        }
        exchange(port, &text).unwrap()
    }

    pub(super) use super::changing::CHANGING;

    /// Checks nothing was started or stopped: the Gateway still answers,
    /// has no download and no staged settings edit.
    pub(super) fn nothing_changed(found: &Discovery) {
        assert_eq!(
            request(found.port, "GET", "/health", &[]).unwrap().status,
            200
        );
        let downloads = request(found.port, "GET", "/admin/downloads", &[&found.bearer()]).unwrap();
        assert_eq!(downloads.json().unwrap(), json!({"downloads": []}));
        // No settings edit was staged (S-2.7).
        let dirty = request(found.port, "GET", "/admin/config-dirty", &[&found.bearer()]).unwrap();
        assert_eq!(dirty.json().unwrap()["dirty"], false);
    }

    #[test]
    fn s3_3_s3_6_every_route_that_changes_something_refuses_the_cookie_from_another_site() {
        let (home, gateway, found) =
            start("s3_3_s3_6_every_route_that_changes_something_refuses_the_cookie");
        let cookie = cookie(&found);
        for (method, path, body) in CHANGING {
            for site in [
                Some("Sec-Fetch-Site: cross-site"),
                Some("Sec-Fetch-Site: same-site"),
                None,
            ] {
                // A browser's form posts text; a script may say JSON.
                for kind in ["Content-Type: text/plain", "Content-Type: application/json"] {
                    let mut headers = vec![cookie.as_str()];
                    headers.extend(site);
                    if body.is_some() {
                        headers.push(kind);
                    }
                    let answer = send(&found, method, path, &headers, body);
                    // The cookie is ignored, and the request is judged as
                    // one with no key (S-3.2): a program on this computer
                    // may chat with a local model, nothing more.
                    let message = if site.is_some() {
                        "An API key is required: cross-site browser requests need a key."
                    } else if path == "/v1/chat/completions" {
                        assert_ne!(answer.status, 401, "{headers:?}");
                        continue;
                    } else {
                        "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray."
                    };
                    assert_eq!(answer.status, 401, "{method} {path} {headers:?}");
                    assert_eq!(
                        answer.json().unwrap()["error"]["message"],
                        message,
                        "{method} {path} {headers:?}"
                    );
                }
            }
        }
        nothing_changed(&found);
        // From the page itself the cookie counts.
        let answer = send(
            &found,
            "POST",
            "/admin/library/remove-preview",
            &[
                &cookie,
                "Sec-Fetch-Site: same-origin",
                "Content-Type: application/json",
            ],
            Some(r#"{"repo": "org/repo"}"#),
        );
        assert_ne!(answer.status, 401, "{}", answer.text());
        finish(home, gateway);
    }

    #[test]
    fn s3_2_s3_6_s3_18_a_keyless_request_from_another_site_changes_nothing() {
        let (home, gateway, found) =
            start("s3_2_s3_6_s3_18_a_keyless_request_from_another_site_changes_nothing");
        for (method, path, body) in CHANGING {
            for headers in [
                &["Origin: http://evil.example"][..],
                &["Origin: http://evil.example", "Sec-Fetch-Site: cross-site"][..],
                &["Origin: http://evil.example", "Content-Type: text/plain"][..],
            ] {
                // S-3.18 refuses another website's Origin first (403); it
                // was S-3.2's 401 before S-3.18 was built.
                let answer = send(&found, method, path, headers, body);
                assert_eq!(answer.status, 403, "{method} {path} {headers:?}");
                assert_eq!(
                    answer.json().unwrap()["error"]["code"],
                    "origin_not_allowed"
                );
            }
            // Without an Origin, a browser's cross-site request is still
            // refused by S-3.2.
            let headers = ["Sec-Fetch-Site: cross-site"];
            let answer = send(&found, method, path, &headers, body);
            assert_eq!(answer.status, 401, "{method} {path}");
            assert_eq!(
                answer.json().unwrap()["error"]["type"],
                "authentication_error"
            );
        }
        nothing_changed(&found);
        finish(home, gateway);
    }

    #[test]
    fn a_body_marked_as_another_type_than_json_is_refused_with_the_key_or_the_cookie() {
        let (home, gateway, found) = start("a_body_marked_as_another_type_than_json_is_refused");
        let cookie = cookie(&found);
        let bearer = found.bearer();
        let credentials = [
            vec![bearer.as_str()],
            vec![cookie.as_str(), "Sec-Fetch-Site: same-origin"],
        ];
        let routes = [
            ("/admin/unload-model", r#"{"model": "m"}"#),
            ("/admin/library/remove-preview", r#"{"repo": "org/repo"}"#),
            ("/v1/chat/completions", r#"{"model": "m", "messages": []}"#),
        ];
        for (path, body) in routes {
            for credential in &credentials {
                for kind in [
                    "Content-Type: text/plain",
                    "Content-Type: text/plain;charset=UTF-8",
                    "Content-Type: application/x-www-form-urlencoded",
                    "Content-Type: multipart/form-data; boundary=x",
                ] {
                    let mut headers = credential.clone();
                    headers.push(kind);
                    let answer = send(&found, "POST", path, &headers, Some(body));
                    assert_eq!(answer.status, 415, "{path} {headers:?}");
                    assert_eq!(answer.header("content-type"), Some("application/json"));
                    assert_eq!(
                        answer.json().unwrap(),
                        json!({"error": {
                            "message": "the request body must be JSON: send it with Content-Type: application/json",
                            "type": "invalid_request_error",
                            "code": "unsupported_media_type",
                        }}),
                        "{path} {headers:?}"
                    );
                }
                for kind in [
                    None,
                    Some("Content-Type: application/json"),
                    Some("Content-Type: application/json; charset=utf-8"),
                    Some("Content-Type: Application/JSON;Charset=UTF-8"),
                ] {
                    let mut headers = credential.clone();
                    headers.extend(kind);
                    let answer = send(&found, "POST", path, &headers, Some(body));
                    assert!(
                        ![401, 415].contains(&answer.status),
                        "{path} {headers:?}: {} {}",
                        answer.status,
                        answer.text()
                    );
                    answer.json().unwrap();
                }
            }
        }
        finish(home, gateway);
    }

    /// How long the Gateway gives a client to send a request's headers,
    /// which is also how long it keeps an idle connection open
    const HEAD_LIMIT: Duration = Duration::from_secs(120);

    /// How long Workshop's client keeps an idle connection for its next
    /// request; the Gateway must not close one sooner.
    const WORKSHOP_IDLE: Duration = Duration::from_secs(90);

    /// A slow test (about two minutes, the real limit): nextest gives it
    /// more time (.config/nextest.toml).
    #[test]
    fn a_client_that_stops_half_way_through_its_headers_is_cut_off() {
        let (home, gateway, found) = start("a_client_that_stops_half_way_through_its_headers");
        // A kept-alive connection, used once and then left idle.
        let get = format!(
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
            found.port
        );
        let mut idle = RawConnection::open(found.port).unwrap();
        idle.send(&get).unwrap();
        assert_eq!(idle.read_response().unwrap().status, 200);
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, found.port));
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(HEAD_LIMIT + Duration::from_secs(60)))
            .unwrap();
        let started = Instant::now();
        write!(
            stream,
            "POST /admin/unload-model HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Ty",
            found.port
        )
        .unwrap();
        stream.flush().unwrap();
        // Idle a little longer than Workshop's client keeps a connection:
        // still served.
        std::thread::sleep(WORKSHOP_IDLE + Duration::from_secs(5));
        idle.send(&get).unwrap();
        assert_eq!(idle.read_response().unwrap().status, 200);
        let mut answer = Vec::new();
        let ended = loop {
            let mut chunk = [0u8; 1024];
            match stream.read(&mut chunk) {
                Ok(0) => break Ok(()),
                Ok(read) => answer.extend_from_slice(&chunk[..read]),
                Err(error) => break Err(error),
            }
        };
        let waited = started.elapsed();
        match ended {
            Ok(()) => {}
            Err(error) => assert!(
                matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ),
                "the connection was not closed: {error}"
            ),
        }
        assert!(
            waited + Duration::from_secs(10) >= HEAD_LIMIT
                && waited < HEAD_LIMIT + Duration::from_secs(30),
            "cut off after {waited:?}"
        );
        // Others are still served.
        assert_eq!(
            request(found.port, "GET", "/health", &[]).unwrap().status,
            200
        );
        finish(home, gateway);
    }
}

#[cfg(test)]
#[path = "security/cross_site.rs"]
mod cross_site;

#[cfg(test)]
#[path = "security/own_names.rs"]
mod own_names;

#[cfg(test)]
#[path = "security/headers.rs"]
mod headers;

#[cfg(test)]
#[path = "security/allow_list.rs"]
mod allow_list;

#[cfg(test)]
#[path = "security/named_keys.rs"]
mod named_keys;

#[cfg(test)]
#[path = "security/identity.rs"]
mod identity;

#[cfg(test)]
#[path = "security/provider.rs"]
mod provider;

#[cfg(test)]
#[path = "security/scopes.rs"]
mod scopes;

#[cfg(test)]
#[path = "security/stage_keys.rs"]
mod stage_keys;

#[cfg(test)]
#[path = "security/public_address.rs"]
mod public_address;

#[cfg(test)]
#[path = "security/public_download.rs"]
mod public_download;

#[cfg(test)]
#[path = "security/public_requests.rs"]
mod public_requests;

#[cfg(test)]
#[path = "security/public_turn_on.rs"]
mod public_turn_on;

#[cfg(test)]
#[path = "security/public_tries.rs"]
mod public_tries;

#[cfg(test)]
#[path = "security/serving_keys.rs"]
mod serving_keys;
