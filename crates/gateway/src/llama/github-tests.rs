use super::Asset;
use super::GitHub;
use super::Release;
use super::has_build_files;
use super::refused;
use super::token_allowed;
use reqwest::StatusCode;
fn asset(name: &str, digest: Option<&str>) -> Asset {
    Asset {
        name: name.to_owned(),
        size: 1,
        digest: digest.map(str::to_owned),
        browser_download_url: format!("https://example.invalid/{name}"),
    }
}

#[test]
fn s13_8_a_token_goes_only_to_api_github_com_over_https_on_443() {
    assert!(token_allowed("https://api.github.com"));
    assert!(token_allowed("https://api.github.com:443/"));
    assert!(token_allowed("HTTPS://API.GITHUB.COM"));
    for api in [
        "http://api.github.com",
        "https://api.github.com:8443",
        "https://github.com",
        "https://api.github.com.example.com",
        "https://user:pass@api.github.com",
        "http://127.0.0.1:5000",
        "not a url",
    ] {
        assert!(!token_allowed(api), "{api}");
    }
}

#[test]
fn s13_8_the_address_defaults_to_github_and_a_token_is_dropped_elsewhere() {
    let github = GitHub::new(None, Some("t")).unwrap();
    assert_eq!(github.api, "https://api.github.com");
    assert_eq!(github.token.as_deref(), Some("t"));
    let fake = GitHub::new(Some("http://127.0.0.1:5000/"), Some("t")).unwrap();
    assert_eq!(fake.api, "http://127.0.0.1:5000");
    assert_eq!(fake.token, None);
    let blank = GitHub::new(Some(" "), Some(" ")).unwrap();
    assert_eq!(blank.api, "https://api.github.com");
    assert_eq!(blank.token, None);
}

#[test]
fn s13_8_refusals_name_the_status() {
    for code in [403, 429] {
        assert_eq!(
            refused(StatusCode::from_u16(code).unwrap()),
            format!(
                "GitHub refused the request ({code}); it may be rate limiting. Set GH_TOKEN to a GitHub token and try again"
            )
        );
    }
    assert_eq!(
        refused(StatusCode::BAD_GATEWAY),
        "GitHub answered 502 Bad Gateway"
    );
}

#[test]
fn s13_11_only_a_sha256_digest_of_64_hex_digits_counts() {
    let hex = "AB".repeat(32);
    assert_eq!(
        asset("a", Some(&format!("sha256:{hex}"))).sha256(),
        Some("ab".repeat(32))
    );
    for digest in [
        None,
        Some(format!("sha512:{hex}")),
        Some(format!("sha256:{}", &hex[1..])),
        Some(format!("sha256:{}zz", &hex[2..])),
        Some(hex.clone()),
    ] {
        assert_eq!(asset("a", digest.as_deref()).sha256(), None, "{digest:?}");
    }
}

#[test]
fn s13_4_a_release_without_build_files_counts_as_missing() {
    let release = |names: &[&str]| Release {
        tag_name: "b12503".to_owned(),
        draft: false,
        published_at: None,
        assets: names.iter().map(|name| asset(name, None)).collect(),
    };
    assert!(!has_build_files(&release(&[])));
    assert!(!has_build_files(&release(&[
        "notes.txt",
        "llama-b12503-xcframework.zip"
    ])));
    assert!(!has_build_files(&release(&[
        "llama-b1-bin-win-cpu-x64.zip"
    ])));
    assert!(has_build_files(&release(&[
        "llama-b12503-bin-win-cpu-x64.zip"
    ])));
    assert!(has_build_files(&release(&[
        "llama-b12503-bin-ubuntu-x64.tar.gz"
    ])));
}

#[test]
fn s13_8_the_release_request_asks_for_github_json_and_carries_an_allowed_token() {
    let github = GitHub::new(None, Some("secret-token")).unwrap();
    let request = github.release_request("b12503").unwrap();
    assert_eq!(
        request.url().as_str(),
        "https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/b12503"
    );
    let headers = request.headers();
    assert_eq!(headers["accept"], "application/vnd.github+json");
    assert_eq!(headers["authorization"], "Bearer secret-token");
    assert!(
        headers["user-agent"]
            .to_str()
            .unwrap()
            .starts_with("runvil-gateway/")
    );
}
