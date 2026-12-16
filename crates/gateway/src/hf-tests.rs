use super::{Hf, LIMIT, Whose, into_protected_response};
use crate::http::error::ApiError;
use crate::http::registry::Credential;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use gateway_hf::test_support::upstream_refused_error;
use gateway_hf::{Advice, HfError, Hub, OwnToken, fetch_model_card, fetch_upstream_json};
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

fn hf() -> Hf {
    Hf::new(
        "http://127.0.0.1:9".to_owned(),
        OwnToken::new(Some("owner-token".to_owned())),
        std::path::PathBuf::new(),
    )
    .unwrap()
}

fn headers(token: &[u8]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-runvil-hf-token", HeaderValue::from_bytes(token).unwrap());
    headers
}

fn message(error: &ApiError) -> String {
    error.object()["message"].as_str().unwrap().to_owned()
}

#[test]
fn s17_5_s3_8_the_token_is_the_caller_s_then_the_owner_s_for_the_cookie_only() {
    let hf = hf();
    let none = HeaderMap::new();
    let cookie = Some(&Credential::Cookie);
    let key = Some(&Credential::Key);
    assert_eq!(
        hf.token(&none, cookie).unwrap().as_deref(),
        Some("owner-token")
    );
    assert_eq!(hf.token(&none, key).unwrap(), None);
    assert_eq!(hf.token(&none, None).unwrap(), None);
    let own = headers(b"  caller  ");
    assert_eq!(hf.token(&own, key).unwrap().as_deref(), Some("caller"));
    assert_eq!(hf.token(&own, cookie).unwrap().as_deref(), Some("caller"));
    let empty = headers(b"   ");
    assert_eq!(hf.token(&empty, key).unwrap(), None);
    assert_eq!(
        hf.token(&empty, cookie).unwrap().as_deref(),
        Some("owner-token")
    );
    let longest = "t".repeat(512);
    assert_eq!(
        hf.token(&headers(longest.as_bytes()), key)
            .unwrap()
            .as_deref(),
        Some(longest.as_str())
    );
    for bad in [&b"t".repeat(513)[..], b"\xff\xfe"] {
        let error = hf.token(&headers(bad), cookie).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.object()["code"], json!("malformed_request"));
        assert_eq!(
            message(&error),
            "The X-Runvil-HF-Token header must be text of at most 512 characters."
        );
    }
}

#[test]
fn s10_30_s18_13_whose_token_a_load_s_download_uses() {
    let own = OwnToken::new(Some("owner-token".to_owned()));
    let none = HeaderMap::new();
    let cookie = Some(&Credential::Cookie);
    let key = Some(&Credential::Key);
    let caller = headers(b"  caller-token  ");
    for credential in [key, cookie, None] {
        let whose = Whose::of(&caller, credential).unwrap();
        assert_eq!(whose, Whose::Caller("caller-token".to_owned()));
        assert_eq!(whose.token(&own).as_deref(), Some("caller-token"));
        assert_eq!(whose.advice(), Advice::Header);
    }
    let whose = Whose::of(&none, cookie).unwrap();
    assert_eq!(whose, Whose::Own);
    own.set(Some("applied-token".to_owned()));
    assert_eq!(whose.token(&own).as_deref(), Some("applied-token"));
    assert_eq!(whose.advice(), Advice::Settings);
    for credential in [key, None] {
        assert_eq!(Whose::of(&none, credential).unwrap(), Whose::Nobody);
        assert_eq!(
            Whose::of(&headers(b"   "), credential).unwrap(),
            Whose::Nobody
        );
    }
    assert_eq!(Whose::Nobody.token(&own), None);
    let error = Whose::of(&headers(&b"t".repeat(513)), key).unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    let shown = format!("{:?}", Whose::of(&caller, key).unwrap());
    assert!(!shown.contains("caller-token"), "{shown}");
    let shown_hf = format!("{:?}", hf());
    assert!(!shown_hf.contains("owner-token"), "{shown_hf}");
}

#[test]
fn s17_13_s17_14_calls_to_hugging_face_have_a_30_second_limit() {
    assert_eq!(LIMIT, Duration::from_secs(30));
    assert_eq!(hf().limit, LIMIT);
}

#[tokio::test]
async fn s17_13_s17_14_s3_13_protected_responses_attach_browser_security_headers() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        for (content_type, body) in [
            (
                "application/json; charset=utf-8; x=1",
                &br#"[{"id":"a/b"}]"#[..],
            ),
            ("text/plain; charset=utf-8", b"# Card <script>x</script>\n"),
        ] {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut req = Vec::new();
            let mut buf = [0u8; 1024];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req.extend_from_slice(&buf[..n]),
                }
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(body).await;
            let _ = socket.shutdown().await;
        }
    });

    let hub = Hub::new(&address, None).unwrap();
    let json_resp = into_protected_response(
        "searching Hugging Face",
        fetch_upstream_json(&hub, &format!("{address}/api/models"), LIMIT, 1024).await,
    );
    assert_eq!(json_resp.status(), StatusCode::OK);
    assert_eq!(
        json_resp.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(
        json_resp.headers().get("content-security-policy").unwrap(),
        crate::web::CONTENT_SECURITY_POLICY
    );
    assert_eq!(json_resp.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        json_resp.headers().get("cache-control").unwrap(),
        "no-store"
    );

    let card_resp = into_protected_response(
        "reading a model card from Hugging Face",
        fetch_model_card(
            &hub,
            &format!("{address}/a/b/raw/main/README.md"),
            LIMIT,
            1024,
        )
        .await,
    );
    assert_eq!(card_resp.status(), StatusCode::OK);
    assert_eq!(
        card_resp.headers().get("content-type").unwrap(),
        "text/markdown; charset=utf-8"
    );
    assert_eq!(
        card_resp.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(
        card_resp.headers().get("content-security-policy").unwrap(),
        crate::web::CONTENT_SECURITY_POLICY
    );
}

#[test]
fn s17_17_hugging_face_s_refusals_are_read_as_its_own_client_reads_them() {
    let refusal = |status: u16, code: Option<&str>, message: Option<&str>| HfError::ListRefused {
        repo: "a/b".to_owned(),
        status,
        advice: Advice::Settings,
        error_code: code.map(str::to_owned),
        error_message: message.map(str::to_owned),
    };
    let answer = |error: HfError| {
        let error = ApiError::from(error);
        (error.status().as_u16(), error.object()["code"].clone())
    };
    let not_found = (404, json!("model_not_found"));
    let denied = (403, json!("model_access_denied"));
    assert_eq!(answer(refusal(401, Some("RepoNotFound"), None)), not_found);
    assert_eq!(
        answer(refusal(404, Some("RevisionNotFound"), None)),
        not_found
    );
    assert_eq!(answer(refusal(404, Some("EntryNotFound"), None)), not_found);
    assert_eq!(
        answer(refusal(401, None, Some("Repository not found"))),
        not_found
    );
    assert_eq!(
        answer(refusal(401, Some("GatedRepo"), Some("restricted"))),
        denied
    );
    assert_eq!(answer(refusal(403, None, None)), denied);
    assert_eq!(
        answer(refusal(
            401,
            None,
            Some("Invalid credentials in Authorization header")
        )),
        (401, json!("upstream_client_error"))
    );
    assert_eq!(
        answer(refusal(400, None, None)),
        (400, json!("upstream_client_error"))
    );
    assert_eq!(
        answer(refusal(500, None, None)),
        (502, json!("model_lookup_failed"))
    );
    let error = ApiError::from(refusal(410, None, None));
    assert_eq!(message(&error), "Hugging Face answered 410 for a/b");
    let no_answer = ApiError::from(HfError::ListNoAnswer {
        repo: "a/b".to_owned(),
        reason: "gone".to_owned(),
    });
    assert_eq!(no_answer.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        message(&no_answer),
        "Could not list the versions of a/b: contacting Hugging Face: gone"
    );

    // Verify `From<HfError> for ApiError` on upstream refusal statuses.
    let rate = ApiError::from(upstream_refused_error(429, b"slow down"));
    assert_eq!(rate.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(rate.object()["code"], json!("upstream_rate_limited"));
}
