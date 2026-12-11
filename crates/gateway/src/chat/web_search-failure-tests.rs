use super::ask_tests::message;
use super::own_answer;
use axum::http::StatusCode;
const KEY: &str = "BSA-failure-test-key-0042";

#[test]
fn s4_18_s23_9_the_provider_s_error_message_is_passed_on_after_web_search() {
    for (body, said) in [
        (
            r#"{"error": {"message": "count is too large"}}"#,
            "web_search: count is too large",
        ),
        ("Brave is down", "web_search: Brave is down"),
        (
            "line one\r\nline two\nline three\rfour",
            "web_search: line one line two line three four",
        ),
        // JSON without `error.message`: its text, as S-4.18 says.
        (r#"{"detail": "no"}"#, r#"web_search: {"detail": "no"}"#),
    ] {
        let error = own_answer(StatusCode::BAD_REQUEST, body.as_bytes(), KEY);
        assert_eq!(message(&error), said, "{body}");
    }
}

#[test]
fn s4_18_s23_9_an_empty_error_body_says_the_status() {
    for body in ["", "  \n ", r#"{"error": {"message": ""}}"#] {
        let error = own_answer(StatusCode::SERVICE_UNAVAILABLE, body.as_bytes(), KEY);
        assert_eq!(
            message(&error),
            "web_search: the search provider answered 503",
            "{body:?}"
        );
    }
}

#[test]
fn s4_18_c11_2_the_status_is_kept_with_its_type_and_code() {
    for (status, kind, code) in [
        (400, "invalid_request_error", "upstream_client_error"),
        (401, "authentication_error", "upstream_client_error"),
        (403, "authentication_error", "upstream_client_error"),
        (404, "invalid_request_error", "upstream_client_error"),
        (422, "invalid_request_error", "upstream_client_error"),
        (429, "rate_limit_error", "upstream_rate_limited"),
        (500, "server_error", "upstream_error"),
        (503, "server_error", "upstream_error"),
    ] {
        let status = StatusCode::from_u16(status).unwrap();
        let error = own_answer(status, b"nope", KEY);
        assert_eq!(error.status(), status);
        assert_eq!(error.object()["type"], kind, "{status}");
        assert_eq!(error.code(), code, "{status}");
        assert_eq!(message(&error), "web_search: nope");
    }
}

#[test]
fn s4_18_the_message_is_cut_at_4096_characters_prefix_included() {
    let body = "é".repeat(5000);
    let error = own_answer(StatusCode::BAD_GATEWAY, body.as_bytes(), KEY);
    let said = message(&error);
    assert_eq!(said.chars().count(), 4096);
    assert!(said.starts_with("web_search: éé"), "{said}");
}

#[test]
fn s3_15_s23_9_every_copy_of_the_key_in_the_provider_s_message_is_hidden() {
    let json = format!(r#"{{"error": {{"message": "bad token {KEY}, {KEY}"}}}}"#);
    let error = own_answer(StatusCode::UNAUTHORIZED, json.as_bytes(), KEY);
    assert_eq!(
        message(&error),
        "web_search: bad token <redacted>, <redacted>"
    );
    let text = format!("token={KEY}\nagain {KEY}");
    let error = own_answer(StatusCode::FORBIDDEN, text.as_bytes(), KEY);
    assert_eq!(
        message(&error),
        "web_search: token=<redacted> again <redacted>"
    );
    // A copy where the cut falls: hidden before the cut, so no part of the
    // key is left.
    let long = format!("{}{KEY}", "x".repeat(4096 - "web_search: ".len() - 5));
    let error = own_answer(StatusCode::BAD_REQUEST, long.as_bytes(), KEY);
    let said = message(&error);
    assert_eq!(said.chars().count(), 4096);
    assert!(!said.contains(&KEY[..5]), "{said}");
    assert!(said.ends_with("<reda"), "{said}");
}

#[test]
fn s3_15_a_key_cut_off_at_the_end_of_the_body_read_is_hidden_too() {
    // The body read stops part-way through a copy of the key.
    for kept in [4, 10, KEY.len() - 1] {
        let body = format!("refused for {}", &KEY[..kept]);
        let error = own_answer(StatusCode::BAD_REQUEST, body.as_bytes(), KEY);
        assert_eq!(
            message(&error),
            "web_search: refused for <redacted>",
            "{kept}"
        );
    }
    // Shorter than 4 characters: left as written.
    let error = own_answer(StatusCode::BAD_REQUEST, b"ends in BSA", KEY);
    assert_eq!(message(&error), "web_search: ends in BSA");
}

#[test]
fn s3_15_the_key_s_json_escaped_and_percent_encoded_forms_are_hidden() {
    let key = r#"BSA"q\u/a b+c=d-0042"#;
    let escaped = r#"BSA\"q\\u/a b+c=d-0042"#;
    let upper = "BSA%22q%5Cu%2Fa%20b%2Bc%3Dd-0042";
    let lower = "BSA%22q%5cu%2fa%20b%2bc%3dd-0042";
    for (form, body) in [
        ("json", format!(r#"{{"detail": "bad token {escaped}"}}"#)),
        ("upper", format!("GET /web/search?token={upper} refused")),
        ("lower", format!("GET /web/search?token={lower} refused")),
    ] {
        let error = own_answer(StatusCode::FORBIDDEN, body.as_bytes(), key);
        let said = message(&error);
        assert!(said.contains("<redacted>"), "{form}: {said}");
        for copy in [key, escaped, upper, lower] {
            assert!(!said.contains(copy), "{form}: {said}");
        }
    }
}

#[test]
fn s3_15_a_cut_off_key_hides_the_longest_matching_start_of_any_form() {
    // The text ends with the start of the encoded form, whose last four
    // characters are also the start of the key as written.
    let key = "abcd abcd-0042-key";
    let error = own_answer(StatusCode::BAD_REQUEST, b"refused abcd%20abcd", key);
    assert_eq!(message(&error), "web_search: refused <redacted>");
}
