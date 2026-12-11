//! Stand-in Ollama folders here are made inside each test's own temporary
//! folder ([`Scratch`]); the real Ollama folders are never named.

use super::ENTRIES;
use super::Files;
use super::Tag;
use super::read;
use super::repo_of;
use super::tags;
use crate::llama::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
use sha2::Digest as _;
use sha2::Sha256;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// `bytes` written as a blob of the Ollama folder `folder`; its digest.
pub(crate) fn blob(folder: &Path, bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let hex = Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            write!(hex, "{byte:02x}").unwrap();
            hex
        });
    let blobs = folder.join("blobs");
    fs::create_dir_all(&blobs).unwrap();
    fs::write(blobs.join(format!("sha256-{hex}")), bytes).unwrap();
    format!("sha256:{hex}")
}

/// The blob file of `digest` in `folder`.
pub(crate) fn blob_file(folder: &Path, digest: &str) -> PathBuf {
    folder.join("blobs").join(digest.replacen(':', "-", 1))
}

/// A layer of kind `kind` (`model`, `projector`, ...) with `digest`.
pub(crate) fn layer(kind: &str, digest: &str) -> Value {
    json!({"mediaType": format!("application/vnd.ollama.image.{kind}"), "digest": digest, "size": 1})
}

/// Writes `manifest` at `path` (`host/namespace/repo/tag`) under `folder`'s
/// `manifests`; the file.
pub(crate) fn manifest(folder: &Path, path: &str, manifest: &Value) -> PathBuf {
    let file = path
        .split('/')
        .fold(folder.join("manifests"), |place, part| place.join(part));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, serde_json::to_vec(manifest).unwrap()).unwrap();
    file
}

/// A tag `path` in `folder` whose model is `bytes`, with a config naming
/// `file_type` `Q4_K_M`; its model blob.
pub(crate) fn pulled(folder: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let model = blob(folder, bytes);
    let config = blob(folder, br#"{"file_type": "Q4_K_M"}"#);
    manifest(
        folder,
        path,
        &json!({"schemaVersion": 2, "config": {"digest": config}, "layers": [layer("model", &model)]}),
    );
    blob_file(folder, &model)
}

fn parts(path: &str) -> Vec<String> {
    path.split('/').map(str::to_owned).collect()
}

fn names(folder: &Path) -> Vec<String> {
    tags(folder, Path::new("unused-links"))
        .into_iter()
        .map(|found| found.tag.name())
        .collect()
}

#[test]
fn s19_11_repo_names_for_library_namespaces_and_other_hosts() {
    let repo = |path: &str| repo_of(&parts(path));
    let pair = |repo: &str, tag: &str| Some((repo.to_owned(), tag.to_owned()));
    assert_eq!(
        repo("registry.ollama.ai/library/tiny/latest"),
        pair("tiny", "latest")
    );
    assert_eq!(
        repo("registry.ollama.ai/acme/tiny/q4"),
        pair("acme/tiny", "q4")
    );
    assert_eq!(
        repo("registry.ollama.ai/tiny/latest"),
        pair("tiny", "latest")
    );
    assert_eq!(repo("hf.co/org/repo/Q8_0"), pair("hf.co/org/repo", "Q8_0"));
    assert_eq!(repo("host/repo/tag"), pair("host/repo", "tag"));
    // At least three parts.
    assert_eq!(repo("registry.ollama.ai/latest"), None);
    assert_eq!(repo("latest"), None);

    let scratch = Scratch::new("ollama-names");
    let folder = scratch.join("ollama");
    pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"tiny");
    pulled(&folder, "hf.co/org/repo/Q8_0", b"other");
    pulled(&folder, "registry.ollama.ai/acme/big/7b", b"big");
    // Any depth, entries in name order.
    assert_eq!(
        names(&folder),
        [
            "ollama/hf.co/org/repo:Q8_0",
            "ollama/acme/big:7b",
            "ollama/tiny:latest"
        ]
    );
    let found = tags(&folder, Path::new("unused-links"));
    let tiny = found.last().unwrap();
    assert_eq!(tiny.tag.folder, folder);
    assert_eq!(tiny.tag.repo, "tiny");
    assert_eq!(tiny.tag.tag, "latest");
    assert_eq!(tiny.files.quant.as_deref(), Some("Q4_K_M"));
    assert_eq!(tiny.size, 4);
}

#[test]
fn s19_11_each_skip_rule() {
    let scratch = Scratch::new("ollama-skips");
    let folder = scratch.join("ollama");
    let model = blob(&folder, b"model");
    let projector = blob(&folder, b"eyes");
    let missing = "sha256:0000";
    let good_config = blob(&folder, br#"{"file_type": "Q8_0"}"#);
    let list_config = blob(&folder, b"[1, 2]");
    let kept = |name: &str, value: Value| {
        manifest(
            &folder,
            &format!("registry.ollama.ai/library/{name}/latest"),
            &value,
        );
    };
    // Kept: a byte-order mark, and every allowed layer kind.
    let with_mark = manifest(
        &folder,
        "registry.ollama.ai/library/a-bom/latest",
        &json!({}),
    );
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend(serde_json::to_vec(&json!({"layers": [layer("model", &model)]})).unwrap());
    fs::write(&with_mark, bytes).unwrap();
    let all_kinds: Vec<Value> = [
        "license", "template", "params", "system", "messages", "prompt", "draft", "embed",
    ]
    .iter()
    .map(|kind| layer(kind, missing))
    .chain([layer("model", &model), layer("projector", &projector)])
    .collect();
    kept(
        "b-kinds",
        json!({"config": {"digest": good_config}, "layers": all_kinds}),
    );
    // A config whose file is not there is no reason.
    kept(
        "c-no-config-file",
        json!({"config": {"digest": missing}, "layers": [layer("model", &model)]}),
    );
    // Skipped, each for one reason.
    let skipped = |name: &str, bytes: &[u8]| {
        let file = manifest(
            &folder,
            &format!("registry.ollama.ai/library/{name}/latest"),
            &json!({}),
        );
        fs::write(file, bytes).unwrap();
    };
    skipped("not-json", b"not json");
    skipped("not-object", b"[1]");
    kept(
        "config-not-object",
        json!({"config": "x", "layers": [layer("model", &model)]}),
    );
    kept(
        "config-file-not-object",
        json!({"config": {"digest": list_config}, "layers": [layer("model", &model)]}),
    );
    kept("layers-not-list", json!({"layers": {"a": 1}}));
    kept("no-layers", json!({}));
    kept(
        "odd-media-type",
        json!({"layers": [layer("model", &model), layer("weights", &model)]}),
    );
    kept(
        "no-media-type",
        json!({"layers": [layer("model", &model), {"digest": model}]}),
    );
    kept(
        "model-missing",
        json!({"layers": [layer("model", missing)]}),
    );
    kept(
        "projector-missing",
        json!({"layers": [layer("model", &model), layer("projector", missing)]}),
    );
    kept(
        "no-model-layer",
        json!({"layers": [layer("projector", &projector)]}),
    );
    kept(
        "bad-blob-name",
        json!({"layers": [layer("model", "sha256:a/../b")]}),
    );
    kept("no-colon", json!({"layers": [layer("model", "sha256")]}));
    assert_eq!(
        names(&folder),
        [
            "ollama/a-bom:latest",
            "ollama/b-kinds:latest",
            "ollama/c-no-config-file:latest"
        ]
    );
    let found = tags(&folder, Path::new("unused-links"));
    assert_eq!(
        found[1].files.projector,
        Some(blob_file(&folder, &projector))
    );
    assert_eq!(found[1].files.quant.as_deref(), Some("Q8_0"));
    assert_eq!(found[1].size, 9);
    assert_eq!(found[2].files.quant, None);
    // A folder without `manifests` has no tags.
    assert!(names(&scratch.join("missing")).is_empty());
}

#[test]
fn s19_11_links_and_junctions_under_manifests_are_not_entered() {
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("ollama-links-walk");
    let folder = scratch.join("ollama");
    let elsewhere = scratch.join("elsewhere");
    pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"tiny");
    pulled(
        &elsewhere,
        "registry.ollama.ai/library/away/latest",
        b"away",
    );
    // A linked namespace folder, and a linked `manifests` folder elsewhere.
    link_folder(
        &elsewhere
            .join("manifests")
            .join("registry.ollama.ai")
            .join("library"),
        &folder
            .join("manifests")
            .join("registry.ollama.ai")
            .join("linked"),
    );
    assert_eq!(names(&folder), ["ollama/tiny:latest"]);
    let linked = scratch.join("linked-ollama");
    fs::create_dir_all(&linked).unwrap();
    link_folder(&elsewhere.join("manifests"), &linked.join("manifests"));
    assert!(names(&linked).is_empty());
    // Nor the Gateway's own link folder, when it sits inside.
    let links = folder.join("manifests").join("registry.ollama.ai");
    assert!(tags(&folder, &links).is_empty());
}

#[test]
fn s19_11_at_most_2000_entries_looked_at_in_one_ollama_folder() {
    // Decision 346 (the owner's answer to 261): at most 2,000 entries looked
    // at in each folder under `manifests`, each folder on its own.
    let scratch = Scratch::new("ollama-entries");
    let folder = scratch.join("ollama");
    pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let library = folder
        .join("manifests")
        .join("registry.ollama.ai")
        .join("library");
    let pad = |at: usize| fs::write(library.join(format!("0pad-{at:04}")), b"").unwrap();
    // The pads and `tiny`: exactly 2,000 in `library`.
    for at in 0..ENTRIES - 1 {
        pad(at);
    }
    assert_eq!(names(&folder), ["ollama/tiny:latest"]);
    // One more and `tiny`, last in name order, is never looked at.
    pad(ENTRIES - 1);
    assert!(names(&folder).is_empty(), "past the 2,000 entries");
}

#[test]
fn s19_11_more_than_2000_entries_in_all_but_fewer_in_each_folder_lists_every_model() {
    // Decision 346: the cap is per folder, so a big Ollama library never
    // quietly loses models.
    let scratch = Scratch::new("ollama-entries-each");
    let folder = scratch.join("ollama");
    pulled(&folder, "registry.ollama.ai/acme/big/7b", b"big");
    pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let registry = folder.join("manifests").join("registry.ollama.ai");
    for namespace in ["acme", "library"] {
        for at in 0..1_500 {
            fs::write(registry.join(namespace).join(format!("0pad-{at:04}")), b"").unwrap();
        }
    }
    assert_eq!(names(&folder), ["ollama/acme/big:7b", "ollama/tiny:latest"]);
}

#[test]
fn s19_46_a_manifest_is_read_again() {
    let scratch = Scratch::new("ollama-read-again");
    let folder = scratch.join("ollama");
    let first = pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"first");
    let found = tags(&folder, Path::new("unused-links"));
    let tag: Tag = found[0].tag.clone();
    assert_eq!(read(&tag).map(|files| files.model), Some(first));
    // Pulled again: the manifest names a new blob.
    let second = pulled(&folder, "registry.ollama.ai/library/tiny/latest", b"second");
    assert_eq!(
        read(&tag),
        Some(Files {
            model: second,
            projector: None,
            quant: Some("Q4_K_M".to_owned()),
        })
    );
    fs::remove_file(&tag.manifest).unwrap();
    assert_eq!(read(&tag), None);
}
