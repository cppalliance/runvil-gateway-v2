use super::GitHub;
use super::Release;
use super::is_build_tag;
use super::newest;
use super::tag_allowed;
use super::usable;
use serde_json::json;
/// A release as GitHub lists it.
fn listed(tag: &str, published: Option<&str>, draft: bool, prerelease: bool) -> Release {
    let asset = format!("llama-{tag}-bin-win-cpu-x64.zip");
    serde_json::from_value(json!({
        "tag_name": tag,
        "name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "published_at": published,
        "assets": [{
            "name": asset,
            "size": 1,
            "digest": null,
            "browser_download_url": format!("https://example.invalid/{asset}"),
        }],
    }))
    .unwrap()
}

fn tag_of(releases: Vec<Release>) -> Option<String> {
    newest(releases).map(|release| release.tag_name)
}

#[test]
fn s13_4_latest_is_newest_b_release_by_published_date() {
    let releases = vec![
        listed("b12610", Some("2026-11-05T09:00:00Z"), false, true),
        listed("b12600", Some("2026-11-10T09:00:00Z"), false, true),
        listed("b12503", Some("2026-11-01T12:00:00Z"), false, true),
    ];
    assert_eq!(tag_of(releases), Some("b12600".to_owned()));
    // Of two published at the same moment, the one listed first.
    let same = vec![
        listed("b2", Some("2026-11-05T09:00:00Z"), false, true),
        listed("b1", Some("2026-11-05T09:00:00Z"), false, true),
    ];
    assert_eq!(tag_of(same), Some("b2".to_owned()));
    // A date not in GitHub's form, or none, counts as older than any.
    let odd = vec![
        listed("b3", Some("2026-11-05 10:30:00"), false, true),
        listed("b2", None, false, true),
        listed("b1", Some("2026-01-01T00:00:00Z"), false, true),
    ];
    assert_eq!(tag_of(odd), Some("b1".to_owned()));
    let undated = vec![
        listed("b3", None, false, true),
        listed("b2", None, false, true),
    ];
    assert_eq!(tag_of(undated), Some("b3".to_owned()));
    assert_eq!(tag_of(Vec::new()), None);
}

#[test]
fn s13_4_drafts_other_tags_and_releases_without_builds_are_skipped() {
    let mut without_builds = listed("b12700", Some("2026-11-20T00:00:00Z"), false, true);
    without_builds.assets[0].name = "llama-b12700-xcframework.zip".to_owned();
    let releases = vec![
        listed("b12800", None, true, true),
        listed("b12799", Some("2026-11-21T00:00:00Z"), true, true),
        listed("v1.0.0", Some("2026-11-21T00:00:00Z"), false, false),
        listed("b12x", Some("2026-11-21T00:00:00Z"), false, true),
        without_builds,
        listed("b12600", Some("2026-11-10T09:00:00Z"), false, true),
    ];
    assert_eq!(tag_of(releases), Some("b12600".to_owned()));
    assert!(!usable(&listed("b1", None, true, true)));
    assert!(usable(&listed("b1", None, false, true)));
    for tag in ["b1", "b12503"] {
        assert!(is_build_tag(tag), "{tag}");
    }
    for tag in ["b", "v1", "B12", "b12-1", "b1.0", "12503", ""] {
        assert!(!is_build_tag(tag), "{tag}");
    }
}

#[test]
fn s13_4_the_prerelease_mark_is_ignored() {
    let releases = vec![
        listed("b2", Some("2026-11-02T00:00:00Z"), false, true),
        listed("b1", Some("2026-11-01T00:00:00Z"), false, false),
    ];
    assert_eq!(tag_of(releases), Some("b2".to_owned()));
    let releases = vec![
        listed("b2", Some("2026-11-02T00:00:00Z"), false, false),
        listed("b1", Some("2026-11-01T00:00:00Z"), false, true),
    ];
    assert_eq!(tag_of(releases), Some("b2".to_owned()));
}

#[tokio::test]
async fn s13_4_a_tag_with_other_characters_is_refused_before_asking() {
    for tag in ["b1-rc_2.x", "B12"] {
        assert!(tag_allowed(tag), "{tag}");
    }
    // GitHub is out of reach, so any question would fail differently.
    let github = GitHub::new(Some("http://127.0.0.1:0"), None).unwrap();
    for tag in [
        "", "b1/../b2", "b1 b2", "b1?x=1", "b1%2f", "b\u{e9}1", "b1\n",
    ] {
        assert!(!tag_allowed(tag), "{tag:?}");
        assert_eq!(
            github.release(tag).await.unwrap_err().to_string(),
            format!("no published llama.cpp release is tagged {tag}")
        );
    }
    let error = github.release("b1").await.unwrap_err().to_string();
    assert!(error.starts_with("cannot reach GitHub"), "{error}");
}

#[test]
fn s13_8_the_release_list_asks_for_pages_of_100() {
    let github = GitHub::new(None, Some("secret-token")).unwrap();
    let request = github.list_request(3).unwrap();
    assert_eq!(
        request.url().as_str(),
        "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=100&page=3"
    );
    assert_eq!(request.headers()["accept"], "application/vnd.github+json");
    assert_eq!(request.headers()["authorization"], "Bearer secret-token");
}
