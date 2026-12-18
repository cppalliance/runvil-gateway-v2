use super::asset_name;
use super::chosen_api;
#[cfg(any(windows, target_os = "linux"))]
use super::ensure;
use super::fetch;
#[cfg(any(windows, target_os = "linux"))]
use super::program_name;
use super::published_sha256;
#[cfg(any(windows, target_os = "linux"))]
use super::record_name;
use super::trusted_file_address;
use crate::llama::scratch::Scratch;
#[cfg(any(windows, target_os = "linux"))]
use sha2::Digest as _;
#[cfg(any(windows, target_os = "linux"))]
use sha2::Sha256;
#[cfg(any(windows, target_os = "linux"))]
use std::fs;
#[cfg(any(windows, target_os = "linux"))]
use std::sync::Arc;
#[cfg(any(windows, target_os = "linux"))]
use std::sync::Mutex;
const SUM: &str = "555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113";

#[test]
fn s3_21_the_release_file_for_each_computer() {
    for (os, arch, name) in [
        ("windows", "x86_64", Some("cloudflared-windows-amd64.exe")),
        ("windows", "aarch64", Some("cloudflared-windows-amd64.exe")),
        ("windows", "x86", Some("cloudflared-windows-386.exe")),
        ("linux", "x86_64", Some("cloudflared-linux-amd64")),
        ("linux", "aarch64", Some("cloudflared-linux-arm64")),
        ("macos", "aarch64", None),
        ("freebsd", "x86_64", None),
    ] {
        assert_eq!(asset_name(os, arch), name, "{os} {arch}");
    }
}

#[test]
fn s3_21_the_checksum_is_read_from_the_release_notes() {
    let body = format!(
        "## Changes\n- fixed things\n\nSHA256 Checksums:\n```\ncloudflared-windows-386.exe: {}\ncloudflared-windows-amd64.exe: {SUM}\n```\n",
        "a".repeat(64)
    );
    assert_eq!(
        published_sha256(&body, "cloudflared-windows-amd64.exe").as_deref(),
        Some(SUM)
    );
    let upper = format!("- cloudflared-linux-amd64: {}", SUM.to_ascii_uppercase());
    assert_eq!(
        published_sha256(&upper, "cloudflared-linux-amd64").as_deref(),
        Some(SUM)
    );
    for body in [
        "",
        "cloudflared-windows-amd64.exe: abc",
        "cloudflared-windows-amd64.exe.msi: 555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113",
        "other: 555b46c85582461d189cac30d14ad05480d612613801be9f110b8ce08c5b2113",
    ] {
        assert_eq!(
            published_sha256(body, "cloudflared-windows-amd64.exe"),
            None,
            "{body}"
        );
    }
}

/// A stand-in for GitHub and its file host on a loopback port: its
/// address, and the answers by path (status and body), set after it starts
/// so they can hold its address.
#[cfg(any(windows, target_os = "linux"))]
type Answers = Arc<Mutex<Served>>;

/// Answers by path: status and body.
#[cfg(any(windows, target_os = "linux"))]
type Served = Vec<(String, u16, Vec<u8>)>;

#[cfg(any(windows, target_os = "linux"))]
async fn github() -> (String, Answers) {
    use axum::extract::Request;
    use axum::response::IntoResponse as _;
    let answers: Answers = Arc::default();
    let shared = Arc::clone(&answers);
    let app = axum::Router::new().fallback(move |request: Request| {
        let shared = Arc::clone(&shared);
        async move {
            let path = request.uri().path().to_owned();
            let found = shared
                .lock()
                .unwrap()
                .iter()
                .find(|(wanted, _, _)| *wanted == path)
                .map(|(_, status, body)| (*status, body.clone()));
            match found {
                // A 302's body is where it sends the client.
                Some((302, to)) => (
                    axum::http::StatusCode::FOUND,
                    [("location", String::from_utf8(to).unwrap())],
                )
                    .into_response(),
                Some((status, body)) => {
                    (axum::http::StatusCode::from_u16(status).unwrap(), body).into_response()
                }
                None => axum::http::StatusCode::NOT_FOUND.into_response(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, answers)
}

/// The latest release of `cloudflared` at `api`, holding `file` for this
/// computer, its notes publishing `sum` (none: no checksum).
#[cfg(any(windows, target_os = "linux"))]
fn release(api: &str, file: &[u8], sum: Option<&str>) -> Vec<(String, u16, Vec<u8>)> {
    let name = asset_name(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let body = sum.map_or_else(String::new, |sum| {
        format!("SHA256 Checksums:\n{name}: {sum}\n")
    });
    let json = serde_json::json!({
        "tag_name": "2026.11.2",
        "body": body,
        "assets": [{
            "name": name,
            "size": file.len(),
            "browser_download_url": format!("{api}/files/{name}"),
        }],
    });
    vec![
        (
            "/repos/cloudflare/cloudflared/releases/latest".to_owned(),
            200,
            json.to_string().into_bytes(),
        ),
        (format!("/files/{name}"), 200, file.to_vec()),
    ]
}

#[cfg(any(windows, target_os = "linux"))]
fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").unwrap();
            text
        })
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn s3_21_cloudflared_is_downloaded_checked_and_put_in_its_folder() {
    let scratch = Scratch::new("tunnel_download_ok");
    let folder = scratch.join("cloudflared");
    let file = b"the program".to_vec();
    let (api, answers) = github().await;
    *answers.lock().unwrap() = release(&api, &file, Some(&sha256(&file)));
    let placed = fetch(Some(&api), &folder).await.unwrap();
    assert_eq!(placed, folder.join(program_name()));
    assert_eq!(fs::read(&placed).unwrap(), file);
    // Only the program and its record are left: the download folder is
    // gone.
    let mut left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            std::ffi::OsString::from(program_name()),
            std::ffi::OsString::from(record_name()),
        ]
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn s3_21_on_unix_the_downloaded_program_is_executable() {
    use std::os::unix::fs::PermissionsExt as _;
    let scratch = Scratch::new("tunnel_download_executable");
    let folder = scratch.join("cloudflared");
    let file = b"the program".to_vec();
    let (api, answers) = github().await;
    *answers.lock().unwrap() = release(&api, &file, Some(&sha256(&file)));
    let placed = fetch(Some(&api), &folder).await.unwrap();
    let mode = fs::metadata(&placed).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn s3_21_a_wrong_or_missing_checksum_or_release_keeps_no_program() {
    let scratch = Scratch::new("tunnel_download_refused");
    let folder = scratch.join("cloudflared");
    let file = b"the program".to_vec();
    let (api, answers) = github().await;
    let wrong = "0".repeat(64);
    let cases: Vec<(Served, &str)> = vec![
        (release(&api, &file, Some(&wrong)), "checksum mismatch"),
        (release(&api, &file, None), "publishes no checksum for"),
        (
            Vec::new(),
            "cannot read Cloudflare's latest release (GitHub answered 404",
        ),
        (
            vec![(
                "/repos/cloudflare/cloudflared/releases/latest".to_owned(),
                200,
                br#"{"tag_name": "2026.11.2", "body": "", "assets": []}"#.to_vec(),
            )],
            "Cloudflare's release 2026.11.2 has no cloudflared-",
        ),
    ];
    for (served, said) in cases {
        *answers.lock().unwrap() = served;
        let why = fetch(Some(&api), &folder).await.unwrap_err();
        assert!(why.contains(said), "{why}");
        assert!(!folder.join(program_name()).exists(), "{said}");
        assert!(!folder.join("download").exists(), "{said}");
    }
}

#[tokio::test]
async fn s3_21_test_builds_never_download_from_off_this_computer() {
    let scratch = Scratch::new("tunnel_download_off_computer");
    let folder = scratch.join("cloudflared");
    for api in [
        None,
        Some("https://api.github.com"),
        Some("http://example.com"),
    ] {
        let why = fetch(api, &folder).await.unwrap_err();
        assert!(
            why.starts_with("test builds never download cloudflared from "),
            "{why}"
        );
    }
    assert!(!folder.exists());
}

#[test]
fn s3_21_only_github_s_own_hosts_are_trusted_for_the_file() {
    for (url, loopback, trusted) in [
        (
            "https://github.com/cloudflare/cloudflared/releases/download/1/x.exe",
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
        ("http://github.com/x", false, false),
        ("https://github.com:8443/x", false, false),
        ("https://evil.example/x", false, false),
        ("https://github.com.evil.example/x", false, false),
        ("https://evil.example@github.com/x", false, false),
        ("http://127.0.0.1:5000/x", false, false),
        // A stand-in GitHub on this computer, only when the API is one too.
        ("http://127.0.0.1:5000/x", true, true),
        ("http://localhost:5000/x", true, true),
        ("http://evil.example/x", true, false),
        ("not an address", true, false),
    ] {
        assert_eq!(
            trusted_file_address(url, loopback),
            trusted,
            "{url} {loopback}"
        );
    }
}

#[test]
fn s3_21_r42_which_github_address_is_used() {
    let local = "http://127.0.0.1:9";
    // Test builds: only an address on this computer.
    assert_eq!(chosen_api(Some(local), true).unwrap(), local);
    for given in [
        None,
        Some("https://api.github.com"),
        Some("https://evil.example"),
    ] {
        let why = chosen_api(given, true).unwrap_err();
        assert!(
            why.starts_with("test builds never download cloudflared from "),
            "{why}"
        );
    }
    // Release builds: GitHub itself, or an address on this computer; any
    // other is not used.
    assert_eq!(chosen_api(None, false).unwrap(), "https://api.github.com");
    assert_eq!(chosen_api(Some(local), false).unwrap(), local);
    assert_eq!(
        chosen_api(Some("https://evil.example"), false).unwrap(),
        "https://api.github.com"
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn s3_21_a_file_off_github_s_hosts_or_sent_there_is_refused() {
    let scratch = Scratch::new("tunnel_download_untrusted");
    let folder = scratch.join("cloudflared");
    let file = b"the program".to_vec();
    let name = asset_name(std::env::consts::OS, std::env::consts::ARCH).unwrap();
    let (api, answers) = github().await;
    // Listed at another host.
    let mut served = release("https://evil.example", &file, Some(&sha256(&file)));
    *answers.lock().unwrap() = served.clone();
    let why = fetch(Some(&api), &folder).await.unwrap_err();
    assert!(why.contains("is not one of GitHub's"), "{why}");
    // Sent on to another host by a redirect.
    served = release(&api, &file, Some(&sha256(&file)));
    served[1] = (
        format!("/files/{name}"),
        302,
        b"http://example.invalid/x".to_vec(),
    );
    *answers.lock().unwrap() = served;
    let why = fetch(Some(&api), &folder).await.unwrap_err();
    assert!(why.contains("redirect"), "{why}");
    assert!(!folder.join(program_name()).exists());
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn s3_21_the_kept_program_is_checked_against_its_record_before_each_start() {
    let scratch = Scratch::new("tunnel_download_record");
    let folder = scratch.join("cloudflared");
    let file = b"the program".to_vec();
    let (api, answers) = github().await;
    *answers.lock().unwrap() = release(&api, &file, Some(&sha256(&file)));
    // Downloaded: the record holds its checksum.
    let program = ensure(Some(&api), &folder).await.unwrap();
    let record = folder.join(record_name());
    assert_eq!(fs::read_to_string(&record).unwrap().trim(), sha256(&file));
    // Kept and matching: used as it is, with no request.
    answers.lock().unwrap().clear();
    assert_eq!(ensure(Some(&api), &folder).await.unwrap(), program);
    // Changed, or without its record: removed, so it cannot be used.
    for spoil in ["changed", "no record"] {
        if spoil == "changed" {
            fs::write(&program, b"something else").unwrap();
        } else {
            fs::remove_file(&record).unwrap();
        }
        let why = ensure(Some(&api), &folder).await.unwrap_err();
        assert!(why.contains("404"), "{spoil}: {why}");
        assert!(!program.exists(), "{spoil}");
        assert!(!record.exists(), "{spoil}");
        // Downloaded again, checked.
        *answers.lock().unwrap() = release(&api, &file, Some(&sha256(&file)));
        ensure(Some(&api), &folder).await.unwrap();
        assert_eq!(fs::read(&program).unwrap(), file, "{spoil}");
        answers.lock().unwrap().clear();
    }
}
