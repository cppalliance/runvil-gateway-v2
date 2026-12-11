use super::ThisComputer;
use super::admitted;
use axum::body::Body;
use axum::http::Request;
use std::net::IpAddr;
#[test]
fn s3_5_this_computer_with_the_right_port_is_admitted() {
    for host in [
        "127.0.0.1:8080",
        "[::1]:8080",
        "localhost:8080",
        "LocalHost:8080",
    ] {
        assert!(admitted(host.as_bytes(), 8080), "{host}");
    }
}

#[test]
fn s3_5_other_names_ports_and_forms_are_refused() {
    for host in [
        "",
        "127.0.0.1",
        "localhost",
        "127.0.0.1:8081",
        "127.0.0.1:",
        "127.0.0.1:+8080",
        "127.0.0.2:8080",
        "evil.example:8080",
        "localhost.evil.example:8080",
        "[::2]:8080",
        "::1:8080",
        "0.0.0.0:8080",
        "127.0.0.1:8080:8080",
        // On loopback the address a request arrived at adds nothing.
        "192.168.1.5:8080",
    ] {
        assert!(!admitted(host.as_bytes(), 8080), "{host}");
    }
}

fn arrived_at(own: &str) -> ThisComputer {
    ThisComputer {
        port: Some(8081),
        own: Some(own.parse::<IpAddr>().unwrap()),
    }
}

#[test]
fn s3_5_s3_2_off_loopback_the_address_a_request_arrived_at_names_this_computer() {
    let ipv4 = arrived_at("192.168.1.5");
    for host in [
        "127.0.0.1:8081",
        "[::1]:8081",
        "localhost:8081",
        "LOCALHOST:8081",
        "192.168.1.5:8081",
        // The same address written as IPv6.
        "[::ffff:192.168.1.5]:8081",
    ] {
        assert!(ipv4.names(host.as_bytes()), "{host}");
    }
    // A listener on every address, IPv4 and IPv6 alike, sees an IPv4
    // caller's address written as IPv6.
    let mapped = arrived_at("::ffff:192.168.1.5");
    assert!(mapped.names(b"192.168.1.5:8081"));
    let ipv6 = arrived_at("2001:db8::5");
    for host in ["[2001:db8::5]:8081", "[2001:DB8:0::5]:8081"] {
        assert!(ipv6.names(host.as_bytes()), "{host}");
    }
}

#[test]
fn s3_5_s3_2_off_loopback_no_other_name_or_form_names_this_computer() {
    let this = arrived_at("192.168.1.5");
    for host in [
        "",
        "evil.example:8081",
        "rebind.evil.example:8081",
        "localhost.evil.example:8081",
        // A trailing dot.
        "localhost.:8081",
        "192.168.1.5.:8081",
        // The port must be written out, and be the listener's.
        "192.168.1.5",
        "localhost",
        "[::1]",
        "192.168.1.5:8090",
        "192.168.1.5:",
        "192.168.1.5:+8081",
        // Another address, or another way of writing one.
        "192.168.1.6:8081",
        "192.168.001.005:8081",
        "127.1:8081",
        "2130706433:8081",
        "0x7f.0.0.1:8081",
        "0.0.0.0:8081",
        "[::2]:8081",
        "[::1%251]:8081",
        "::1:8081",
        "192.168.1.5:8081:8081",
        "[192.168.1.5]:8081",
    ] {
        assert!(!this.names(host.as_bytes()), "{host}");
    }
    let ipv6 = arrived_at("2001:db8::5");
    for host in ["2001:db8::5:8081", "[2001:db8::6]:8081", "[2001:db8::5]"] {
        assert!(!ipv6.names(host.as_bytes()), "{host}");
    }
    // A listener whose port is not known names nothing.
    let unknown = ThisComputer {
        port: None,
        own: None,
    };
    assert!(!unknown.names(b"127.0.0.1:8081"));
}

fn request(target: &str, hosts: &[&str]) -> Request<Body> {
    let mut builder = Request::get(target);
    for host in hosts {
        builder = builder.header("host", *host);
    }
    builder.body(Body::empty()).unwrap()
}

#[test]
fn s3_18_s3_2_the_host_counts_only_when_every_name_in_the_request_is_this_computer() {
    let this = arrived_at("192.168.1.5");
    let request_with = request("/v1/models", &["LocalHost:8081"]);
    assert_eq!(this.own_host(&request_with), Some(&b"LocalHost:8081"[..]));
    for (target, hosts) in [
        ("/v1/models", &["evil.example:8081"][..]),
        ("/v1/models", &[][..]),
        ("/v1/models", &["127.0.0.1:8081", "evil.example:8081"][..]),
        ("/v1/models", &["evil.example:8081", "127.0.0.1:8081"][..]),
        (
            "http://evil.example:8081/v1/models",
            &["127.0.0.1:8081"][..],
        ),
    ] {
        assert_eq!(
            this.own_host(&request(target, hosts)),
            None,
            "{target} {hosts:?}"
        );
    }
    let absolute = request("http://127.0.0.1:8081/v1/models", &["127.0.0.1:8081"]);
    assert_eq!(this.own_host(&absolute), Some(&b"127.0.0.1:8081"[..]));
}
