use super::*;
use axum::http::StatusCode;
use serde_json::json;
#[test]
fn s13_28_query_checks_and_defaults() {
    // Left out: not forced, no tags.
    assert_eq!(parse("").unwrap(), Asked::default());
    // Exactly S-13.28's words, in any letter case.
    for (word, wanted) in [
        ("true", true),
        ("TRUE", true),
        ("1", true),
        ("Yes", true),
        ("on", true),
        ("T", true),
        ("y", true),
        ("false", false),
        ("0", false),
        ("NO", false),
        ("Off", false),
        ("f", false),
        ("N", false),
    ] {
        let asked = parse(&format!("force_refresh={word}")).unwrap();
        assert_eq!(asked.force, wanted, "{word}");
    }
    for bad in [
        "force_refresh=",
        "force_refresh",
        "force_refresh=2",
        "force_refresh=yess",
        "force_refresh=enabled",
        "force_refresh=%ff",
        "force_refresh=tr%C3%BCe",
    ] {
        let error = parse(bad).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(
            error.object(),
            json!({
                "message": "force_refresh: must be true or false",
                "type": "invalid_request_error",
                "code": "malformed_request",
                "param": "force_refresh",
            }),
            "{bad}"
        );
    }
    // The tags, decoded; at most 200 characters (not bytes).
    let both = parse("installed_tag=b1&latest_tag=b%32").unwrap();
    assert_eq!(both.installed_tag.as_deref(), Some("b1"));
    assert_eq!(both.latest_tag.as_deref(), Some("b2"));
    let longest = "é".repeat(MAX_TAG);
    assert_eq!(
        parse(&format!("latest_tag={longest}")).unwrap().latest_tag,
        Some(longest)
    );
    for name in ["installed_tag", "latest_tag"] {
        let error = parse(&format!("{name}={}", "a".repeat(MAX_TAG + 1))).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            error.object(),
            json!({
                "message": format!("{name}: must be at most 200 characters"),
                "type": "invalid_request_error",
                "code": "malformed_request",
                "param": name,
            })
        );
    }
    // `force_refresh` is checked first; empty tags count as not given.
    let both_bad = parse(&format!(
        "installed_tag={}&force_refresh=x",
        "a".repeat(201)
    ));
    assert_eq!(both_bad.unwrap_err().object()["param"], "force_refresh");
    assert_eq!(
        parse("installed_tag=&latest_tag=").unwrap(),
        Asked::default()
    );
}
