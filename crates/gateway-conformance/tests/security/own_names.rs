//! Which names earn trust, from outside (D-137, S-3.2, S-3.5, S-3.18). On
//! loopback nothing changes: each of this computer's three names, with the
//! Gateway's port, lets a program here in without a key and makes its own
//! `Origin` the Gateway's own, and Workshop's requests (`Host:
//! 127.0.0.1:<port>`, the bearer key, no `Origin`, C-1.5, C-8.4) keep
//! working. Off loopback, where only these names and the address a request
//! arrived at earn anything, is tested inside only
//! (`http-own-names-tests.rs`): an outside test would listen where other
//! computers can reach it.

use gateway_conformance::http::exchange;

use super::tests::{finish, start};

#[test]
fn s3_2_s3_5_s3_18_on_loopback_this_computer_s_three_names_still_earn_trust() {
    let (home, gateway, found) = start("s3_2_s3_5_s3_18_on_loopback_names");
    let port = found.port;
    let bearer = found.bearer();
    let send = |path: &str, host: &str, headers: &[&str]| {
        let mut text = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
        for header in headers {
            text.push_str(header);
            text.push_str("\r\n");
        }
        text.push_str("\r\n");
        exchange(port, &text).unwrap()
    };
    for host in [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("LocalHost:{port}"),
        format!("[::1]:{port}"),
    ] {
        let origin = format!("Origin: http://{host}");
        for path in ["/v1/models", "/config/"] {
            for headers in [&[][..], &[origin.as_str()][..]] {
                let answer = send(path, &host, headers);
                assert_eq!(answer.status, 200, "{path} {host} {headers:?}");
            }
        }
        let keyed = send("/admin/status", &host, &[bearer.as_str(), origin.as_str()]);
        assert_eq!(keyed.status, 200, "{host}");
    }
    // The origin must be exactly the `Host` it came with.
    let mixed = send(
        "/admin/status",
        &format!("localhost:{port}"),
        &[bearer.as_str(), &format!("Origin: http://127.0.0.1:{port}")],
    );
    assert_eq!(mixed.status, 403);
    assert_eq!(mixed.json().unwrap()["error"]["code"], "origin_not_allowed");
    // Workshop: its `Host`, the bearer key, no `Origin`.
    let workshop = format!("127.0.0.1:{port}");
    for path in ["/health", "/v1/models", "/admin/status", "/config/"] {
        let answer = send(path, &workshop, &[bearer.as_str()]);
        assert_eq!(answer.status, 200, "{path}");
    }
    finish(home, gateway);
}
