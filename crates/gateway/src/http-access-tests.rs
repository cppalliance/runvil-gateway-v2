//! The access kinds through the real route table: the page's files without
//! a key from this computer (C-10.2, S-3.2), the sign-in link and its
//! cookie (C-8.3, S-3.3), and the routes kept to this computer (C-10.4).

use super::respond;
use super::tests::served;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use std::net::SocketAddr;
const COOKIE_NAME: &str = "runvil-gateway-session";

/// A `GET` of `path` from `peer` with `headers`, naming this computer.
fn get(path: &str, peer: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::get(path).header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

const HERE: &str = "127.0.0.1:5000";
const ELSEWHERE: &str = "192.168.1.20:5000";

async fn answer(path: &str, peer: &str, headers: &[(&str, &str)]) -> Response {
    respond(&served(true), get(path, peer, headers)).await
}

async fn message(response: Response) -> String {
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    value["error"]["message"].as_str().unwrap().to_owned()
}

/// The cookie `/auth` sets with the right key, as `name=value`.
async fn signed_in() -> String {
    let response = answer("/auth?key=the-key", HERE, &[]).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let set = response.headers()["set-cookie"].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn s3_2_the_page_needs_no_key_from_this_computer() {
    for path in [
        "/config/",
        "/config/app.js",
        "/config/icons/runvil-icon.png",
    ] {
        for headers in [
            &[][..],
            &[("sec-fetch-site", "none")][..],
            &[("sec-fetch-site", "same-origin")][..],
            &[("origin", "http://127.0.0.1:8081")][..],
        ] {
            let response = answer(path, HERE, headers).await;
            assert_eq!(response.status(), StatusCode::OK, "{path} {headers:?}");
        }
    }
    let response = answer("/config", HERE, &[]).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    assert_eq!(response.headers()["location"], "/config/");
}

#[tokio::test]
async fn s3_2_s3_18_a_keyless_page_request_that_fails_a_condition_is_refused() {
    let headers = [("sec-fetch-site", "cross-site")];
    let response = answer("/config/", HERE, &headers).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()["www-authenticate"], "Bearer");
    assert_eq!(
        message(response).await,
        "An API key is required: cross-site browser requests need a key."
    );
    // Another website's Origin is refused first, by S-3.18, for every
    // request (it was S-3.2's 401 before S-3.18 was built).
    let response = answer("/config/", HERE, &[("origin", "http://evil.example")]).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        message(response).await,
        super::origin_tests::refused("http://evil.example")
    );
}

#[tokio::test]
async fn s3_1_a_presented_key_on_the_page_is_judged_by_itself() {
    let wrong = answer("/config/", HERE, &[("authorization", "Bearer nope")]).await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(message(wrong).await, "Incorrect API key provided.");
    let other_scheme = answer("/config/", HERE, &[("authorization", "Basic x")]).await;
    assert_eq!(other_scheme.status(), StatusCode::UNAUTHORIZED);
    let right = answer("/config/", HERE, &[("x-api-key", "the-key")]).await;
    assert_eq!(right.status(), StatusCode::OK);
}

#[tokio::test]
async fn s3_3_the_page_and_the_sign_in_link_refuse_other_computers() {
    for path in ["/config", "/config/", "/config/app.js", "/auth?key=the-key"] {
        for headers in [&[][..], &[("authorization", "Bearer the-key")][..]] {
            let response = answer(path, ELSEWHERE, headers).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
            assert!(response.headers().get("set-cookie").is_none());
            assert_eq!(response.headers()["content-length"], "0");
        }
    }
}

/// The `/docs` page (E-2.4, S-3.4, decision 520): for this computer only,
/// admitted like `/config/`; another computer gets a bare 403 whatever key
/// it brings.
#[tokio::test]
async fn e2_4_docs_is_this_computer_only() {
    for headers in [&[][..], &[("authorization", "Bearer the-key")][..]] {
        let response = answer("/docs", ELSEWHERE, headers).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{headers:?}");
        assert_eq!(response.headers()["content-length"], "0");
        assert!(response.headers().get("set-cookie").is_none());
    }
    for headers in [
        &[][..],
        &[("sec-fetch-site", "none")][..],
        &[("sec-fetch-site", "same-origin")][..],
    ] {
        let response = answer("/docs", HERE, headers).await;
        assert_eq!(response.status(), StatusCode::OK, "{headers:?}");
        assert!(response.headers().get("content-security-policy").is_some());
    }
}

#[tokio::test]
async fn s3_3_the_sign_in_link_sets_the_cookie_and_redirects() {
    let response = answer("/auth?key=the-key", HERE, &[]).await;
    assert_eq!(response.status(), StatusCode::FOUND);
    let headers = response.headers();
    assert_eq!(headers["location"], "/config/");
    assert_eq!(headers["cache-control"], "no-store");
    let set = headers["set-cookie"].to_str().unwrap();
    let value = set
        .strip_prefix(&format!("{COOKIE_NAME}="))
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(value.len(), 64);
    assert!(!value.contains("the-key"));
    assert_eq!(
        set,
        format!("{COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path=/")
    );
}

#[tokio::test]
async fn s3_3_a_missing_or_wrong_key_gets_401_and_no_cookie() {
    for (path, expected) in [
        (
            "/auth",
            "Missing API key: send Authorization: Bearer <key>.",
        ),
        (
            "/auth?other=1",
            "Missing API key: send Authorization: Bearer <key>.",
        ),
        ("/auth?key=", "Incorrect API key provided."),
        ("/auth?key=nope", "Incorrect API key provided."),
        ("/auth?key=the-key2", "Incorrect API key provided."),
    ] {
        // The headers' key is never looked at.
        let response = answer(path, HERE, &[("authorization", "Bearer the-key")]).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert!(response.headers().get("set-cookie").is_none(), "{path}");
        assert_eq!(message(response).await, expected, "{path}");
    }
}

#[tokio::test]
async fn s3_3_the_cookie_counts_as_the_key_only_from_the_page_itself() {
    let cookie = signed_in().await;
    for site in ["same-origin", "none"] {
        let response = answer(
            "/admin/status",
            HERE,
            &[("cookie", &cookie), ("sec-fetch-site", site)],
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK, "{site}");
    }
    for headers in [
        &[("cookie", cookie.as_str())][..],
        &[
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "cross-site"),
        ][..],
        &[("cookie", cookie.as_str()), ("sec-fetch-site", "same-site")][..],
    ] {
        let response = answer("/admin/status", HERE, headers).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{headers:?}");
    }
    // A wrong key is refused whatever cookie comes with it.
    let response = answer(
        "/admin/status",
        HERE,
        &[
            ("cookie", &cookie),
            ("sec-fetch-site", "same-origin"),
            ("authorization", "Bearer nope"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    // A cross-site page with the cookie is not let in to the page either.
    let response = answer(
        "/config/",
        HERE,
        &[("cookie", &cookie), ("sec-fetch-site", "cross-site")],
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn s3_3_a_cookie_from_another_run_is_ignored() {
    let other = gateway_secrets::Session::for_tests(8).value("the-key");
    let response = answer(
        "/admin/status",
        HERE,
        &[
            ("cookie", &format!("{COOKIE_NAME}={other}")),
            ("sec-fetch-site", "same-origin"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    // Ignored, the request is judged by S-3.2 as one with no key at all.
    assert_eq!(
        message(response).await,
        "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray."
    );
}

#[tokio::test]
async fn s12_10_the_computers_report_is_for_this_computer_with_the_key_or_cookie() {
    for headers in [&[][..], &[("authorization", "Bearer the-key")][..]] {
        let response = answer("/admin/system", ELSEWHERE, headers).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers()["content-length"], "0");
    }
    let keyless = answer("/admin/system", HERE, &[]).await;
    assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED);
    let keyed = answer(
        "/admin/system",
        HERE,
        &[("authorization", "Bearer the-key")],
    )
    .await;
    assert_eq!(keyed.status(), StatusCode::OK);
}

#[tokio::test]
async fn s9_7_s9_17_the_library_and_model_details_are_for_this_computer_with_the_key_or_cookie() {
    for path in ["/admin/library", "/admin/model-info?model=x"] {
        for headers in [&[][..], &[("authorization", "Bearer the-key")][..]] {
            let response = answer(path, ELSEWHERE, headers).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
            assert_eq!(response.headers()["content-length"], "0");
        }
        let keyless = answer(path, HERE, &[]).await;
        assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let keyed = answer(
        "/admin/library",
        HERE,
        &[("authorization", "Bearer the-key")],
    )
    .await;
    assert_eq!(keyed.status(), StatusCode::OK);
}

#[tokio::test]
async fn s9_19_s3_4_a_model_s_chat_template_is_for_any_computer_with_the_key() {
    let path = "/admin/model-chat-template?model=nothing-here";
    let keyed = answer(path, ELSEWHERE, &[("authorization", "Bearer the-key")]).await;
    assert_eq!(keyed.status(), StatusCode::OK);
    for peer in [HERE, ELSEWHERE] {
        let keyless = answer(path, peer, &[]).await;
        assert_eq!(keyless.status(), StatusCode::UNAUTHORIZED, "{peer}");
    }
}

/// A `POST` of `body` to `path` from this computer with `headers`.
async fn post(path: &str, headers: &[(&str, &str)], body: &'static str) -> Response {
    let mut builder = Request::post(path).header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body)).unwrap();
    let peer: SocketAddr = HERE.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    respond(&served(true), request).await
}

#[tokio::test]
async fn a_json_body_marked_as_another_type_is_refused_with_the_key_or_the_cookie() {
    let cookie = signed_in().await;
    let credentials = [
        vec![("authorization", "Bearer the-key")],
        vec![
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "same-origin"),
        ],
    ];
    let body = "{\"model\": \"nothing-here\"}";
    for path in ["/admin/unload-model", "/v1/chat/completions"] {
        for credential in &credentials {
            for kind in [
                "text/plain",
                "application/x-www-form-urlencoded",
                "multipart/form-data; boundary=x",
            ] {
                let mut headers = credential.clone();
                headers.push(("content-type", kind));
                let response = post(path, &headers, body).await;
                assert_eq!(
                    response.status(),
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    "{path} {headers:?}"
                );
                let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .unwrap();
                let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(value["error"]["code"], "unsupported_media_type");
                assert_eq!(value["error"]["type"], "invalid_request_error");
            }
            for kind in [
                None,
                Some("application/json"),
                Some("application/json; charset=utf-8"),
            ] {
                let mut headers = credential.clone();
                headers.extend(kind.map(|kind| ("content-type", kind)));
                let status = post(path, &headers, body).await.status();
                assert!(
                    status != StatusCode::UNSUPPORTED_MEDIA_TYPE
                        && status != StatusCode::UNAUTHORIZED,
                    "{path} {headers:?}: {status}"
                );
            }
        }
    }
    // Without a credential the type is never looked at: 401 first.
    let response = post(
        "/admin/unload-model",
        &[("content-type", "text/plain")],
        body,
    )
    .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
