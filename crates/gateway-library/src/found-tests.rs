use super::ENTRIES;
use super::Version;
use super::downloads;
use super::entries;
use super::record_name;
use super::subfolder;
use super::version;
use crate::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// Writes a download of `org/repo:quant` into `models`: `files` (path in
/// the repo, bytes) and the projector, with its record unless `record` is
/// false. Returns the repo's folder.
pub(crate) fn download(
    models: &Path,
    (org, repo, quant): (&str, &str, &str),
    files: &[(&str, &[u8])],
    projector: Option<(&str, &[u8])>,
    record: bool,
) -> PathBuf {
    let repo_dir = models.join(org).join(repo);
    let entry = |(path, bytes): (&str, &[u8])| {
        let place = repo_dir.join(path);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::write(&place, bytes).unwrap();
        serde_json::json!({"path": path, "size": bytes.len(), "sha256": null})
    };
    let model: Vec<_> = files.iter().map(|file| entry(*file)).collect();
    let mmproj = projector.map(entry);
    if record {
        let text = serde_json::json!({"model": model, "mmproj": mmproj, "helpers": []});
        fs::write(
            repo_dir.join(format!(".runvil-{quant}.json")),
            serde_json::to_vec_pretty(&text).unwrap(),
        )
        .unwrap();
    }
    repo_dir
}

#[test]
fn s19_7_a_recorded_download_with_every_file_is_a_model() {
    let scratch = Scratch::new("found-recorded");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"model bytes")],
        Some(("mmproj-Tiny-f16.gguf", b"eyes")),
        true,
    );
    let found = downloads(&models, None);
    assert_eq!(found.len(), 1);
    let version = &found[0];
    assert_eq!(version.name(), "acme/Tiny-GGUF:Q8_0");
    assert_eq!(version.files, [repo_dir.join("Tiny-Q8_0.gguf")]);
    assert_eq!(
        version.projector,
        Some(repo_dir.join("mmproj-Tiny-f16.gguf"))
    );
    assert_eq!(version.size, 11 + 4);
    assert_eq!(version.all_files().len(), 2);
}

#[test]
fn s19_7_missing_or_wrong_sized_files_and_marks_leave_a_version_out() {
    let scratch = Scratch::new("found-incomplete");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Split-GGUF", "Q4_K_M"),
        &[
            ("Q4_K_M/S-00001-of-00002.gguf", b"one"),
            ("Q4_K_M/S-00002-of-00002.gguf", b"two"),
        ],
        None,
        true,
    );
    assert_eq!(downloads(&models, None).len(), 1);
    assert_eq!(downloads(&models, None)[0].files.len(), 2);
    fs::write(repo_dir.join("Q4_K_M/S-00002-of-00002.gguf"), b"cut").unwrap();
    fs::write(repo_dir.join("Q4_K_M/S-00002-of-00002.gguf"), b"tw").unwrap();
    assert!(
        downloads(&models, None).is_empty(),
        "a wrong size is not a copy"
    );
    fs::write(repo_dir.join("Q4_K_M/S-00002-of-00002.gguf"), b"two").unwrap();
    fs::write(repo_dir.join(".runvil-q4_k_m.cancelled"), b"{}").unwrap();
    assert!(
        downloads(&models, None).is_empty(),
        "a download mark, any letter case"
    );
}

#[test]
fn s19_7_records_that_lead_outside_or_are_not_records_are_ignored() {
    let scratch = Scratch::new("found-hostile");
    let models = scratch.join("models");
    let repo_dir = models.join("acme").join("Bad-GGUF");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(scratch.join("outside.gguf"), b"x").unwrap();
    let escape = serde_json::json!({"model": [{"path": "../../../outside.gguf", "size": 1, "sha256": null}], "mmproj": null, "helpers": []});
    fs::write(repo_dir.join(".runvil-Q1.json"), escape.to_string()).unwrap();
    fs::write(repo_dir.join(".runvil-Q2.json"), b"not json").unwrap();
    let empty = serde_json::json!({"model": [], "mmproj": null, "helpers": []});
    fs::write(repo_dir.join(".runvil-Q3.json"), empty.to_string()).unwrap();
    fs::write(repo_dir.join(".runvil-.json"), empty.to_string()).unwrap();
    fs::create_dir_all(models.join("not a repo").join("x")).unwrap();
    fs::write(models.join("loose.gguf"), b"x").unwrap();
    assert!(downloads(&models, None).is_empty());
    assert!(downloads(&scratch.join("missing"), None).is_empty());
}

#[test]
fn s19_7_a_settings_version_without_a_record_is_found_by_its_files() {
    let scratch = Scratch::new("found-unrecorded");
    let models = scratch.join("models");
    download(
        &models,
        ("Qwen", "Qwen3-4B-GGUF", "Q4_K_M"),
        &[
            ("Qwen3-4B-Q4_K_M.gguf", b"weights"),
            ("Qwen3-4B-Q8_0.gguf", b"w"),
        ],
        None,
        false,
    );
    // No record: still listed, labelled into versions (S-19.7).
    let listed: Vec<String> = downloads(&models, None).iter().map(Version::name).collect();
    assert_eq!(
        listed,
        ["Qwen/Qwen3-4B-GGUF:Q4_K_M", "Qwen/Qwen3-4B-GGUF:Q8_0"]
    );
    let found = version(&models, None, "Qwen", "Qwen3-4B-GGUF", "Q4_K_M").unwrap();
    assert_eq!(found.files.len(), 1);
    assert!(found.files[0].ends_with("Qwen3-4B-Q4_K_M.gguf"));
    assert_eq!(found.size, 7);
    assert_eq!(
        version(&models, None, "Qwen", "Qwen3-4B-GGUF", "Q6_K"),
        None
    );
    assert_eq!(version(&models, None, "..", "x", "Q4_K_M"), None);
}

#[test]
fn s19_7_gguf_files_no_record_lists_are_versions_too() {
    let scratch = Scratch::new("found-no-record");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Mixed-GGUF", "Q8_0"),
        &[("Mixed-Q8_0.gguf", b"eight")],
        None,
        true,
    );
    for (name, bytes) in [
        ("Mixed-Q4_K_M.gguf", b"four".as_slice()),
        ("mmproj-Mixed-f16.gguf", b"ey"),
        ("mmproj-Mixed-f32.gguf", b"eyes"),
        // A version with a download mark is not listed (S-18.29).
        ("Mixed-Q6_K.gguf", b"six"),
        (".runvil-Q6_K.cancelled", b""),
        // A split version missing a part is not listed.
        ("Mixed-Q2_K-00001-of-00002.gguf", b"half"),
    ] {
        fs::write(repo_dir.join(name), bytes).unwrap();
    }
    let found = downloads(&models, None);
    let names: Vec<String> = found.iter().map(Version::name).collect();
    assert_eq!(names, ["acme/Mixed-GGUF:Q8_0", "acme/Mixed-GGUF:Q4_K_M"]);
    let recorded = &found[0];
    assert_eq!(recorded.projector, None, "the record lists none");
    let unrecorded = &found[1];
    assert_eq!(unrecorded.files, [repo_dir.join("Mixed-Q4_K_M.gguf")]);
    assert_eq!(
        unrecorded.projector,
        Some(repo_dir.join("mmproj-Mixed-f16.gguf")),
        "S-17.16's projector"
    );
    assert_eq!(unrecorded.size, 6);
    assert!(!unrecorded.in_cache);
}

#[test]
fn s19_45_s19_7_dot_underscore_files_are_not_versions() {
    let scratch = Scratch::new("found-dot-underscore");
    let models = scratch.join("models");
    let repo_dir = models.join("acme").join("Tiny-GGUF");
    fs::create_dir_all(&repo_dir).unwrap();
    for name in ["._Tiny-Q8_0.gguf", "Tiny-Q4_K_M.gguf"] {
        fs::write(repo_dir.join(name), b"x").unwrap();
    }
    let names: Vec<String> = downloads(&models, None).iter().map(Version::name).collect();
    assert_eq!(names, ["acme/Tiny-GGUF:Q4_K_M"]);
}

#[test]
fn s17_18_s19_7_a_record_whose_files_are_in_the_hugging_face_cache() {
    let scratch = Scratch::new("found-cache-copy");
    let models = scratch.join("models");
    let cache = scratch.join("hub");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        Some(("mmproj-Tiny-f16.gguf", b"eyes")),
        true,
    );
    fs::remove_file(repo_dir.join("Tiny-Q8_0.gguf")).unwrap();
    assert!(downloads(&models, None).is_empty(), "a file has no copy");
    let snapshot = cache
        .join("models--acme--Tiny-GGUF")
        .join("snapshots")
        .join("1");
    fs::create_dir_all(&snapshot).unwrap();
    // A copy of another size does not count.
    fs::write(snapshot.join("Tiny-Q8_0.gguf"), b"other size").unwrap();
    assert!(downloads(&models, Some(&cache)).is_empty());
    fs::write(snapshot.join("Tiny-Q8_0.gguf"), b"weights").unwrap();
    let found = downloads(&models, Some(&cache));
    assert_eq!(found.len(), 1);
    assert!(found[0].in_cache, "a file is in the cache");
    assert_eq!(
        found[0].all_files(),
        [
            snapshot.join("Tiny-Q8_0.gguf"),
            repo_dir.join("mmproj-Tiny-f16.gguf")
        ],
        "the models folder first, then the cache"
    );
    let entry = version(&models, Some(&cache), "acme", "Tiny-GGUF", "Q8_0").unwrap();
    assert!(entry.in_cache);
    assert_eq!(version(&models, None, "acme", "Tiny-GGUF", "Q8_0"), None);
}

#[test]
fn s19_7_a_folder_gives_its_first_entries_in_name_order() {
    let scratch = Scratch::new("found-entries");
    let folder = scratch.join("many");
    fs::create_dir_all(&folder).unwrap();
    for n in (0..ENTRIES + 5).rev() {
        fs::write(folder.join(format!("{n:05}")), b"").unwrap();
    }
    let listed = entries(&folder);
    let expected: Vec<String> = (0..ENTRIES).map(|n| format!("{n:05}")).collect();
    assert_eq!(listed, expected);
}

#[test]
fn s19_7_s2_19_the_downloads_walk_never_enters_a_folder_link() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("found-links");
    let models = scratch.join("models");
    let elsewhere = scratch.join("elsewhere");
    // A whole owner, a repo and a subfolder of a repo, each elsewhere and
    // reached through a link (a junction where links may not be made).
    download(
        &elsewhere,
        ("acme", "Linked-GGUF", "Q8_0"),
        &[("L-Q8_0.gguf", b"l")],
        None,
        true,
    );
    download(
        &elsewhere,
        ("zeta", "Repo-GGUF", "Q8_0"),
        &[("R-Q8_0.gguf", b"r")],
        None,
        false,
    );
    fs::create_dir_all(elsewhere.join("sub")).unwrap();
    fs::write(elsewhere.join("sub").join("S-Q4_K_M.gguf"), b"s").unwrap();
    fs::create_dir_all(&models).unwrap();
    link_folder(&elsewhere.join("acme"), &models.join("acme"));
    fs::create_dir_all(models.join("zeta")).unwrap();
    link_folder(
        &elsewhere.join("zeta").join("Repo-GGUF"),
        &models.join("zeta").join("Repo-GGUF"),
    );
    // A record whose file is behind a linked subfolder of a real repo.
    let repo_dir = download(
        &models,
        ("own", "Own-GGUF", "Q8_0"),
        &[("sub/S-Q8_0.gguf", b"x")],
        None,
        true,
    );
    fs::remove_dir_all(repo_dir.join("sub")).unwrap();
    fs::create_dir_all(elsewhere.join("own-sub")).unwrap();
    fs::write(elsewhere.join("own-sub").join("S-Q8_0.gguf"), b"x").unwrap();
    link_folder(&elsewhere.join("own-sub"), &repo_dir.join("sub"));
    link_folder(&elsewhere.join("sub"), &repo_dir.join("more"));
    assert!(
        downloads(&models, None).is_empty(),
        "{:?}",
        downloads(&models, None)
    );
    assert_eq!(version(&models, None, "acme", "Linked-GGUF", "Q8_0"), None);
    assert_eq!(version(&models, None, "zeta", "Repo-GGUF", "Q8_0"), None);
    assert_eq!(version(&models, None, "own", "Own-GGUF", "Q8_0"), None);
}

#[test]
fn s19_7_exact_subfolder_is_found_beyond_the_entries_limit() {
    let scratch = Scratch::new("found-exact-subfolder");
    let parent = scratch.join("many");
    fs::create_dir_all(&parent).unwrap();
    for n in 0..ENTRIES + 5 {
        fs::create_dir(parent.join(format!("{n:05}"))).unwrap();
    }
    fs::create_dir(parent.join("z-wanted")).unwrap();
    assert_eq!(
        subfolder(&parent, "z-wanted"),
        Some(parent.join("z-wanted"))
    );
}

#[test]
fn s19_7_case_insensitive_subfolder_is_found_beyond_the_entries_limit() {
    let scratch = Scratch::new("found-case-subfolder");
    let parent = scratch.join("many");
    fs::create_dir_all(&parent).unwrap();
    for n in 0..ENTRIES + 5 {
        fs::create_dir(parent.join(format!("{n:05}"))).unwrap();
    }
    fs::create_dir(parent.join("z-wanted")).unwrap();
    let found = subfolder(&parent, "Z-WANTED").unwrap();
    assert_eq!(found.parent(), Some(parent.as_path()));
    assert!(
        found
            .file_name()
            .unwrap()
            .to_string_lossy()
            .eq_ignore_ascii_case("z-wanted")
    );
}

#[test]
fn s19_7_two_case_colliding_names_are_ambiguous() {
    let scratch = Scratch::new("found-ambiguous-names");
    let parent = scratch.join("collide");
    fs::create_dir_all(&parent).unwrap();
    if fs::create_dir(parent.join("Foo")).is_err() || fs::create_dir(parent.join("foo")).is_err() {
        // A filesystem that ignores letter case cannot hold both folders.
        return;
    }
    assert_eq!(subfolder(&parent, "FOO"), None);
    let repo = scratch.join("repo");
    fs::create_dir_all(&repo).unwrap();
    if fs::write(repo.join(".runvil-Q4_K.json"), b"{}").is_ok()
        && fs::write(repo.join(".runvil-q4_k.json"), b"{}").is_ok()
        && fs::read_dir(&repo).unwrap().count() == 2
    {
        assert_eq!(record_name(&repo, "q4_K"), None);
    }
}
