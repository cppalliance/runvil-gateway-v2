use super::Record;
use super::mark_path;
use super::record_path;
use super::remove;
use super::transport;
use super::write_mark;
use crate::list::RepoFile;
use crate::record;
use crate::scratch::Scratch;
use serde_json::Value;
use std::fs;
fn file(path: &str, size: u64) -> RepoFile {
    RepoFile {
        path: path.to_owned(),
        size,
        sha256: Some("ab".repeat(32)),
    }
}

/// The names in `folder`, sorted.
fn names(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn s18_29_the_mark_holds_its_fields_and_is_written_through_a_new_file() {
    let dir = Scratch::new("mark-fields");
    let repo_dir = dir.join("Qwen").join("Qwen3-4B-GGUF");
    let files = [file("X-Q4_K_M.gguf", 10)];
    // The folder is made when needed.
    write_mark(&repo_dir, "Qwen/Qwen3-4B-GGUF", "Q4_K_M", &files);
    let text = fs::read_to_string(mark_path(&repo_dir, "Q4_K_M")).unwrap();
    let mark: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(mark["format"], 1);
    assert_eq!(mark["repo"], "Qwen/Qwen3-4B-GGUF");
    assert_eq!(mark["quant"], "Q4_K_M");
    // No unfinished file: the transport the MVP would pick, plain HTTP.
    assert_eq!(mark["transport"], "http");
    assert!(mark["cancelled_at"].as_u64().unwrap() > 1_700_000_000);
    assert_eq!(mark.as_object().unwrap().len(), 5);
    assert!(
        text.starts_with(
            "{\"format\":1,\"repo\":\"Qwen/Qwen3-4B-GGUF\",\"quant\":\"Q4_K_M\",\"transport\":\"http\",\"cancelled_at\":"
        ),
        "{text}"
    );
    // Only the mark is left: the new file it went through is gone.
    assert_eq!(names(&repo_dir), [".runvil-Q4_K_M.cancelled"]);
}

#[test]
fn s18_29_the_mark_s_transport_follows_the_unfinished_files() {
    let dir = Scratch::new("mark-transport");
    let repo_dir = dir.path();
    let files = [file("a/X-Q4_K_M.gguf", 10), file("X-mmproj-f16.gguf", 5)];
    assert_eq!(transport(repo_dir, &files[..1]), "http");
    fs::create_dir_all(repo_dir.join("a")).unwrap();
    fs::write(repo_dir.join("a").join("X-Q4_K_M.gguf.xet.part"), b"x").unwrap();
    assert_eq!(transport(repo_dir, &files[..1]), "xet");
    fs::write(repo_dir.join("a").join("X-Q4_K_M.gguf.part"), b"x").unwrap();
    assert_eq!(transport(repo_dir, &files[..1]), "http");
    // Only the version's own files count: not the projector's.
    let dir = Scratch::new("mark-transport-own");
    fs::write(dir.join("X-mmproj-f16.gguf.xet.part"), b"x").unwrap();
    assert_eq!(transport(dir.path(), &files[..1]), "http");
}

#[test]
fn s18_29_removing_takes_every_mark_of_the_version_in_any_letter_case() {
    let dir = Scratch::new("mark-remove");
    let repo_dir = dir.path();
    fs::write(repo_dir.join(".runvil-q4_k_m.cancelled"), b"{}").unwrap();
    fs::write(repo_dir.join(".runvil-Q4_K_M.cancelled"), b"not json").unwrap();
    fs::write(repo_dir.join(".runvil-Q8_0.cancelled"), b"{}").unwrap();
    fs::write(repo_dir.join(".runvil-Q4_K_M.json"), b"{}").unwrap();
    remove(repo_dir, "Q4_k_M");
    let left = names(repo_dir);
    assert!(
        left.contains(&".runvil-Q8_0.cancelled".to_owned()),
        "{left:?}"
    );
    assert!(left.contains(&".runvil-Q4_K_M.json".to_owned()), "{left:?}");
    assert_eq!(left.len(), 2, "{left:?}");
    // Nothing there, or no folder at all: nothing happens.
    remove(repo_dir, "Q4_K_M");
    remove(&repo_dir.join("missing"), "Q4_K_M");
}

#[test]
fn s18_6_s18_19_the_record_names_the_projector_and_is_written_through_a_new_file() {
    let dir = Scratch::new("record-projector");
    let repo_dir = dir.join("Qwen").join("Qwen3-VL-GGUF");
    let model = file("Qwen3-VL-Q4_K_M.gguf", 10);
    let projector = file("mmproj-Qwen3-VL-f16.gguf", 5);
    record::write(
        &repo_dir,
        "Q4_K_M",
        std::slice::from_ref(&model),
        Some(&projector),
    );
    let text = fs::read_to_string(record_path(&repo_dir, "Q4_K_M")).unwrap();
    let written: Record = serde_json::from_str(&text).unwrap();
    assert_eq!(written.model[0].path, model.path);
    let mmproj = written.mmproj.unwrap();
    assert_eq!(
        (mmproj.path.as_str(), mmproj.size),
        ("mmproj-Qwen3-VL-f16.gguf", 5)
    );
    assert_eq!(mmproj.sha256, projector.sha256);
    // Written again over the first: still one file, nothing left over.
    record::write(&repo_dir, "Q4_K_M", &[model], None);
    assert_eq!(names(&repo_dir), [".runvil-Q4_K_M.json"]);
}

#[test]
fn has_mark_ignores_macos_metadata_sidecars_before_truncating_at_2000_entries() {
    let dir = Scratch::new("mark-macos-sidecars");
    let repo_dir = dir.join("org").join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(repo_dir.join(".DS_Store"), b"").unwrap();
    for idx in 0..2_005 {
        fs::write(repo_dir.join(format!("._sidecar-{idx:04}")), b"").unwrap();
    }
    write_mark(&repo_dir, "org/repo", "Q4_K_M", &[]);
    assert!(record::has_mark(&repo_dir, "Q4_K_M"));
    assert!(record::has_mark(&repo_dir, "q4_k_m"));
}
