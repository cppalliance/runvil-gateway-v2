use super::Search;
use super::answer;
use super::ask_tests::http;
use super::ask_tests::message;
use super::ask_tests::serving;
use super::ask_tests::settings;
use crate::http::error::ApiError;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
use std::time::Duration;
fn post(body: &str) -> Request {
    Request::post("/v1/tools/web_search")
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// The search's answer to `body`: the reply as JSON, or the error.
async fn searched(search: &Search, body: &str) -> Result<Value, ApiError> {
    answer(search, post(body))
        .await
        .map(|reply| serde_json::to_value(reply).unwrap())
}

fn search_at(base_url: Option<&str>) -> Search {
    let search = Search::new().unwrap();
    search.set(base_url.map(settings));
    search
}

#[tokio::test]
async fn c6_2_s23_8_with_no_section_the_route_is_404_not_found() {
    let search = search_at(None);
    for body in [r#"{"query": "rust"}"#, r#"{"query": "   "}"#, "not json"] {
        let error = searched(&search, body).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::NOT_FOUND, "{body}");
        assert_eq!(error.code(), "not_found");
        assert_eq!(error.object()["type"], "invalid_request_error");
        assert_eq!(
            message(&error),
            "web_search: web search is not set up: add a [tools.web_search] section to gateway.toml"
        );
    }
}

#[tokio::test]
async fn c6_2_s23_9_a_bad_request_is_400_malformed_request_before_the_provider_is_asked() {
    let (address, heads) = serving(http("200 OK", b"{}"), Duration::ZERO).await;
    let search = search_at(Some(&address));
    for (body, said) in [
        (r#"{"query": "   "}"#, "web_search: query is empty"),
        ("not json", "web_search: the body is not valid JSON"),
        (
            r#"{"query": "x", "pages": 2}"#,
            "web_search: unknown field \"pages\"",
        ),
        (r#"["x"]"#, "web_search: the body must be a JSON object"),
    ] {
        let error = searched(&search, body).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(error.code(), "malformed_request");
        assert_eq!(message(&error), said);
    }
    assert!(heads.lock().unwrap().is_empty(), "the provider was asked");
}

#[tokio::test]
async fn s23_9_s2_2_with_no_key_in_effect_the_route_is_503_upstream_unavailable() {
    let (address, heads) = serving(http("200 OK", b"{}"), Duration::ZERO).await;
    let search = Search::new().unwrap();
    let mut keyless = settings(&address);
    keyless.api_key = None;
    search.set(Some(keyless));
    let error = searched(&search, r#"{"query": "rust"}"#).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(error.code(), "upstream_unavailable");
    assert_eq!(error.object()["type"], "server_error");
    assert_eq!(
        message(&error),
        "web_search: no API key is set for the search provider"
    );
    // A bad request is still 400 first.
    let error = searched(&search, r#"{"query": ""}"#).await.unwrap_err();
    assert_eq!(error.code(), "malformed_request");
    assert!(heads.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s23_9_c6_1_a_search_gives_the_cleaned_reply() {
    let body = br#"{"web": {"results": [
        {"url": "https://a.example/1?utm_source=x&id=2"},
        {"url": "ftp://b.example/2"},
        {"url": "https://a.example/3"},
        {"url": "https://a.example/4"}
    ]}}"#;
    let (address, heads) = serving(http("200 OK", body), Duration::ZERO).await;
    let search = search_at(Some(&address));
    let reply = searched(&search, r#"{"query": "  rust news ", "count": 5}"#)
        .await
        .unwrap();
    assert_eq!(
        reply,
        json!({"query": "rust news", "results": [
            {"title": "", "url": "https://a.example/1?id=2", "description": "",
             "site_name": "a.example", "extra_snippets": []},
            {"title": "", "url": "https://a.example/3", "description": "",
             "site_name": "a.example", "extra_snippets": []},
        ]})
    );
    let heads = heads.lock().unwrap();
    assert_eq!(heads.len(), 1);
    assert!(
        heads[0].starts_with("GET /web/search?q=rust+news&count=15&extra_snippets=true "),
        "{}",
        heads[0]
    );
}

#[tokio::test]
async fn s23_9_c6_1_titles_descriptions_snippets_age_and_site_name_come_back_cleaned() {
    // Milestones 16.38 and 19.15: Brave's `title`, `description`,
    // `extra_snippets`, `age` and `profile.name`, cleaned by step 4
    // (markup, spaces, references, lengths).
    let long_title = "T".repeat(600);
    let snippets: Vec<String> = (0..10).map(|n| format!("<i>s{n}</i>")).collect();
    let body = json!({"web": {"results": [
        {
            "title": "  <b>Rust</b> &amp;\n  you ",
            "url": "https://a.example/1",
            "description": "The <strong>Rust</strong> language &#39;24&hellip;",
            "extra_snippets": snippets,
            "age": " 2 <i>days</i>  ago ",
            "profile": {"name": "A &amp; Example"},
        },
        {"title": long_title, "url": "https://b.example/2", "description": "d".repeat(5000),
         "extra_snippets": ["x".repeat(2000)]},
    ]}})
    .to_string();
    let (address, _) = serving(http("200 OK", body.as_bytes()), Duration::ZERO).await;
    let search = search_at(Some(&address));
    let reply = searched(&search, r#"{"query": "rust"}"#).await.unwrap();
    let first: Vec<String> = (0..8).map(|n| format!("s{n}")).collect();
    assert_eq!(
        reply["results"][0],
        json!({"title": "Rust & you", "url": "https://a.example/1",
               "description": "The Rust language '24\u{2026}", "age": "2 days ago",
               "site_name": "A & Example", "extra_snippets": first})
    );
    let second = &reply["results"][1];
    assert_eq!(second["title"], "T".repeat(512));
    assert_eq!(second["description"], "d".repeat(4096));
    assert_eq!(second["extra_snippets"], json!(["x".repeat(1024)]));
    assert_eq!(second["site_name"], "b.example");
    assert!(second.get("age").is_none());
}

#[tokio::test]
async fn s23_8_s2_9_the_search_in_effect_is_used_from_the_next_request() {
    let (address, _) = serving(http("200 OK", b"{}"), Duration::ZERO).await;
    let search = search_at(None);
    let body = r#"{"query": "rust"}"#;
    assert_eq!(
        searched(&search, body).await.unwrap_err().code(),
        "not_found"
    );
    search.set(Some(settings(&address)));
    assert_eq!(
        searched(&search, body).await.unwrap(),
        json!({"query": "rust", "results": []})
    );
    search.set(None);
    assert_eq!(
        searched(&search, body).await.unwrap_err().code(),
        "not_found"
    );
}
