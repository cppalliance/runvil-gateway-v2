use super::KEY_BYTES;
use super::Relay;
use super::link_host;
use super::path_allowed;
use super::rewrite_link;
use super::tag_of;
use super::target;
use crate::download::hub::Hub;
use hmac::Hmac;
use hmac::KeyInit as _;
use hmac::Mac as _;
use reqwest::Url;
use sha2::Sha256;
use std::fmt::Write as _;
use std::time::Duration;
const KEY: [u8; KEY_BYTES] = [7; KEY_BYTES];

#[test]
fn s4_15_the_tag_is_twelve_hex_digits_of_an_hmac_keyed_at_each_start() {
    let address = "https://huggingface.co";
    let mut mac = Hmac::<Sha256>::new_from_slice(&KEY).unwrap();
    mac.update(address.as_bytes());
    let full = mac
        .finalize()
        .into_bytes()
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").unwrap();
            text
        });
    assert_eq!(tag_of(&KEY, address), full[..12]);
    assert_ne!(tag_of(&KEY, address), tag_of(&KEY, "https://hf-mirror.com"));
    // A new key at each start: two starts give two tags.
    let first = Relay::new(address).unwrap();
    let second = Relay::new(address).unwrap();
    for relay in [&first, &second] {
        assert_eq!(relay.tag.len(), 12);
        assert!(
            relay
                .tag
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
    }
    assert_ne!(first.tag, second.tag);
}

#[test]
fn s17_11_parts_that_are_dots_or_hold_a_backslash_are_refused() {
    for path in [
        "api/models",
        "api/models/Qwen%2FQwen3/tree/main",
        "a//b",
        "a/..b/c.",
        "a/%2e%2e%2e",
        "resolve/main/a%20b.gguf",
    ] {
        assert!(path_allowed(path), "{path}");
    }
    for path in [
        "..",
        ".",
        "api/../x",
        "api/./x",
        "api/%2e%2e/x",
        "api/%2E./x",
        "api/.%2e",
        "api%2f..%2fx",
        "api%2F.",
        "a/%5cb",
        "a/b%5C",
        "a/b\\c",
        "api/x/..",
    ] {
        assert!(!path_allowed(path), "{path}");
    }
}

#[test]
fn s17_12_link_urls_are_rewritten_to_come_back_through_the_relay() {
    let prefix = "http://127.0.0.1:8081/admin/hf/relay/0123456789ab";
    let at = Url::parse("https://huggingface.co/api/models?limit=2").unwrap();
    assert_eq!(
        rewrite_link(
            r#"<https://huggingface.co/api/models?cursor=abc&limit=2>; rel="next""#,
            prefix,
            "",
            &at
        ),
        format!(r#"<{prefix}/api/models?cursor=abc&limit=2>; rel="next""#)
    );
    // Inside the address's own path: that prefix is dropped; a relative
    // address is read from where the answer came.
    let mirror = Url::parse("http://mirror.example/hf/api/models").unwrap();
    assert_eq!(
        rewrite_link(
            r#"<http://mirror.example/hf/api/models/x/tree/main?cursor=1>; rel="next", </hf/api/y>; rel="prev""#,
            prefix,
            "/hf",
            &mirror
        ),
        format!(
            r#"<{prefix}/api/models/x/tree/main?cursor=1>; rel="next", <{prefix}/api/y>; rel="prev""#
        )
    );
    // Not inside it: the whole path.
    assert_eq!(
        rewrite_link(
            "<http://mirror.example/other/z>; rel=next",
            prefix,
            "/hf",
            &mirror
        ),
        format!("<{prefix}/other/z>; rel=next")
    );
    // Text outside <...> is kept as it is.
    assert_eq!(rewrite_link("garbage", prefix, "", &at), "garbage");
}

#[test]
fn s3_15_the_relay_never_shows_its_key() {
    let relay = Relay::for_tests(
        [0xab; KEY_BYTES],
        "https://huggingface.co",
        Duration::from_secs(1),
        Duration::from_secs(1),
        Duration::from_secs(1),
    );
    let shown = format!("{relay:?}");
    assert!(!shown.to_ascii_lowercase().contains("abab"), "{shown}");
    assert!(!shown.contains("171"), "{shown}");
}

#[test]
fn s17_12_a_link_part_whose_address_cannot_be_read_is_dropped() {
    let prefix = "http://127.0.0.1:8081/admin/hf/relay/0123456789ab";
    let at = Url::parse("https://huggingface.co/api/models").unwrap();
    assert_eq!(
        rewrite_link(
            r#"<http://[bad>; rel="next", <https://huggingface.co/api/x?a=1,2>; rel="prev""#,
            prefix,
            "",
            &at
        ),
        format!(r#"<{prefix}/api/x?a=1,2>; rel="prev""#)
    );
    assert_eq!(rewrite_link("<http://[bad>; rel=next", prefix, "", &at), "");
}

#[test]
fn s17_12_only_a_plain_host_is_used_in_links() {
    for host in [
        "127.0.0.1:8081",
        "localhost",
        "localhost:8081",
        "gateway.localhost:80",
        "[::1]:8081",
        "[::1]",
    ] {
        assert!(link_host(host), "{host}");
    }
    for host in [
        "",
        ":8081",
        "a b",
        "a,b",
        "a\"b",
        "a'b",
        "a<b",
        "a>b",
        "a/b",
        r"a\b",
        "user@host",
        "host:port",
        "host:",
        "host:123456",
        "[::1",
        "[::1]x",
        "[evil]",
    ] {
        assert!(!link_host(host), "{host}");
    }
}

#[test]
fn s17_11_the_relay_s_limits_are_10_s_to_connect_30_s_each_read_and_30_s_in_all() {
    let relay = Relay::new("https://huggingface.co").unwrap();
    assert_eq!(relay.connect, Duration::from_secs(10));
    assert_eq!(relay.read, Duration::from_secs(30));
    assert_eq!(relay.limit, Duration::from_secs(30));
}

#[test]
fn s17_11_an_address_built_outside_the_hugging_face_address_is_refused() {
    let hub = Hub::with_client(reqwest::Client::new(), "http://hf.example/mirror", None);
    assert_eq!(
        target(&hub, "api/models/a%20b", Some("x=1&y=%2C")).map(String::from),
        Some("http://hf.example/mirror/api/models/a%20b?x=1&y=%2C".to_owned())
    );
    for (path, query) in [
        ("../other", None),
        ("a/../../other", None),
        ("%2e%2e/other", None),
        ("a", Some("x#frag")),
        ("a#frag", None),
    ] {
        assert_eq!(target(&hub, path, query), None, "{path} {query:?}");
    }
}

#[test]
fn s17_12_the_document_says_the_answer_may_be_any_content_type() {
    let route = crate::http::registry::ROUTES
        .iter()
        .find(|route| route.method == "GET" && route.pattern.starts_with("/admin/hf/relay/"))
        .unwrap();
    assert!(matches!(
        route.doc.answers,
        [crate::http::registry::operation::Answer {
            status: 200,
            content: crate::http::registry::operation::Content::Text { media: "*/*", .. },
            ..
        }]
    ));
}
