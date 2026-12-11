use super::fetch;
use super::hub::Hub;
use super::hub::encode_part;
use super::hub::encode_path;
use super::is_path_or_link;
use super::list::Advice;
use super::list::RepoFile;
use super::list::next_link;
use super::list::status_text;
use super::progress_text;
use super::record;
use super::record::Record;
use super::record::has_counted_copy;
use super::record::record_path;
use crate::llama::scratch::Scratch;
use crate::llama::server::CANCELLED;
use reqwest::StatusCode;
use reqwest::Url;
use std::fs;
fn may_carry(base: &str, url: &str) -> bool {
    Hub::new(base, Some("t"))
        .unwrap()
        .may_carry_token(&Url::parse(url).unwrap())
}

#[test]
fn s18_35_the_progress_text_names_the_model_and_its_whole_percent() {
    let name = "Qwen/Qwen3-4B-GGUF:Q4_K_M";
    assert_eq!(progress_text(name, 0, None), format!("Downloading {name}"));
    assert_eq!(
        progress_text(name, 0, Some(0)),
        format!("Downloading {name}")
    );
    assert_eq!(
        progress_text(name, 0, Some(3)),
        format!("Downloading {name} 0%")
    );
    assert_eq!(
        progress_text(name, 2, Some(3)),
        format!("Downloading {name} 66%")
    );
    assert_eq!(
        progress_text(name, 999, Some(1000)),
        format!("Downloading {name} 99%")
    );
    assert_eq!(
        progress_text(name, 3, Some(3)),
        format!("Downloading {name}")
    );
}

#[test]
fn s17_4_the_token_goes_only_to_the_hugging_face_address() {
    let base = "https://huggingface.co";
    assert!(may_carry(
        base,
        "https://huggingface.co/api/models/a/b/tree/main"
    ));
    assert!(may_carry(
        base,
        "https://HuggingFace.co:443/a/b/resolve/main/x.gguf"
    ));
    assert!(!may_carry(base, "http://huggingface.co/a"));
    assert!(!may_carry(base, "https://huggingface.co:8443/a"));
    assert!(!may_carry(base, "https://cdn-lfs.huggingface.co/a"));
    assert!(!may_carry(base, "https://cas-bridge.xethub.hf.co/a"));
    let mirror = "http://127.0.0.1:9000/mirror";
    assert!(may_carry(mirror, "http://127.0.0.1:9000/mirror"));
    assert!(may_carry(mirror, "http://127.0.0.1:9000/mirror/a/b"));
    assert!(!may_carry(mirror, "http://127.0.0.1:9000/mirrors/a"));
    assert!(!may_carry(mirror, "http://127.0.0.1:9001/mirror/a"));
    assert!(!may_carry(mirror, "http://localhost:9000/mirror/a"));
}

#[test]
fn s17_3_path_parts_are_percent_encoded_one_by_one() {
    assert_eq!(encode_part("Qwen3-4B-GGUF"), "Qwen3-4B-GGUF");
    assert_eq!(encode_part("a b/c%"), "a%20b%2Fc%25");
    assert_eq!(encode_path("sub dir/X Q4.gguf"), "sub%20dir/X%20Q4.gguf");
}

#[test]
fn s17_3_the_next_page_is_the_link_part_marked_next() {
    assert_eq!(
        next_link("<http://h/api?cursor=2>; rel=\"next\""),
        Some("http://h/api?cursor=2".to_owned())
    );
    assert_eq!(
        next_link("<http://h/p1>; rel=\"prev\", <http://h/p3>; rel=\"next\""),
        Some("http://h/p3".to_owned())
    );
    assert_eq!(next_link("<http://h/p1>; rel=\"prev\""), None);
}

#[test]
fn s17_3_error_texts() {
    let repo = "Qwen/Qwen3-4B-GGUF";
    for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
        assert_eq!(
            status_text(repo, status, Advice::Settings),
            format!(
                "Hugging Face refused access to {repo} ({}). If it is gated or private, accept its license on huggingface.co and save a Hugging Face token in Settings or set HF_TOKEN.",
                status.as_u16()
            )
        );
    }
    assert_eq!(
        status_text(repo, StatusCode::NOT_FOUND, Advice::Header),
        format!("{repo} was not found on Hugging Face (404)")
    );
    assert_eq!(
        status_text(repo, StatusCode::BAD_GATEWAY, Advice::Header),
        format!("Hugging Face answered 502 for {repo}")
    );
}

#[test]
fn s18_4_a_download_with_the_caller_s_own_token_advises_the_header() {
    let repo = "acme/Locked-GGUF";
    for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
        assert_eq!(
            status_text(repo, status, Advice::Header),
            format!(
                "Hugging Face refused access to {repo} ({}). If it is gated or private, accept its license on huggingface.co and send a Hugging Face access token in the X-Runvil-HF-Token header.",
                status.as_u16()
            )
        );
    }
    // A hub advises Settings unless told the token is the caller's own.
    let hub = Hub::new("http://127.0.0.1:9", Some("t")).unwrap();
    assert_eq!(hub.advice(), Advice::Settings);
    assert_eq!(hub.advising(Advice::Header).advice(), Advice::Header);
}

#[test]
fn s18_2_only_hugging_face_sources_are_downloaded() {
    assert!(!is_path_or_link("Qwen/Qwen3-4B-GGUF:Q4_K_M"));
    for source in [
        "https://example.com/x.gguf",
        "C:\\models\\x.gguf",
        "D:/x",
        "/models/x",
        "\\\\server\\x",
        "models/x.GGUF",
    ] {
        assert!(is_path_or_link(source), "{source}");
    }
}

fn file(path: &str, size: u64, sha256: Option<&str>) -> RepoFile {
    RepoFile {
        path: path.to_owned(),
        size,
        sha256: sha256.map(str::to_owned),
    }
}

#[test]
fn s18_6_s17_18_the_record_says_which_copies_count() {
    let dir = Scratch::new("record");
    let repo_dir = dir.join("Qwen").join("Qwen3-4B-GGUF");
    let wanted = file("sub/X-Q4_K_M.gguf", 3, Some("AA"));
    // No copy, then a copy of another size: neither counts.
    assert!(!has_counted_copy(&repo_dir, &wanted));
    fs::create_dir_all(repo_dir.join("sub")).unwrap();
    fs::write(repo_dir.join("sub").join("X-Q4_K_M.gguf"), b"abcd").unwrap();
    assert!(!has_counted_copy(&repo_dir, &wanted));
    // The right size and no record: known only by its size, so it counts.
    fs::write(repo_dir.join("sub").join("X-Q4_K_M.gguf"), b"abc").unwrap();
    assert!(has_counted_copy(&repo_dir, &wanted));
    // A record naming another checksum at that path and size: it does not.
    record::write(
        &repo_dir,
        "Q4_K_M",
        &[file("sub/X-Q4_K_M.gguf", 3, Some("bb"))],
        None,
    );
    assert!(!has_counted_copy(&repo_dir, &wanted));
    record::write(
        &repo_dir,
        "Q4_K_M",
        &[file("sub/X-Q4_K_M.gguf", 3, Some("aa"))],
        None,
    );
    assert!(has_counted_copy(&repo_dir, &wanted));
    let text = fs::read_to_string(record_path(&repo_dir, "Q4_K_M")).unwrap();
    let written: Record = serde_json::from_str(&text).unwrap();
    assert_eq!(written.model.len(), 1);
    assert_eq!(written.mmproj, None);
    assert!(written.helpers.is_empty());
    assert!(
        text.starts_with("{\n  \"model\": [\n    {\n      \"path\": \"sub/X-Q4_K_M.gguf\",\n      \"size\": 3,\n      \"sha256\": \"aa\""),
        "{text}"
    );
}

#[tokio::test]
async fn s18_17_s18_5_a_checked_file_is_not_placed_once_its_download_is_cancelled() {
    let dir = Scratch::new("fetch-not-placed");
    let target = dir.join("X-Q4_K_M.gguf");
    let part = dir.join("X-Q4_K_M.gguf.part");
    fs::write(&part, b"abc").unwrap();
    let listed = file("X-Q4_K_M.gguf", 3, None);
    let hub = Hub::new("http://127.0.0.1:9", None).unwrap();
    let wanted = fetch::Wanted {
        repo: "a/b",
        file: &listed,
        target: &target,
    };
    // Checked, but its job was cancelled: not placed, kept for later.
    let refused = fetch::fetch(&hub, wanted, &mut |_| {}, &|| false).await;
    assert_eq!(refused, Err(CANCELLED.to_owned()));
    assert!(!target.exists());
    assert_eq!(fs::read(&part).unwrap(), b"abc");
    // Next time it is placed.
    fetch::fetch(&hub, wanted, &mut |_| {}, &|| true)
        .await
        .unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"abc");
    assert!(!part.exists());
}

#[test]
fn s3_15_a_place_never_shows_its_token() {
    let place = super::Place {
        models_dir: std::path::Path::new("models"),
        hf_base_url: "http://127.0.0.1:9",
        token: Some("hf_place_secret"),
        advice: super::list::Advice::Header,
    };
    let shown = format!("{place:?}");
    assert!(!shown.contains("hf_place_secret"), "{shown}");
    assert!(shown.contains("<hidden>"), "{shown}");
}
