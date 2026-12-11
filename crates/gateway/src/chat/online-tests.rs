use super::allowed;
use super::outgoing_headers;
use crate::download::hub::same_place;
use crate::settings::online::Endpoint;
use crate::settings::online::Protocol;
use reqwest::Url;
fn endpoint(protocol: Protocol, headers: &[(&str, &str)]) -> Endpoint {
    Endpoint {
        id: "e".to_owned(),
        protocol,
        base_url: "https://api.anthropic.com/v1".to_owned(),
        api_key: Some("sk-key".to_owned()),
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

/// Every value of `name` in `headers`, as text.
fn values(headers: &reqwest::header::HeaderMap, name: &str) -> Vec<String> {
    headers
        .get_all(name)
        .iter()
        .map(|value| value.to_str().unwrap().to_owned())
        .collect()
}

#[test]
fn s16_12_another_host_or_http_is_not_the_endpoints_place() {
    let base = Url::parse("https://api.anthropic.com/v1").unwrap();
    let place = |url: &str| same_place(&base, &Url::parse(url).unwrap());
    assert!(place("https://api.anthropic.com/v1/messages"));
    assert!(place("https://API.Anthropic.com/v1/moved/messages"));
    assert!(!place("https://other.example/v1/messages"));
    assert!(!place("http://api.anthropic.com/v1/messages"));
    assert!(!place("https://api.anthropic.com:8443/v1/messages"));
    assert!(!place("https://api.anthropic.com/v2/messages"));
    // Followed (without the key), unless forbidden (S-16.24) or nearby.
    let next = |url: &str| allowed(Some(&base), &Url::parse(url).unwrap());
    assert!(next("https://other.example/v1/messages"));
    assert!(next("http://api.anthropic.com/v1/messages"));
    assert!(!next("http://169.254.169.254/latest"));
    assert!(!next("http://127.0.0.1:8080/v1/messages"));
}

#[test]
fn s16_12_s16_14_outside_the_place_only_the_version_and_content_type_go() {
    let anthropic = endpoint(Protocol::Anthropic, &[("X-Endpoint", "yes")]);
    let headers = outgoing_headers(&anthropic, false, true);
    assert!(headers.get("x-api-key").is_none());
    assert!(headers.get("x-endpoint").is_none());
    assert!(headers.get("authorization").is_none());
    assert_eq!(values(&headers, "anthropic-version"), ["2023-06-01"]);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    let inside = outgoing_headers(&anthropic, true, false);
    assert_eq!(values(&inside, "x-api-key"), ["sk-key"]);
    assert!(inside.get("x-api-key").unwrap().is_sensitive());
    assert_eq!(values(&inside, "x-endpoint"), ["yes"]);
    assert!(inside.get("content-type").is_none(), "no body, no type");
    let openai = endpoint(Protocol::OpenAi, &[]);
    let outside = outgoing_headers(&openai, false, true);
    assert!(outside.get("authorization").is_none());
    assert!(outside.get("anthropic-version").is_none());
}

#[test]
fn s16_6_s16_1_the_key_and_version_are_sent_once() {
    let anthropic = endpoint(
        Protocol::Anthropic,
        &[
            ("x-api-key", "from-headers"),
            ("Anthropic-Version", "2099-01-01"),
            ("Content-Type", "text/plain"),
        ],
    );
    let headers = outgoing_headers(&anthropic, true, true);
    assert_eq!(values(&headers, "x-api-key"), ["sk-key"]);
    assert_eq!(values(&headers, "anthropic-version"), ["2099-01-01"]);
    assert_eq!(values(&headers, "content-type"), ["application/json"]);
    // Outside the place the endpoint's own version stays behind too.
    let outside = outgoing_headers(&anthropic, false, true);
    assert_eq!(values(&outside, "anthropic-version"), ["2023-06-01"]);
    let openai = endpoint(
        Protocol::OpenAi,
        &[("Authorization", "Bearer from-headers")],
    );
    let headers = outgoing_headers(&openai, true, true);
    assert_eq!(values(&headers, "authorization"), ["Bearer sk-key"]);
    // Without a usable key, the endpoint's own header is sent as written.
    let keyless = Endpoint {
        api_key: None,
        ..anthropic
    };
    let headers = outgoing_headers(&keyless, true, true);
    assert_eq!(values(&headers, "x-api-key"), ["from-headers"]);
}

#[test]
fn s16_6_s16_12_a_gemini_key_goes_only_as_x_goog_api_key_inside_the_place() {
    let gemini = endpoint(
        Protocol::Gemini,
        &[("x-goog-api-key", "from-headers"), ("X-Endpoint", "yes")],
    );
    let inside = outgoing_headers(&gemini, true, true);
    assert_eq!(values(&inside, "x-goog-api-key"), ["sk-key"]);
    assert!(inside.get("x-goog-api-key").unwrap().is_sensitive());
    assert_eq!(values(&inside, "x-endpoint"), ["yes"]);
    assert!(inside.get("authorization").is_none());
    assert!(inside.get("x-api-key").is_none());
    assert!(inside.get("anthropic-version").is_none());
    let outside = outgoing_headers(&gemini, false, true);
    assert!(outside.get("x-goog-api-key").is_none());
    assert!(outside.get("x-endpoint").is_none());
    assert!(outside.get("authorization").is_none());
    assert_eq!(values(&outside, "content-type"), ["application/json"]);
}
