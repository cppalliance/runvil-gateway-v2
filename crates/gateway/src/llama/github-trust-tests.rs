use super::GitHub;
use super::chosen_api;
use super::trusted_file_address;
#[test]
fn s13_8_d620_which_github_address_is_used() {
    let local = "http://127.0.0.1:9";
    for test_build in [true, false] {
        // Unset or blank: GitHub itself; on this computer: as given.
        assert_eq!(
            chosen_api(None, test_build).unwrap(),
            "https://api.github.com"
        );
        assert_eq!(
            chosen_api(Some(" "), test_build).unwrap(),
            "https://api.github.com"
        );
        assert_eq!(chosen_api(Some(local), test_build).unwrap(), local);
        assert_eq!(
            chosen_api(Some("http://localhost:5/"), test_build).unwrap(),
            "http://localhost:5"
        );
        assert_eq!(
            chosen_api(Some("http://[::1]:5"), test_build).unwrap(),
            "http://[::1]:5"
        );
    }
    let elsewhere = [
        "https://evil.example",
        "http://192.168.1.20:8080",
        "http://127.0.0.1.example.com",
        "https://api.github.com",
        "not an address",
    ];
    // Test builds: refused.
    for given in elsewhere {
        let why = chosen_api(Some(given), true).unwrap_err();
        assert!(
            why.starts_with(&format!("RUNVIL_GITHUB_API_URL ({given}) is not used")),
            "{why}"
        );
    }
    // Release builds: not used; GitHub itself instead.
    for given in elsewhere {
        assert_eq!(
            chosen_api(Some(given), false).unwrap(),
            "https://api.github.com",
            "{given}"
        );
    }
}

#[test]
fn s13_8_d620_a_test_build_never_asks_a_github_off_this_computer() {
    let why = GitHub::new(Some("https://evil.example"), Some("t")).unwrap_err();
    assert!(why.contains("RUNVIL_GITHUB_API_URL"), "{why}");
    assert!(GitHub::new(Some("http://127.0.0.1:5000"), None).is_ok());
    assert!(GitHub::new(None, None).is_ok());
}

#[test]
fn s13_3_d620_only_github_s_own_hosts_are_trusted_for_the_file() {
    for (url, local_api, trusted) in [
        (
            "https://github.com/ggml-org/llama.cpp/releases/download/b1/x.zip",
            false,
            true,
        ),
        (
            "https://objects.githubusercontent.com/github-production-release-asset/x",
            false,
            true,
        ),
        (
            "https://release-assets.githubusercontent.com/github-production-release-asset/x",
            false,
            true,
        ),
        ("https://GitHub.com/x", false, true),
        ("https://github.com:443/x", false, true),
        ("http://github.com/x", false, false),
        ("https://github.com:8443/x", false, false),
        ("https://api.github.com/x", false, false),
        ("https://evil.example/x", false, false),
        ("https://github.com.evil.example/x", false, false),
        ("https://evil.example@github.com/x", false, false),
        ("https://:secret@github.com/x", false, false),
        ("http://127.0.0.1:5000/x", false, false),
        // A stand-in GitHub on this computer, only when the API is one too.
        ("http://127.0.0.1:5000/x", true, true),
        ("http://localhost:5000/x", true, true),
        ("http://[::1]:5000/x", true, true),
        ("http://evil.example/x", true, false),
        ("not an address", true, false),
    ] {
        assert_eq!(
            trusted_file_address(url, local_api),
            trusted,
            "{url} {local_api}"
        );
    }
    let github = GitHub::new(None, None).unwrap();
    assert!(github.trusts_file("https://github.com/x.zip"));
    assert!(!github.trusts_file("http://127.0.0.1:5000/x.zip"));
    let stand_in = GitHub::new(Some("http://127.0.0.1:5000"), None).unwrap();
    assert!(stand_in.trusts_file("http://127.0.0.1:5000/x.zip"));
    assert!(!stand_in.trusts_file("https://evil.example/x.zip"));
}

/// A stand-in on a loopback port: `/hop/<n>` sends the client to
/// `/hop/<n - 1>` until `/hop/0`, which answers 200; `/away` sends it to
/// `http://example.invalid/x`. Its address.
async fn redirecting() -> String {
    use axum::extract::Request;
    use axum::response::IntoResponse as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let base = address.clone();
    let app = axum::Router::new().fallback(move |request: Request| {
        let base = base.clone();
        async move {
            let path = request.uri().path().to_owned();
            let to = match path.strip_prefix("/hop/") {
                Some("0") => return "arrived".into_response(),
                Some(left) => {
                    let left: u32 = left.parse().unwrap();
                    format!("{base}/hop/{}", left - 1)
                }
                None => "http://example.invalid/x".to_owned(),
            };
            (axum::http::StatusCode::FOUND, [("location", to)]).into_response()
        }
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

#[tokio::test]
async fn s13_3_d620_redirects_go_only_to_github_and_at_most_five() {
    let address = redirecting().await;
    let stand_in = GitHub::new(Some(&address), None).unwrap();
    let client = stand_in.client();
    // Five redirects are followed.
    let answer = client.get(format!("{address}/hop/5")).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.text().await.unwrap(), "arrived");
    // A sixth is not.
    let why = super::chain(
        &client
            .get(format!("{address}/hop/6"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(why.contains("too many redirects"), "{why}");
    // Nor one to an address that is not GitHub's.
    let why = super::chain(
        &client
            .get(format!("{address}/away"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(
        why.contains(
            "a redirect to http://example.invalid/x, which is not one of GitHub's addresses"
        ),
        "{why}"
    );
    // With GitHub itself as the API, a redirect to this computer is not
    // followed either.
    let github = GitHub::new(None, None).unwrap();
    let why = super::chain(
        &github
            .client()
            .get(format!("{address}/hop/1"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(
        why.contains("which is not one of GitHub's addresses"),
        "{why}"
    );
}
