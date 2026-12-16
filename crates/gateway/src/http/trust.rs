//! Loopback trust: when a program on this computer may come
//! without a key, and what `Sec-Fetch-Site` says about a request (which the
//! sign-in cookie needs too, S-3.3); and the cross-site check every request
//! passes, whatever it carries, which also lets through the
//! websites the owner allows.
//!
//! Whether trust is on (`[server] trust_loopback`), whether the request
//! came from this computer and whether its `Host` names this computer
//! ([`super::host::ThisComputer::own_host`], D-137) are judged by the caller
//! ([`super::checked`]).

use axum::http::header::ORIGIN;
use axum::http::{HeaderMap, HeaderValue};
use gateway_secrets::{FetchSite, classify_fetch_site};

use super::error::ApiError;
use super::sites::AllowList;

/// The browser's fetch metadata header.
const SEC_FETCH_SITE: &str = "sec-fetch-site";

/// What `headers` say in `Sec-Fetch-Site`.
pub(crate) fn fetch_site(headers: &HeaderMap) -> FetchSite {
    classify_fetch_site(
        headers
            .get_all(SEC_FETCH_SITE)
            .iter()
            .map(HeaderValue::as_bytes),
    )
}

/// Whether a request from this computer that presents no key and no
/// sign-in cookie is let in without one: its
/// `Sec-Fetch-Site` is absent, `same-origin` or `none`, its `Host` names
/// this computer (`host`, `None` when it does not, D-137), and its
/// `Origin`, when present, is `http://` or `https://` followed by exactly
/// that `Host`. Else the refusal, with S-3.2's message.
pub(crate) fn keyless(headers: &HeaderMap, host: Option<&[u8]>) -> Result<(), ApiError> {
    if fetch_site(headers) == FetchSite::Other {
        return Err(ApiError::keyless_refused(
            "An API key is required: cross-site browser requests need a key.",
        ));
    }
    if host.is_none()
        || !headers
            .get_all(ORIGIN)
            .iter()
            .all(|origin| own_origin(origin.as_bytes(), host))
    {
        return Err(ApiError::keyless_refused(
            "An API key is required: browser requests from other sites need a key.",
        ));
    }
    Ok(())
}

/// What a request's `Origin` headers name, once they pass S-3.18.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Site {
    /// No website: no `Origin` header, or only the Gateway's own address.
    Own,
    /// A website on the allow-list: the first such origin, as
    /// sent (without surrounding spaces). Keyless trust and the sign-in
    /// cookie never apply to it.
    Listed(HeaderValue),
    /// The public address while it runs: it passes, with no
    /// cross-site permission; keyless trust and the sign-in cookie never
    /// apply to it.
    Public,
}

/// The cross-site check every request passes, whatever key or cookie it
/// carries: every `Origin` header must be the Gateway's own
/// address, `http://` or `https://` followed by exactly the request's
/// `Host`, when that `Host` names this computer (`host`, `None` when it
/// does not: then no origin is the Gateway's own, D-137), or a website on
/// `listed`; a request without one passes. The Gateway's own
/// address stays its own even when listed. Else 403 `origin_not_allowed`
/// naming the first origin that is none of these (an empty one as `""`).
/// The public address passes while it runs (`public`, S-3.21).
pub(crate) fn origin(
    headers: &HeaderMap,
    host: Option<&[u8]>,
    listed: &AllowList,
    public: &dyn Fn(&[u8]) -> bool,
) -> Result<Site, ApiError> {
    let mut site = Site::Own;
    for origin in headers.get_all(ORIGIN) {
        let value = origin.as_bytes().trim_ascii();
        if own_origin(value, host) {
            continue;
        }
        if !value.is_empty() && public(value) {
            if site == Site::Own {
                site = Site::Public;
            }
            continue;
        }
        if !listed.admits(value) {
            // An empty origin is named `""`.
            let named = if value.is_empty() {
                "\"\"".into()
            } else {
                String::from_utf8_lossy(value)
            };
            return Err(ApiError::origin_not_allowed(&named));
        }
        if matches!(site, Site::Own | Site::Public) {
            let sent = HeaderValue::from_bytes(value).unwrap_or_else(|_| origin.clone());
            site = Site::Listed(sent);
        }
    }
    Ok(site)
}

/// Whether `origin` (an `Origin` header's value) is `http://` or
/// `https://` followed by exactly `host`, letter case and surrounding
/// spaces ignored.
fn own_origin(origin: &[u8], host: Option<&[u8]>) -> bool {
    let origin = origin.trim_ascii();
    let rest = strip_prefix_ignoring_case(origin, b"http://")
        .or_else(|| strip_prefix_ignoring_case(origin, b"https://"));
    matches!((rest, host), (Some(rest), Some(host)) if rest.eq_ignore_ascii_case(host))
}

/// `text` without `prefix` at its start, letter case ignored.
fn strip_prefix_ignoring_case<'t>(text: &'t [u8], prefix: &[u8]) -> Option<&'t [u8]> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| text.get(prefix.len()..))
        .flatten()
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use super::super::sites::AllowList;
    use super::{FetchSite, fetch_site, keyless, origin};

    /// The `Host` of `headers`, taken as naming this computer.
    fn host_of(headers: &HeaderMap) -> Option<&[u8]> {
        headers.get("host").map(|host| host.as_bytes().trim_ascii())
    }

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(*name, HeaderValue::from_static(value));
        }
        map
    }

    #[test]
    fn s3_3_sec_fetch_site_is_read() {
        assert_eq!(fetch_site(&headers(&[])), FetchSite::Absent);
        for value in ["same-origin", "none", "Same-Origin", " none "] {
            assert_eq!(
                fetch_site(&headers(&[("sec-fetch-site", value)])),
                FetchSite::SameOriginOrNone,
                "{value}"
            );
        }
        for value in ["same-site", "cross-site", "", "same-origin, cross-site"] {
            assert_eq!(
                fetch_site(&headers(&[("sec-fetch-site", value)])),
                FetchSite::Other,
                "{value}"
            );
        }
        assert_eq!(
            fetch_site(&headers(&[
                ("sec-fetch-site", "none"),
                ("sec-fetch-site", "cross-site")
            ])),
            FetchSite::Other
        );
    }

    #[test]
    fn s3_2_keyless_conditions_and_their_messages() {
        let host = ("host", "127.0.0.1:8081");
        for pairs in [
            vec![host],
            vec![host, ("sec-fetch-site", "same-origin")],
            vec![host, ("sec-fetch-site", "none")],
            vec![host, ("origin", "http://127.0.0.1:8081")],
            vec![host, ("origin", "https://127.0.0.1:8081")],
            vec![
                ("host", "LocalHost:8081"),
                ("origin", "http://localhost:8081"),
            ],
        ] {
            let map = headers(&pairs);
            assert!(keyless(&map, host_of(&map)).is_ok(), "{pairs:?}");
        }
        for (pairs, message) in [
            (
                vec![host, ("sec-fetch-site", "cross-site")],
                "An API key is required: cross-site browser requests need a key.",
            ),
            (
                vec![host, ("sec-fetch-site", "same-site")],
                "An API key is required: cross-site browser requests need a key.",
            ),
            (
                vec![host, ("origin", "http://evil.example")],
                "An API key is required: browser requests from other sites need a key.",
            ),
            (
                vec![host, ("origin", "null")],
                "An API key is required: browser requests from other sites need a key.",
            ),
            (
                vec![host, ("origin", "http://127.0.0.1:8082")],
                "An API key is required: browser requests from other sites need a key.",
            ),
            (
                vec![host, ("origin", "ftp://127.0.0.1:8081")],
                "An API key is required: browser requests from other sites need a key.",
            ),
            (
                vec![("origin", "http://127.0.0.1:8081")],
                "An API key is required: browser requests from other sites need a key.",
            ),
        ] {
            let map = headers(&pairs);
            let refusal = keyless(&map, host_of(&map)).unwrap_err();
            assert_eq!(refusal.object()["message"], message, "{pairs:?}");
            assert_eq!(refusal.object()["code"], "unauthorized");
        }
    }

    #[test]
    fn s3_18_only_the_gateway_s_own_origin_or_none_passes() {
        let host = ("host", "127.0.0.1:8081");
        for pairs in [
            vec![host],
            vec![],
            vec![host, ("sec-fetch-site", "cross-site")],
            vec![host, ("origin", "http://127.0.0.1:8081")],
            vec![host, ("origin", "https://127.0.0.1:8081")],
            vec![host, ("origin", " Http://127.0.0.1:8081 ")],
            vec![
                ("host", "LocalHost:8081"),
                ("origin", "http://localhost:8081"),
            ],
            vec![
                host,
                ("origin", "http://127.0.0.1:8081"),
                ("origin", "http://127.0.0.1:8081"),
            ],
        ] {
            let map = headers(&pairs);
            assert!(
                origin(&map, host_of(&map), &AllowList::default(), &|_| false).is_ok(),
                "{pairs:?}"
            );
        }
        for (pairs, named) in [
            (
                vec![host, ("origin", "http://evil.example")],
                "http://evil.example",
            ),
            (vec![host, ("origin", "null")], "null"),
            (vec![host, ("origin", "")], "\"\""),
            (vec![host, ("origin", "  ")], "\"\""),
            (
                vec![host, ("origin", "http://127.0.0.1:8082")],
                "http://127.0.0.1:8082",
            ),
            (
                vec![host, ("origin", "http://localhost:8081")],
                "http://localhost:8081",
            ),
            (
                vec![host, ("origin", "ftp://127.0.0.1:8081")],
                "ftp://127.0.0.1:8081",
            ),
            (
                vec![host, ("origin", "http://127.0.0.1:8081/")],
                "http://127.0.0.1:8081/",
            ),
            (
                vec![host, ("origin", "chrome-extension://abc")],
                "chrome-extension://abc",
            ),
            (
                vec![("origin", "http://127.0.0.1:8081")],
                "http://127.0.0.1:8081",
            ),
            (
                vec![
                    host,
                    ("origin", "http://127.0.0.1:8081"),
                    ("origin", "https://evil.example"),
                ],
                "https://evil.example",
            ),
        ] {
            let map = headers(&pairs);
            let refusal =
                origin(&map, host_of(&map), &AllowList::default(), &|_| false).unwrap_err();
            assert_eq!(refusal.status(), axum::http::StatusCode::FORBIDDEN);
            assert_eq!(
                refusal.object(),
                serde_json::json!({
                    "message": format!("Requests from {named} are not allowed: add it to server.cors_origins to let that website call the Gateway."),
                    "type": "authentication_error",
                    "code": "origin_not_allowed",
                }),
                "{pairs:?}"
            );
        }
    }

    #[test]
    fn s3_2_s3_18_a_host_that_does_not_name_this_computer_earns_nothing() {
        // D-137: the caller found the `Host` names something else.
        let foreign = [
            ("host", "evil.example:8081"),
            ("origin", "http://evil.example:8081"),
        ];
        for pairs in [vec![], vec![foreign[0]], foreign.to_vec()] {
            let refusal = keyless(&headers(&pairs), None).unwrap_err();
            assert_eq!(
                refusal.object()["message"],
                "An API key is required: browser requests from other sites need a key.",
                "{pairs:?}"
            );
        }
        let refusal =
            origin(&headers(&foreign), None, &AllowList::default(), &|_| false).unwrap_err();
        assert_eq!(
            refusal.object()["message"],
            "Requests from http://evil.example:8081 are not allowed: add it to server.cors_origins to let that website call the Gateway."
        );
        // Without `Origin`, the cross-site check has nothing to refuse.
        assert!(
            origin(
                &headers(&foreign[..1]),
                None,
                &AllowList::default(),
                &|_| false
            )
            .is_ok()
        );
    }
}
