//! Folders here are made inside each test's own temporary folder
//! ([`Scratch`]); no real cache or app folder is named.

use super::CONFIG_BYTES;
use super::Candidate;
use super::Check;
use super::Hidden;
use super::whisper_config;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
fn candidate<'a>(name: &'a str, repo: Option<&'a str>, file: Option<&'a Path>) -> Candidate<'a> {
    Candidate {
        name,
        repo,
        file,
        snapshot: None,
    }
}

#[test]
fn s19_5_hidden_repos_whole_name_any_case() {
    let hidden = Hidden::default();
    // SPEC's list, R-67's (R-63's default embedding model among them).
    for repo in [
        "ggml-org/models",
        "GGML-ORG/Models",
        "audio-cpp/audio.cpp-GGUF",
        "LiquidAI/d1-3B-MLX-8bit",
        "unsloth/bge-small-en-v1.5-GGUF",
        "unslothai/whisper-tiny-GGUF",
        "unslothai/qwen3-asr-1.7b-gguf",
    ] {
        assert!(hidden.matches(repo), "{repo}");
    }
    // Compared whole: a longer or shorter name is not hidden.
    for repo in [
        "ggml-org/models-extra",
        "ggml-org/model",
        "acme/models",
        "ggml-org/Kev-4B",
        "Qwen/Qwen3-4B-GGUF",
    ] {
        assert!(!hidden.matches(repo), "{repo}");
    }
    // The embedding model in use, without `:QUANT`, and its GGUF repo
    // (S-15.36): `<name>-GGUF`, or the name itself when it holds `gguf`.
    let mine = Hidden::new(Some(" acme/Embed:Q8_0 "));
    assert!(mine.matches("acme/embed"));
    assert!(mine.matches("acme/Embed-GGUF"));
    assert!(!Hidden::default().matches("acme/Embed-GGUF"));
    let gguf = Hidden::new(Some("acme/Embed.GGUF.v2"));
    assert!(gguf.matches("acme/Embed.GGUF.v2"));
    assert!(!gguf.matches("acme/Embed.GGUF.v2-GGUF"));
    // A version found by its repo is hidden by that repo; the
    // `org/repo:QUANT` name alone is not shaped `owner/name`.
    let mut check = Check::new(&hidden);
    assert!(check.hides(candidate(
        "ggml-org/models:Q8_0",
        Some("ggml-org/models"),
        None
    )));
    assert!(!check.hides(candidate("ggml-org/models:Q8_0", None, None)));
}

#[test]
fn s19_5_path_rules_stories260k_bge_and_cache_folder_names() {
    let hidden = Hidden::default();
    for path in [
        r"C:\Models\Stories260K.gguf",
        "/m/tiny/stories260k.gguf",
        r"C:\m\bge-small-en-v1.5",
        r"C:\m\BGE-small-en-v1.5-f16.gguf",
        "/m/bge-small-en-v1.5_q8.gguf",
        "/m/bge-small-en-v1.5.gguf",
        r"C:\hub\models--ggml-org--models\snapshots\1\x.gguf",
        r"C:\hub\MODELS--Unsloth--Whisper-Tiny\snapshots\1",
        r"C:\models\ggml-org\models\x.gguf",
        "/scan/LiquidAI/d1-2B-GGUF/d1-Q4_K_M.gguf",
    ] {
        assert!(hidden.matches(path), "{path}");
    }
    for path in [
        r"C:\m\stories260k.gguf.bak",
        r"C:\m\bge-small-en-v1.50.gguf",
        r"C:\m\my-bge-small-en-v1.5.gguf",
        r"C:\hub\models--acme--Tiny\snapshots\1\x.gguf",
        r"C:\models\ggml-org\x\models\x.gguf",
        r"C:\models\acme\Qwen3-4B-Q4_K_M.gguf",
    ] {
        assert!(!hidden.matches(path), "{path}");
    }
    let file = Path::new(r"C:\Models\stories260k.gguf");
    assert!(Check::new(&hidden).hides(candidate(r"C:\Models\stories260k.gguf", None, Some(file))));
    let snapshot = Path::new(r"C:\hub\models--ggml-org--models\snapshots\1");
    assert!(Check::new(&hidden).hides(Candidate {
        name: "a/b:Q8_0",
        repo: None,
        file: None,
        snapshot: Some(snapshot),
    }));
}

#[test]
fn s19_5_whisper_config_json_hides_at_most_4_mib_read() {
    let scratch = Scratch::new("hidden-whisper");
    let write = |folder: &str, text: &str| {
        let place = scratch.join(folder);
        fs::create_dir_all(&place).unwrap();
        fs::write(place.join("config.json"), text).unwrap();
        place
    };
    let by_type = write("type", r#"{"model_type": "whisper"}"#);
    let by_arch = write(
        "arch",
        r#"{"architectures": ["Other", "WhisperForConditionalGeneration"]}"#,
    );
    let other = write(
        "other",
        r#"{"model_type": "qwen3", "architectures": ["Qwen3"]}"#,
    );
    let broken = write("broken", "{not json");
    let empty = scratch.join("empty");
    fs::create_dir_all(&empty).unwrap();
    // Longer than 4 MiB: only the first 4 MiB are read, so the JSON never
    // ends and the file says nothing.
    let mut long = String::from(r#"{"model_type": "whisper", "pad": ""#);
    long.push_str(&"x".repeat(usize::try_from(CONFIG_BYTES).unwrap()));
    long.push_str("\"}");
    let big = write("big", &long);
    assert!(whisper_config(&by_type));
    assert!(whisper_config(&by_arch));
    for folder in [&other, &broken, &empty, &big] {
        assert!(!whisper_config(folder), "{}", folder.display());
    }
    // The file's own folder hides it; a cache repo's snapshots too, any of
    // them.
    let hidden = Hidden::default();
    let model = by_type.join("speech-Q8_0.gguf");
    let name = model.to_string_lossy().into_owned();
    assert!(Check::new(&hidden).hides(candidate(&name, None, Some(&model))));
    let repo = scratch.join("models--acme--Speech-GGUF").join("snapshots");
    let newest = repo.join("2");
    fs::create_dir_all(&newest).unwrap();
    let older = repo.join("1");
    fs::create_dir_all(&older).unwrap();
    fs::write(older.join("config.json"), r#"{"model_type": "whisper"}"#).unwrap();
    let file = newest.join("Speech-Q8_0.gguf");
    assert!(Check::new(&hidden).hides(Candidate {
        name: "acme/Speech-GGUF:Q8_0",
        repo: Some("acme/Speech-GGUF"),
        file: Some(&file),
        snapshot: Some(&newest),
    }));
    let plain = other.join("Plain-Q8_0.gguf");
    let name = plain.to_string_lossy().into_owned();
    assert!(!Check::new(&hidden).hides(candidate(&name, None, Some(&plain))));
}

#[test]
fn s19_5_every_listed_repo_is_counted_once() {
    assert_eq!(super::SPEC_REPOS.split_whitespace().count(), 32);
    assert_eq!(super::REQUIREMENTS_REPOS.split_whitespace().count(), 14);
    assert_eq!(Hidden::default().repos.len(), 46);
}

#[test]
fn s19_5_a_linked_snapshots_folder_is_never_read() {
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("hidden-linked-snapshots");
    let elsewhere = scratch.join("elsewhere");
    fs::create_dir_all(elsewhere.join("1")).unwrap();
    fs::write(
        elsewhere.join("1").join("config.json"),
        r#"{"model_type": "whisper"}"#,
    )
    .unwrap();
    let repo = scratch.join("models--acme--Talk-GGUF");
    fs::create_dir_all(&repo).unwrap();
    link_folder(&elsewhere, &repo.join("snapshots"));
    let newest = repo.join("snapshots").join("2");
    let hidden = Hidden::default();
    assert!(!Check::new(&hidden).hides(Candidate {
        name: "acme/Talk-GGUF:Q8_0",
        repo: Some("acme/Talk-GGUF"),
        file: None,
        snapshot: Some(&newest),
    }));
}
