use super::MAX_MODEL_FILES;
use super::versions;
use super::within_bounds;
use crate::list::RepoFile;
use crate::record::Copies;
use crate::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
use std::fs;
fn file(path: &str, size: u64, sha: Option<char>) -> RepoFile {
    RepoFile {
        path: path.to_owned(),
        size,
        sha256: sha.map(|sha| sha.to_string().repeat(64)),
    }
}

fn listing() -> Vec<RepoFile> {
    vec![
        file("X-Q8_0.gguf", 800, Some('a')),
        file("X-Q4_K_M.gguf", 400, Some('b')),
        file("X-UD-Q4_K_XL.gguf", 450, Some('c')),
        file("Q2_K/X-Q2_K-00001-of-00002.gguf", 100, None),
        file("Q2_K/X-Q2_K-00002-of-00002.gguf", 100, None),
        file("mmproj-X-bf16.gguf", 60, Some('d')),
        file("mmproj-X-f16.gguf", 50, Some('e')),
        file("mtp-X-Q8_0.gguf", 10, None),
        file("imatrix.gguf", 5, None),
        file("README.md", 3, None),
        file("../evil-Q5_K_M.gguf", 1, None),
        file("X-Q6_K.gguf", 300, Some('9')),
    ]
}

fn write(path: std::path::PathBuf, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0; len]).unwrap();
}

fn record(dir: &Scratch, quant: &str, model: &[(&str, u64, Option<char>)], mmproj: &Value) {
    let model: Vec<Value> = model
        .iter()
        .map(|(path, size, sha)| {
            json!({"path": path, "size": size, "sha256": sha.map(|sha| sha.to_string().repeat(64))})
        })
        .collect();
    let record = json!({"model": model, "mmproj": mmproj, "helpers": []});
    fs::write(
        dir.join(format!(".runvil-{quant}.json")),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
}

fn rows(listed: &Value) -> Vec<(String, Value)> {
    listed["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["quant"].as_str().unwrap().to_owned(), row.clone()))
        .collect()
}

#[test]
fn s17_17_s17_16_s9_14_s15_29_versions_with_sizes_largest_first() {
    let dir = Scratch::new("hf-versions-sizes");
    let listed = serde_json::to_value(versions(
        "acme/X-GGUF",
        &listing(),
        &Copies::read(dir.path()),
    ))
    .unwrap();
    assert_eq!(listed["repo"], json!("acme/X-GGUF"));
    assert_eq!(listed["vision"], json!(true));
    assert_eq!(listed["from_disk"], json!(false));
    assert_eq!(listed["default_version"], json!("UD-Q4_K_XL"));
    let rows = rows(&listed);
    let order: Vec<&str> = rows.iter().map(|(quant, _)| quant.as_str()).collect();
    assert_eq!(order, ["Q8_0", "UD-Q4_K_XL", "Q4_K_M", "Q6_K", "Q2_K"]);
    let (_, q2) = &rows[4];
    assert_eq!(
        q2,
        &json!({
            "file": "Q2_K/X-Q2_K-00001-of-00002.gguf", "quant": "Q2_K",
            "size_bytes": 200, "download_bytes": 250,
            "downloaded": false, "partly_downloaded": false, "remaining_bytes": null,
            "unfinished_transport": null, "resumable": false, "has_update": false,
            "missing_helper_file": null, "missing_helper_bytes": 0
        })
    );
    assert_eq!(rows[0].1["download_bytes"], json!(850));
}

#[test]
fn s17_17_the_default_version_and_a_repo_without_gguf_files() {
    let dir = Scratch::new("hf-versions-default");
    let copies = Copies::read(dir.path());
    let empty =
        serde_json::to_value(versions("a/b", &[file("README.md", 1, None)], &copies)).unwrap();
    assert_eq!(empty["versions"], json!([]));
    assert_eq!(empty["default_version"], json!(null));
    assert_eq!(empty["vision"], json!(false));
    // Only versions in folders: all of them are looked at.
    let folders = [
        file("Q8_0/X-Q8_0.gguf", 2, None),
        file("Q4_K_M/X-Q4_K_M.gguf", 1, None),
    ];
    let listed = serde_json::to_value(versions("a/b", &folders, &copies)).unwrap();
    assert_eq!(listed["default_version"], json!("Q4_K_M"));
    // A top-level version wins over a better one in a folder.
    let mixed = [
        file("sub/X-Q4_K_M.gguf", 1, None),
        file("X-Q8_0.gguf", 2, None),
    ];
    let listed = serde_json::to_value(versions("a/b", &mixed, &copies)).unwrap();
    assert_eq!(listed["default_version"], json!("Q8_0"));
    // One version per label, letter case ignored, named by the first.
    let twice = [
        file("x-q8_0.gguf", 2, None),
        file("sub/X-Q8_0.gguf", 1, None),
    ];
    let listed = serde_json::to_value(versions("a/b", &twice, &copies)).unwrap();
    assert_eq!(rows(&listed).len(), 1);
    assert_eq!(listed["versions"][0]["quant"], json!("q8_0"));
}

#[test]
fn s17_18_s17_19_s17_20_s17_21_what_is_already_on_the_computer() {
    let dir = Scratch::new("hf-versions-disk");
    // Q4_K_M and the projector, downloaded with their record.
    write(dir.join("X-Q4_K_M.gguf"), 400);
    write(dir.join("mmproj-X-f16.gguf"), 50);
    let projector = json!({"path": "mmproj-X-f16.gguf", "size": 50, "sha256": "e".repeat(64)});
    record(
        &dir,
        "Q4_K_M",
        &[("X-Q4_K_M.gguf", 400, Some('b'))],
        &projector,
    );
    // UD-Q4_K_XL: a copy of the right size recorded as another file.
    write(dir.join("X-UD-Q4_K_XL.gguf"), 450);
    record(
        &dir,
        "UD-Q4_K_XL",
        &[("X-UD-Q4_K_XL.gguf", 450, Some('f'))],
        &Value::Null,
    );
    // Q8_0: an unfinished download.
    write(dir.join("X-Q8_0.gguf.part"), 300);
    // Q6_K: a copy 1 byte short, known only by its size.
    write(dir.join("X-Q6_K.gguf"), 299);
    // Q2_K: every part, but a download mark.
    write(dir.join("Q2_K").join("X-Q2_K-00001-of-00002.gguf"), 100);
    write(dir.join("Q2_K").join("X-Q2_K-00002-of-00002.gguf"), 100);
    fs::write(dir.join(".runvil-q2_k.cancelled"), b"").unwrap();

    let listed = serde_json::to_value(versions(
        "acme/X-GGUF",
        &listing(),
        &Copies::read(dir.path()),
    ))
    .unwrap();
    let marks = |row: &Value| {
        (
            row["downloaded"].clone(),
            row["partly_downloaded"].clone(),
            row["remaining_bytes"].clone(),
            row["unfinished_transport"].clone(),
            row["resumable"].clone(),
            row["has_update"].clone(),
        )
    };
    let rows = rows(&listed);
    let row = |quant: &str| marks(&rows.iter().find(|(q, _)| q == quant).unwrap().1);
    let f = json!(false);
    let t = json!(true);
    let null = Value::Null;
    assert_eq!(
        row("Q4_K_M"),
        (
            t.clone(),
            f.clone(),
            null.clone(),
            null.clone(),
            f.clone(),
            f.clone()
        )
    );
    // Present by name, so downloaded; another file, so an update.
    assert_eq!(
        row("UD-Q4_K_XL"),
        (
            t.clone(),
            f.clone(),
            null.clone(),
            null.clone(),
            f.clone(),
            t.clone()
        )
    );
    assert_eq!(
        row("Q8_0"),
        (
            f.clone(),
            t.clone(),
            json!(500),
            json!("http"),
            t.clone(),
            f.clone()
        )
    );
    // Within 1 %: downloaded, and an update.
    assert_eq!(
        row("Q6_K"),
        (
            t.clone(),
            f.clone(),
            null.clone(),
            null.clone(),
            f.clone(),
            t.clone()
        )
    );
    assert_eq!(
        row("Q2_K"),
        (
            f.clone(),
            t.clone(),
            json!(0),
            null.clone(),
            f.clone(),
            f.clone()
        )
    );
}

#[test]
fn s17_19_s17_20_a_xet_part_and_a_missing_projector() {
    let dir = Scratch::new("hf-versions-xet");
    write(dir.join("X-Q8_0.gguf.xet.part"), 10);
    // Q4_K_M downloaded, but no projector on the computer.
    write(dir.join("X-Q4_K_M.gguf"), 400);
    let listed = serde_json::to_value(versions(
        "acme/X-GGUF",
        &listing(),
        &Copies::read(dir.path()),
    ))
    .unwrap();
    let rows = rows(&listed);
    let row = |quant: &str| rows.iter().find(|(q, _)| q == quant).unwrap().1.clone();
    let q8 = row("Q8_0");
    assert_eq!(q8["partly_downloaded"], json!(true));
    assert_eq!(q8["unfinished_transport"], json!("xet"));
    assert_eq!(q8["resumable"], json!(false));
    assert_eq!(q8["remaining_bytes"], json!(850));
    let q4 = row("Q4_K_M");
    assert_eq!(q4["downloaded"], json!(false));
    assert_eq!(q4["partly_downloaded"], json!(true));
    assert_eq!(q4["remaining_bytes"], json!(50));
    // Any projector on the computer counts, whatever its size.
    write(dir.join("mmproj-X-bf16.gguf"), 7);
    let listed = serde_json::to_value(versions(
        "acme/X-GGUF",
        &listing(),
        &Copies::read(dir.path()),
    ))
    .unwrap();
    let again = self::rows(&listed);
    let row = |quant: &str| again.iter().find(|(q, _)| q == quant).unwrap().1.clone();
    // Nothing left to fetch for the projector...
    assert_eq!(row("Q8_0")["remaining_bytes"], json!(800));
    // ...and Q4_K_M now has its file and a projector by name.
    assert_eq!(row("Q4_K_M")["downloaded"], json!(true));
}

#[test]
fn s17_17_every_version_gets_its_row() {
    let dir = Scratch::new("hf-versions-every");
    let files: Vec<RepoFile> = (0..600)
        .map(|at| file(&format!("f{at}.gguf"), 1, None))
        .collect();
    let listed = versions("a/b", &files, &Copies::read(dir.path()));
    assert_eq!(listed.versions.len(), 600);
}

#[test]
fn s17_17_a_list_beyond_the_safety_net_is_refused_not_cut() {
    let files: Vec<RepoFile> = (0..=MAX_MODEL_FILES)
        .map(|at| file(&format!("f{at}.gguf"), 1, None))
        .collect();
    assert_eq!(
        within_bounds("a/b", &files).unwrap_err().to_string(),
        format!(
            "Could not list the versions of a/b: the file list of a/b has {} GGUF model files, more than the {MAX_MODEL_FILES} the Gateway reads",
            MAX_MODEL_FILES + 1
        )
    );
    assert!(within_bounds("a/b", &files[..MAX_MODEL_FILES]).is_ok());
}

#[test]
fn s17_18_s17_19_the_version_list_counts_copies_in_the_hugging_face_cache() {
    let dir = Scratch::new("hf-versions-cache");
    let models = dir.path().join("models").join("acme").join("X-GGUF");
    let cache = dir.path().join("hub");
    let snapshot = cache
        .join("models--acme--X-GGUF")
        .join("snapshots")
        .join("1");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("X-Q4_K_M.gguf"), [0u8; 400]).unwrap();
    fs::write(snapshot.join("mmproj-X-f16.gguf"), [0u8; 50]).unwrap();
    let rows = |copies: &Copies<'_>| {
        serde_json::to_value(versions("acme/X-GGUF", &listing(), copies)).unwrap()["versions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["quant"].as_str().unwrap().to_owned(),
                    row["downloaded"].clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let without = rows(&Copies::read(&models));
    assert!(
        without
            .iter()
            .all(|(_, downloaded)| *downloaded == json!(false)),
        "{without:?}"
    );
    let in_cache = |file: &RepoFile| {
        fs::metadata(snapshot.join(&file.path))
            .is_ok_and(|meta| meta.is_file() && meta.len() == file.size)
    };
    let with = rows(&Copies::read(&models).with_cache_lookup(&in_cache));
    let downloaded: Vec<&str> = with
        .iter()
        .filter(|(_, downloaded)| *downloaded == json!(true))
        .map(|(quant, _)| quant.as_str())
        .collect();
    assert_eq!(downloaded, ["Q4_K_M"]);
}
