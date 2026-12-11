use super::preview_body;
use super::remove_refused;
use super::valid_repo;
use super::valid_version;
use crate::library::remove::Refusal;
use serde_json::Value;
use serde_json::json;
use std::path::PathBuf;
fn object(value: Value) -> serde_json::Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => unreachable!(),
    }
}

#[test]
fn s19_28_repo_names_follow_s17_17_s_rule() {
    for repo in ["Qwen/Qwen3-4B-GGUF", "gpt2", "a_b/c.d"] {
        assert!(valid_repo(repo), "{repo}");
    }
    for repo in [
        "", "a/b/c", "../x", "a/..", "a//b", "-a/b", "a/b.git", "a b/c", "a/",
    ] {
        assert!(!valid_repo(repo), "{repo}");
    }
}

#[test]
fn s19_28_version_names_are_checked() {
    for version in ["Q4_K_M", "UD-Q4_K_XL", "BF16/part", "q8 0"] {
        assert!(valid_version(version), "{version}");
    }
    let long = "a".repeat(513);
    for version in [
        " Q4",
        "Q4 ",
        "a//b",
        "./x",
        "x/..",
        "/x",
        "a\u{7}",
        long.as_str(),
    ] {
        assert!(!valid_version(version), "{version:?}");
    }
}

#[test]
fn s19_28_a_blank_version_means_the_whole_repo_and_bad_bodies_are_refused() {
    let read = |value: Value| preview_body(&object(value));
    assert_eq!(
        read(json!({"repo": "acme/Eyes", "version": "  "})).unwrap(),
        ("acme/Eyes".to_owned(), None)
    );
    assert_eq!(
        read(json!({"repo": "acme/Eyes", "version": null})).unwrap(),
        ("acme/Eyes".to_owned(), None)
    );
    assert_eq!(
        read(json!({"repo": "acme/Eyes", "version": "Q8_0"})).unwrap(),
        ("acme/Eyes".to_owned(), Some("Q8_0".to_owned()))
    );
    let message = |value: Value| read(value).unwrap_err().object()["message"].clone();
    assert_eq!(
        message(json!({"repo": "../x"})),
        json!("Invalid repo: '../x'")
    );
    assert_eq!(
        message(json!({"repo": "a/b", "version": "x/../y"})),
        json!("Invalid version: 'x/../y'")
    );
    for bad in [
        json!({}),
        json!({"repo": 1}),
        json!({"repo": "a/b", "version": 3}),
    ] {
        let error = read(bad.clone()).unwrap_err();
        assert_eq!(error.status(), 400, "{bad}");
        assert_eq!(error.object()["code"], json!("malformed_request"));
    }
}

#[test]
fn s19_24_s3_10_refusals_use_the_spec_s_words_and_hide_paths_from_the_key() {
    let shown = |name: &str| name.to_owned();
    let check = |refusal: Refusal, paths: bool, status: u16, code: &str, text: &str| {
        let error = remove_refused(refusal, shown, paths);
        assert_eq!(error.status(), status);
        let body = error.object();
        assert_eq!(body["code"], json!(code));
        assert_eq!(body["type"], json!("invalid_request_error"));
        assert_eq!(body["message"], json!(text));
    };
    check(
        Refusal::NotOnDisk("Qwen3-4B".to_owned()),
        true,
        409,
        "not_on_disk",
        "'Qwen3-4B' has no files on disk",
    );
    check(
        Refusal::SetByPath("Mine".to_owned()),
        true,
        409,
        "not_removable",
        "'Mine' was not removed: it is a file you set in gateway.toml; the Gateway does not delete it",
    );
    check(
        Refusal::InHfCache("acme/Tiny-GGUF:Q8_0".to_owned()),
        true,
        409,
        "not_removable",
        "'acme/Tiny-GGUF:Q8_0' was not removed: it is stored in the Hugging Face cache, outside the Gateway's models folder; it is not removed here",
    );
    check(
        Refusal::NoModelsFolder,
        true,
        409,
        "not_removable",
        "the models folder does not exist",
    );
    let outside = if cfg!(windows) {
        PathBuf::from(r"C:\Users\x\hub\model.gguf")
    } else {
        PathBuf::from("/home/x/hub/model.gguf")
    };
    let error = remove_refused(Refusal::Outside(outside.clone()), shown, true);
    assert_eq!(
        error.object()["message"],
        json!(format!(
            "{} is outside the models folder",
            outside.display()
        ))
    );
    let error = remove_refused(Refusal::Outside(outside), shown, false);
    assert_eq!(
        error.object()["message"],
        json!("<path> is outside the models folder")
    );
}

#[test]
fn s19_24_each_kind_s_refusal_has_its_own_words() {
    let shown = |name: &str| name.to_owned();
    for (app, refusal) in [
        ("LM Studio", Refusal::OtherApp("m".to_owned(), "LM Studio")),
        ("Ollama", Refusal::OtherApp("m".to_owned(), "Ollama")),
        ("Hermes", Refusal::OtherApp("m".to_owned(), "Hermes")),
    ] {
        let error = remove_refused(refusal, shown, true);
        assert_eq!(error.status(), 409);
        assert_eq!(error.object()["code"], json!("not_removable"));
        assert_eq!(
            error.object()["message"],
            json!(format!(
                "'m' was not removed: it belongs to {app}; the Gateway never deletes another app's files"
            ))
        );
    }
    let error = remove_refused(Refusal::NotRemovable("m".to_owned()), shown, true);
    assert_eq!(error.status(), 409);
    assert_eq!(error.object()["code"], json!("not_removable"));
    assert_eq!(
        error.object()["message"],
        json!("'m' was not removed: the Gateway does not delete it")
    );
    let error = remove_refused(Refusal::ChosenFolder("m".to_owned()), shown, true);
    assert_eq!(error.status(), 409);
    assert_eq!(error.object()["code"], json!("not_removable"));
    assert_eq!(
        error.object()["message"],
        json!(
            "'m' was not removed: it is in a folder you chose; the Gateway does not delete files there"
        )
    );
}

#[test]
fn s19_24_s3_10_a_resolved_windows_path_is_shown_and_hidden_like_any_other() {
    let shown = |name: &str| name.to_owned();
    let verbatim = PathBuf::from(r"\\?\C:\Users\x\elsewhere\model.gguf");
    let error = remove_refused(Refusal::Outside(verbatim.clone()), shown, true);
    assert_eq!(
        error.object()["message"],
        json!(r"C:\Users\x\elsewhere\model.gguf is outside the models folder")
    );
    let error = remove_refused(Refusal::Outside(verbatim), shown, false);
    assert_eq!(
        error.object()["message"],
        json!("<path> is outside the models folder")
    );
    assert_eq!(
        super::plain(std::path::Path::new(r"\\?\UNC\server\share\m.gguf")),
        r"\\server\share\m.gguf"
    );
}

#[test]
fn e2_2_the_readers_accept_the_documented_removal_examples() {
    let example = include_str!("examples/remove_model_files-request.json");
    let typed: super::RemoveRequest = serde_json::from_str(example).unwrap();
    let sent = object(serde_json::from_str(example).unwrap());
    assert_eq!(super::text(&sent, "model", "").unwrap(), typed.model);
    let example = include_str!("examples/preview_model_removal-request.json");
    let typed: super::RemovePreviewRequest = serde_json::from_str(example).unwrap();
    let sent = object(serde_json::from_str(example).unwrap());
    assert_eq!(preview_body(&sent).unwrap(), (typed.repo, typed.version));
}

/// The typed answers send the bytes the `json!` answers before them sent.
#[test]
fn typed_answers_send_the_bytes_the_json_answers_sent() {
    let removed = super::Removed {
        removed: "m".to_owned(),
        freed_bytes: 9,
    };
    assert_eq!(
        serde_json::to_vec(&removed).unwrap(),
        serde_json::to_vec(&json!({"removed": "m", "freed_bytes": 9})).unwrap()
    );
    for version in [None, Some("Q4_K_M".to_owned())] {
        let previewed = super::Previewed {
            repo: "o/r".to_owned(),
            version: version.clone(),
            freed_bytes: 9,
        };
        let before = json!({"repo": "o/r", "version": version, "freed_bytes": 9});
        assert_eq!(
            serde_json::to_vec(&previewed).unwrap(),
            serde_json::to_vec(&before).unwrap()
        );
    }
}
