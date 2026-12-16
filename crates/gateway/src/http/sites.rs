//! What every reply carries for browsers: the security headers,
//! and the cross-site permissions, given only to the websites the owner
//! allows (`[server] cors_origins`, S-3.19) and never passed on from a
//! route, a model server or a provider; and the answer to such a
//! website's preflight `OPTIONS`.

use std::sync::{PoisonError, RwLock};

use axum::body::Body;
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, REFERRER_POLICY, VARY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;

/// The headers every reply carries, each added only where the
/// reply has none, so the page's own are never doubled.
const SECURITY: [(HeaderName, &str); 4] = [
    (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (REFERRER_POLICY, "no-referrer"),
    (X_FRAME_OPTIONS, "DENY"),
    (
        HeaderName::from_static("permissions-policy"),
        "camera=(), microphone=(), geolocation=()",
    ),
];

/// The allow-list: website origins, replaced at apply.
#[derive(Debug, Default)]
pub(crate) struct AllowList(RwLock<Vec<String>>);

impl AllowList {
    /// A list holding `origins`.
    pub(crate) fn new(origins: &[String]) -> Self {
        let list = Self::default();
        list.set(origins);
        list
    }

    /// Replaces the list with `origins`, at once.
    pub(crate) fn set(&self, origins: &[String]) {
        let origins = origins
            .iter()
            .map(|origin| origin.trim().to_ascii_lowercase())
            .collect();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = origins;
    }

    /// Whether `origin` (an `Origin` header's value) is on the list, as
    /// written, letter case and surrounding spaces ignored: a default port
    /// written out is not the same as none.
    pub(crate) fn admits(&self, origin: &[u8]) -> bool {
        let origin = origin.trim_ascii();
        !origin.is_empty()
            && self
                .0
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|listed| listed.as_bytes().eq_ignore_ascii_case(origin))
    }
}

/// Removes every `Access-Control-*` header a route's answer carries: only
/// [`finish`] gives them, and only to a listed website.
pub(crate) fn strip(headers: &mut HeaderMap) {
    let set: Vec<HeaderName> = headers
        .keys()
        .filter(|name| name.as_str().starts_with("access-control-"))
        .cloned()
        .collect();
    for name in set {
        headers.remove(name);
    }
}

/// Gives a reply the security headers it lacks and, for a request
/// from a listed website (`listed`, its origin as sent), that origin in
/// `Access-Control-Allow-Origin` with `Vary: Origin`. No
/// `Access-Control-Allow-Credentials` is ever sent.
pub(crate) fn finish(headers: &mut HeaderMap, listed: Option<&HeaderValue>) {
    for (name, value) in SECURITY {
        if !headers.contains_key(&name) {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    if let Some(origin) = listed {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
        headers.append(VARY, HeaderValue::from_static("Origin"));
    }
}

/// The answer to a preflight `OPTIONS` from a listed website: 204 with the
/// methods and headers it may use for 600 seconds; [`finish`]
/// adds its origin.
pub(crate) fn preflight() -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    for (name, value) in [
        (ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, PUT, DELETE"),
        (
            ACCESS_CONTROL_ALLOW_HEADERS,
            "Authorization, Content-Type, x-api-key, X-Runvil-HF-Token",
        ),
        (ACCESS_CONTROL_MAX_AGE, "600"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use super::{AllowList, finish, strip};

    #[test]
    fn s3_19_origins_match_as_written_letter_case_ignored() {
        let list = AllowList::new(&[
            "http://App.example:3000".to_owned(),
            "https://b.example".to_owned(),
        ]);
        for origin in [
            "http://app.example:3000",
            "HTTP://APP.EXAMPLE:3000",
            " https://b.example ",
        ] {
            assert!(list.admits(origin.as_bytes()), "{origin}");
        }
        for origin in [
            "http://app.example",
            "https://app.example:3000",
            "https://b.example:443",
            "https://b.example/",
            "null",
            "",
        ] {
            assert!(!list.admits(origin.as_bytes()), "{origin}");
        }
        list.set(&[]);
        assert!(!list.admits(b"https://b.example"));
    }

    #[test]
    fn s3_19_s3_20_a_route_s_cross_site_headers_go_and_only_a_listed_site_gets_its_own() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("access-control-allow-origin", "*"),
            ("access-control-allow-credentials", "true"),
            ("x-frame-options", "SAMEORIGIN"),
            ("content-type", "application/json"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
        strip(&mut headers);
        finish(&mut headers, None);
        assert!(headers.get("access-control-allow-origin").is_none());
        assert!(headers.get("access-control-allow-credentials").is_none());
        assert!(headers.get("vary").is_none());
        // A header the reply set itself is kept, not doubled.
        assert_eq!(headers.get_all("x-frame-options").iter().count(), 1);
        assert_eq!(headers["x-frame-options"], "SAMEORIGIN");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(headers["content-type"], "application/json");
        let origin = HeaderValue::from_static("http://App.example");
        finish(&mut headers, Some(&origin));
        assert_eq!(headers["access-control-allow-origin"], "http://App.example");
        assert_eq!(headers["vary"], "Origin");
    }
}
