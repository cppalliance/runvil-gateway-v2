use super::Failure;
use super::Refusal;
pub(crate) use super::erase_tests::link_folder;
use super::remove_now;
use super::would_free;
use crate::ConfiguredModel as LocalModel;
use crate::Library;
use crate::disk::Sources;
use crate::found::tests::download;
use crate::scan;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::sync::Arc;
fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

/// Two versions of `acme/Eyes-GGUF` sharing one projector, and a plain
/// model; the repo's folder.
fn two_versions(models: &Path) -> std::path::PathBuf {
    download(
        models,
        ("acme", "Eyes-GGUF", "Q8_0"),
        &[("Eyes-Q8_0.gguf", b"eight bits")],
        Some(("mmproj-f16.gguf", b"eyes")),
        true,
    );
    download(
        models,
        ("acme", "Eyes-GGUF", "Q4_K_M"),
        &[("Eyes-Q4_K_M.gguf", b"four")],
        Some(("mmproj-f16.gguf", b"eyes")),
        true,
    )
}

fn names(models: &Path, local: &[LocalModel]) -> Vec<String> {
    scan(models, &Sources::default(), local)
        .into_iter()
        .map(|known| known.name)
        .collect()
}

#[test]
fn s19_24_s19_25_a_version_s_own_files_and_record_go_and_the_shared_projector_stays() {
    let scratch = Scratch::new("remove-version");
    let models = scratch.join("models");
    let repo_dir = two_versions(&models);
    let unfinished = repo_dir.join("Eyes-Q8_0.gguf.part");
    fs::write(&unfinished, b"half").unwrap();
    let record = fs::metadata(repo_dir.join(".runvil-Q8_0.json"))
        .unwrap()
        .len();
    let promised = would_free(
        &models,
        &Sources::default(),
        &scan(&models, &Sources::default(), &[]),
        "acme/eyes-gguf",
        Some("q8_0"),
    );
    assert_eq!(promised, 10 + record);
    let freed = remove_now(&models, &Sources::default(), &[], "acme/Eyes-GGUF:Q8_0").unwrap();
    assert!(!repo_dir.join("Eyes-Q8_0.gguf").exists());
    assert!(!repo_dir.join(".runvil-Q8_0.json").exists());
    assert!(!unfinished.exists(), "its unfinished copy goes too");
    assert!(
        repo_dir.join("mmproj-f16.gguf").exists(),
        "Q4_K_M still uses it"
    );
    assert!(repo_dir.join("Eyes-Q4_K_M.gguf").exists());
    assert_eq!(
        freed, promised,
        "the model file and its record, not the projector"
    );
    assert_eq!(names(&models, &[]), ["acme/Eyes-GGUF:Q4_K_M"]);
    // The last version using the projector takes it with it.
    let record = fs::metadata(repo_dir.join(".runvil-Q4_K_M.json"))
        .unwrap()
        .len();
    let freed = remove_now(&models, &Sources::default(), &[], "acme/Eyes-GGUF:Q4_K_M").unwrap();
    assert_eq!(freed, 4 + 4 + record);
    assert!(!repo_dir.join("mmproj-f16.gguf").exists());
    assert!(repo_dir.is_dir(), "empty folders are left");
    assert!(names(&models, &[]).is_empty());
}

#[test]
fn s19_28_the_preview_counts_each_file_once_and_never_what_others_use() {
    let scratch = Scratch::new("remove-preview");
    let models = scratch.join("models");
    let repo_dir = two_versions(&models);
    let known = scan(&models, &Sources::default(), &[]);
    let record = |quant: &str| {
        fs::metadata(repo_dir.join(format!(".runvil-{quant}.json")))
            .unwrap()
            .len()
    };
    let whole = would_free(&models, &Sources::default(), &known, "ACME/Eyes-GGUF", None);
    assert_eq!(whole, 10 + 4 + 4 + record("Q8_0") + record("Q4_K_M"));
    assert_eq!(
        would_free(
            &models,
            &Sources::default(),
            &known,
            "acme/Eyes-GGUF",
            Some("Q4_K_M")
        ),
        4 + record("Q4_K_M")
    );
    assert_eq!(
        would_free(&models, &Sources::default(), &known, "acme/Other", None),
        0
    );
    assert_eq!(
        would_free(&models, &Sources::default(), &known, "Eyes-GGUF", None),
        0
    );
    // Nothing was deleted.
    assert_eq!(scan(&models, &Sources::default(), &[]).len(), 2);
}

#[test]
fn s19_26_a_file_the_settings_name_by_path_is_never_removed_even_in_the_models_folder() {
    let scratch = Scratch::new("remove-by-path");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let file = repo_dir.join("Tiny-Q8_0.gguf");
    let local = [entry("Mine", &file.to_string_lossy())];
    let known = scan(&models, &Sources::default(), &local);
    assert_eq!(known.len(), 1, "the download is the settings' file");
    let refused = remove_now(&models, &Sources::default(), &local, "Mine").unwrap_err();
    assert!(
        matches!(&refused, Failure::Refused(Refusal::SetByPath(name)) if name == "Mine"),
        "{refused:?}"
    );
    assert_eq!(
        would_free(&models, &Sources::default(), &known, "acme/Tiny-GGUF", None),
        0
    );
    assert_eq!(fs::read(&file).unwrap(), b"weights");
    // Named by its path, it is not the download's to remove either.
    let refused =
        remove_now(&models, &Sources::default(), &local, "acme/Tiny-GGUF:Q8_0").unwrap_err();
    assert!(matches!(refused, Failure::Refused(Refusal::NotOnDisk(_))));
    assert!(file.exists());
}

#[test]
fn s19_24_s19_26_a_version_leading_outside_the_models_folder_deletes_nothing() {
    let scratch = Scratch::new("remove-outside");
    let models = scratch.join("models");
    // A fake Hugging Face cache outside the models folder, holding the
    // version's files; the repo's folder is a junction into it.
    let cache = scratch.join("hf").join("snapshot");
    download(
        &cache,
        ("x", "y", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"cached")],
        None,
        true,
    );
    fs::create_dir_all(models.join("acme")).unwrap();
    link_folder(
        &cache.join("x").join("y"),
        &models.join("acme").join("Tiny-GGUF"),
    );
    // A linked repo folder is never entered (22c review), so the version is
    // not even listed; Remove from disk finds nothing to delete.
    let known = scan(&models, &Sources::default(), &[]);
    assert!(known.is_empty());
    let refused = remove_now(&models, &Sources::default(), &[], "acme/Tiny-GGUF:Q8_0").unwrap_err();
    assert!(
        matches!(refused, Failure::Refused(Refusal::NotOnDisk(_))),
        "{refused:?}"
    );
    assert_eq!(
        would_free(&models, &Sources::default(), &known, "acme/Tiny-GGUF", None),
        0
    );
    let left = cache.join("x").join("y");
    assert_eq!(fs::read(left.join("Tiny-Q8_0.gguf")).unwrap(), b"cached");
    assert!(
        left.join(".runvil-Q8_0.json").exists(),
        "not even the record"
    );
}

#[test]
fn s19_24_one_file_outside_stops_the_removal_before_anything_is_deleted() {
    let scratch = Scratch::new("remove-one-outside");
    let models = scratch.join("models");
    let outside = scratch.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("mmproj-f16.gguf"), b"eyes").unwrap();
    let repo_dir = download(
        &models,
        ("acme", "Eyes-GGUF", "Q8_0"),
        &[("Eyes-Q8_0.gguf", b"eight bits")],
        Some(("mm/mmproj-f16.gguf", b"eyes")),
        true,
    );
    // The projector's folder leads outside.
    fs::remove_dir_all(repo_dir.join("mm")).unwrap();
    link_folder(&outside, &repo_dir.join("mm"));
    // A record whose file sits behind a linked folder has no copy (22c
    // review: a folder link is never followed), so it is not listed and
    // nothing is deleted.
    assert!(scan(&models, &Sources::default(), &[]).is_empty());
    let refused = remove_now(&models, &Sources::default(), &[], "acme/Eyes-GGUF:Q8_0").unwrap_err();
    assert!(matches!(refused, Failure::Refused(Refusal::NotOnDisk(_))));
    assert!(
        repo_dir.join("Eyes-Q8_0.gguf").exists(),
        "checked before deleting"
    );
    assert!(repo_dir.join(".runvil-Q8_0.json").exists());
    assert_eq!(fs::read(outside.join("mmproj-f16.gguf")).unwrap(), b"eyes");
}

#[test]
fn s19_24_no_models_folder_or_no_files_is_refused() {
    let scratch = Scratch::new("remove-nothing");
    let models = scratch.join("models");
    let local = [entry("Qwen3-4B", "Qwen/Qwen3-4B-GGUF:Q4_K_M")];
    let refused = remove_now(&models, &Sources::default(), &local, "Qwen3-4B").unwrap_err();
    assert!(matches!(refused, Failure::Refused(Refusal::NotOnDisk(_))));
    let refused = remove_now(&models, &Sources::default(), &local, "nobody").unwrap_err();
    assert!(matches!(refused, Failure::Refused(Refusal::NotOnDisk(_))));
    assert!(!models.exists(), "nothing was made");
}

#[tokio::test]
async fn s19_24_a_settings_model_from_hugging_face_stays_listed_not_downloaded() {
    let scratch = Scratch::new("remove-settings-hub");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("Qwen", "Qwen3-4B-GGUF", "Q4_K_M"),
        &[("Qwen3-4B-Q4_K_M.gguf", b"weights")],
        None,
        true,
    );
    let local = vec![entry("Qwen3-4B", "Qwen/Qwen3-4B-GGUF:Q4_K_M")];
    let library = Arc::new(
        Library::new(
            models.clone(),
            local,
            Models::new(["Qwen3-4B".to_owned()], 0),
        )
        .unwrap(),
    );
    let plan = Arc::clone(&library).removal("Qwen3-4B").await.unwrap();
    assert_eq!(plan.repo.as_deref(), Some("Qwen/Qwen3-4B-GGUF"));
    let freed = Arc::clone(&library).remove(plan.name, ()).await.unwrap();
    assert!(freed >= 7);
    assert!(!repo_dir.join("Qwen3-4B-Q4_K_M.gguf").exists());
    let rows = Arc::clone(&library).rows(true).await.unwrap();
    let row = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(row["name"], "Qwen3-4B");
    assert_eq!(row["downloaded"], false);
    assert_eq!(row["removable"], false);
    // Now nothing is on disk.
    let refused = Arc::clone(&library).removal("Qwen3-4B").await.unwrap_err();
    assert!(matches!(
        refused,
        crate::LibraryError::RemoveRefused(Refusal::NotOnDisk(_))
    ));
    let refused = Arc::clone(&library).removal("Nobody").await.unwrap_err();
    assert!(matches!(
        refused,
        crate::LibraryError::RemoveRefused(Refusal::NotFound)
    ));
}

#[test]
fn s19_24_s19_28_a_file_another_name_keeps_frees_nothing_in_the_preview_and_the_removal() {
    let scratch = Scratch::new("remove-hard-link");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    // The model file is also a blob of a cache outside the models folder.
    let outside = scratch.join("cache");
    fs::create_dir_all(&outside).unwrap();
    let blob = outside.join("blob");
    fs::rename(repo_dir.join("Tiny-Q8_0.gguf"), &blob).unwrap();
    fs::hard_link(&blob, repo_dir.join("Tiny-Q8_0.gguf")).unwrap();
    let record = fs::metadata(repo_dir.join(".runvil-Q8_0.json"))
        .unwrap()
        .len();
    let promised = would_free(
        &models,
        &Sources::default(),
        &scan(&models, &Sources::default(), &[]),
        "acme/Tiny-GGUF",
        None,
    );
    assert_eq!(promised, record, "only the record frees space");
    let freed = remove_now(&models, &Sources::default(), &[], "acme/Tiny-GGUF:Q8_0").unwrap();
    assert_eq!(freed, promised, "the preview and the removal agree");
    assert!(!repo_dir.join("Tiny-Q8_0.gguf").exists());
    assert_eq!(fs::read(&blob).unwrap(), b"weights");
}
