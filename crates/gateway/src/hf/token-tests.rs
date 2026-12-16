use super::sent_token;
fn message(bytes: &[u8]) -> String {
    let error = sent_token(bytes).unwrap_err();
    let object = error.object();
    assert_eq!(object["code"], "malformed_request");
    object["message"].as_str().unwrap().to_owned()
}

#[test]
fn s17_8_the_token_sent_loses_surrounding_spaces_and_quotes() {
    let cases: [(&str, &str); 6] = [
        (r#"{"token": "hf_plain"}"#, "hf_plain"),
        (r#"{"token": "  hf_spaced  "}"#, "hf_spaced"),
        (r#"{"token": " \"hf_quoted\" "}"#, "hf_quoted"),
        (r#"{"token": " '\"hf_mixed\"' "}"#, "hf_mixed"),
        (r#"{"token": "' hf_inner '"}"#, "hf_inner"),
        (r#"{"token": "hf_in\"side'"}"#, "hf_in\"side"),
    ];
    for (body, token) in cases {
        assert_eq!(sent_token(body.as_bytes()).unwrap(), token, "{body}");
    }
    let longest = format!(r#"{{"token": " '{}' "}}"#, "t".repeat(512));
    assert_eq!(sent_token(longest.as_bytes()).unwrap().len(), 512);
}

#[test]
fn s17_8_a_body_without_a_text_token_of_1_to_512_characters_is_refused() {
    for body in [
        "not json",
        "[]",
        "{}",
        r#"{"token": 5}"#,
        r#"{"token": null}"#,
        r#"{"token": ""}"#,
        r#"{"token": "  '\"\"'  "}"#,
    ] {
        let text = message(body.as_bytes());
        assert!(!text.is_empty(), "{body}");
    }
    let long = format!(r#"{{"token": "{}"}}"#, "t".repeat(513));
    let text = message(long.as_bytes());
    assert!(text.contains("512"), "{text}");
    // The text sent never comes back in the message.
    let secret = format!(r#"{{"token": "hf_secret_{}"}}"#, "s".repeat(600));
    assert!(!message(secret.as_bytes()).contains("hf_secret_"));
}
