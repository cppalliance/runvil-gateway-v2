use super::find;
use super::host;
#[test]
fn s3_21_the_address_is_found_on_a_line_that_reports_it() {
    for (line, found) in [
        (
            "2026-11-28T10:00:00Z INF |  https://calm-river-sun.trycloudflare.com  |",
            Some("https://calm-river-sun.trycloudflare.com"),
        ),
        (
            "visit HTTPS://Calm-River.TryCloudflare.com/ now",
            Some("https://calm-river.trycloudflare.com"),
        ),
        (
            "https://seasonal-deck-7.trycloudflare.com.",
            Some("https://seasonal-deck-7.trycloudflare.com"),
        ),
        ("INF Starting tunnel tunnelID=", None),
        ("http://plain-name.trycloudflare.com", None),
        ("https://trycloudflare.com", None),
        (
            "https://evil.example/https://x-y.trycloudflare.com.evil.example",
            None,
        ),
        ("https://x-y.trycloudflare.com@evil.example", None),
        ("https://x-y.trycloudflare.com:8443", None),
        ("https://-x.trycloudflare.com", None),
        ("https://x-.trycloudflare.com", None),
        ("https://x_y.trycloudflare.com", None),
        (
            "see https://api.trycloudflare.com.evil.com then https://ok-1.trycloudflare.com",
            Some("https://ok-1.trycloudflare.com"),
        ),
    ] {
        assert_eq!(find(line).as_deref(), found, "{line}");
    }
}

#[test]
fn s3_21_only_a_quick_tunnel_s_own_name_is_taken() {
    // One label with a dash, as quick tunnels are named; never a name of
    // Cloudflare's own service, nor one with more labels.
    for line in [
        "INF |  https://api.trycloudflare.com  |",
        "INF |  https://www.trycloudflare.com  |",
        "INF |  https://single.trycloudflare.com  |",
        "INF |  https://a-b.c-d.trycloudflare.com  |",
    ] {
        assert_eq!(find(line), None, "{line}");
    }
    assert_eq!(
        find("INF |  https://API-x.trycloudflare.com.  |").as_deref(),
        Some("https://api-x.trycloudflare.com")
    );
}

#[test]
fn s3_21_an_error_line_never_gives_the_address() {
    for line in [
        "2026-11-28T10:00:00Z ERR Error unmarshaling QuickTunnel response: error=\"x\" https://calm-river.trycloudflare.com",
        "failed to request quick Tunnel: Post \"https://calm-river.trycloudflare.com/tunnel\": dial tcp: i/o timeout",
        "WRN could not reach https://calm-river.trycloudflare.com: connection Failed",
        "ERR https://calm-river.trycloudflare.com",
        "INF an error happened at https://calm-river.trycloudflare.com",
        "INF \"https://calm-river.trycloudflare.com\"",
        "INF Post 'https://calm-river.trycloudflare.com/tunnel'",
    ] {
        assert_eq!(find(line), None, "{line}");
    }
}

#[test]
fn s3_22_the_host_is_the_address_without_its_scheme() {
    assert_eq!(
        host("https://a-b.trycloudflare.com"),
        "a-b.trycloudflare.com"
    );
}
