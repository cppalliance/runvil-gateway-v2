use super::{COOKIE_NAME, Session, classify_fetch_site, query_value, settings_url};

fn admits(session: &Session, headers: &[(&str, &str)], key: &str) -> bool {
    let site_vals: Vec<&[u8]> = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("sec-fetch-site"))
        .map(|(_, v)| v.as_bytes())
        .collect();
    let cookies: Vec<&str> = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| *v)
        .collect();
    session.admits(classify_fetch_site(site_vals), cookies, key)
}

#[test]
fn s3_3_the_cookie_proves_the_key_without_holding_it() {
    let session = Session::for_tests(1);
    let value = session.value("the-key");
    assert_eq!(value.len(), 64);
    assert!(
        value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert!(!value.contains("the-key"));
    assert_eq!(value, session.value("the-key"));
    assert_ne!(value, session.value("another-key"));
    assert_ne!(value, Session::for_tests(2).value("the-key"));
}

#[test]
fn s3_3_each_start_chooses_a_new_secret() {
    let (first, second) = (Session::new().unwrap(), Session::new().unwrap());
    assert_ne!(first.value("k"), second.value("k"));
    assert_eq!(format!("{first:?}"), "Session(<redacted>)");
}

#[test]
fn s3_3_set_cookie_has_the_specs_attributes() {
    let session = Session::for_tests(1);
    assert_eq!(
        session.set_cookie("k"),
        format!(
            "{COOKIE_NAME}={}; HttpOnly; SameSite=Lax; Path=/",
            session.value("k")
        )
    );
}

#[test]
fn s3_3_the_cookie_is_found_among_others_and_needs_sec_fetch_site() {
    let session = Session::for_tests(1);
    let good = format!("{COOKIE_NAME}={}", session.value("k"));
    let among = format!("a=1; {good} ; b=2");
    for site in ["same-origin", "none"] {
        assert!(admits(
            &session,
            &[("cookie", &among), ("sec-fetch-site", site)],
            "k"
        ));
    }
    let two_headers = [
        ("cookie", "a=1"),
        ("cookie", &good),
        ("sec-fetch-site", "same-origin"),
    ];
    assert!(admits(&session, &two_headers, "k"));
    assert!(!admits(&session, &[("cookie", &good)], "k"));
    assert!(!admits(
        &session,
        &[("cookie", &good), ("sec-fetch-site", "cross-site")],
        "k"
    ));
    assert!(!admits(
        &session,
        &[("cookie", &good), ("sec-fetch-site", "same-origin")],
        "other"
    ));
    for bad in [
        format!("{COOKIE_NAME}="),
        format!("{COOKIE_NAME}=0"),
        format!("x{good}"),
    ] {
        assert!(
            !admits(
                &session,
                &[("cookie", &bad), ("sec-fetch-site", "same-origin")],
                "k"
            ),
            "{bad}"
        );
    }
}

#[test]
fn the_settings_url_holds_the_key_encoded() {
    assert_eq!(
        settings_url(8081, "abc123"),
        "http://127.0.0.1:8081/auth?key=abc123"
    );
    assert_eq!(
        settings_url(1, "a b+&=%/é"),
        "http://127.0.0.1:1/auth?key=a%20b%2B%26%3D%25%2F%C3%A9"
    );
    let query = settings_url(1, "a b+&=%/é");
    let query = query.split_once('?').unwrap().1;
    assert_eq!(query_value(query, "key").as_deref(), Some("a b+&=%/é"));
}

#[test]
fn s3_3_the_key_is_read_from_the_query_as_a_form() {
    assert_eq!(query_value("key=abc", "key").as_deref(), Some("abc"));
    assert_eq!(
        query_value("x=1&key=a+b%41", "key").as_deref(),
        Some("a bA")
    );
    assert_eq!(query_value("key=1&key=2", "key").as_deref(), Some("1"));
    assert_eq!(query_value("key", "key").as_deref(), Some(""));
    assert_eq!(query_value("k%65y=v", "key").as_deref(), Some("v"));
    assert_eq!(query_value("key=%zz%4", "key").as_deref(), Some("%zz%4"));
    assert_eq!(query_value("key=%+1", "key").as_deref(), Some("% 1"));
    assert_eq!(query_value("key=%ff", "key"), None);
    assert_eq!(query_value("", "key"), None);
    assert_eq!(query_value("keys=1", "key"), None);
}
