//! Part 22f's inside tests: each kind's refusal (S-19.24, S-19.26), files
//! put into the models folder by hand (S-19.43), the places kept inside the
//! models folder, and what the preview counts (S-19.28). Every folder is
//! made in the test's own scratch folder.

use super::Failure;
use super::Kept;
use super::Refusal;
use super::Refused;
use super::delete_inside;
use super::measure_inside;
use super::removable;
use super::remove_now;
use super::resolved;
use super::tests::link_folder;
use super::would_free;
use crate::ConfiguredModel as LocalModel;
use crate::Known;
use crate::Library;
use crate::disk::Sources;
use crate::disk::hf_cache::tests::snapshot;
use crate::disk::others::OtherApps;
use crate::disk::scan::ScanDir;
use crate::found::tests::download;
use crate::scan;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn scan_dir(path: &Path) -> ScanDir {
    ScanDir::in_file(path, false)
}

/// Sources with LM Studio's and Hermes' folders `lm_studio` and `hermes`
/// and the scan folders `scan`; the Gateway's own link folder in `scratch`.
fn sources(scratch: &Scratch, lm_studio: &[&Path], hermes: &[&Path], scan: &[&Path]) -> Sources {
    Sources {
        apps: OtherApps {
            lm_studio: lm_studio.iter().map(|path| path.to_path_buf()).collect(),
            hermes: hermes.iter().map(|path| path.to_path_buf()).collect(),
            links: scratch.join("own-links"),
            ..OtherApps::default()
        },
        scan: scan.iter().map(|path| scan_dir(path)).collect(),
        ..Sources::default()
    }
}

/// The listed model named `name`.
fn listed(models: &Path, sources: &Sources, local: &[LocalModel], name: &str) -> Known {
    scan(models, sources, local)
        .into_iter()
        .find(|known| known.name == name)
        .unwrap_or_else(|| panic!("{name} is not listed"))
}

#[test]
fn s19_24_each_kind_is_refused_with_its_text_nothing_deleted() {
    let scratch = Scratch::new("kept-kinds");
    let models = scratch.join("models");
    fs::create_dir_all(&models).unwrap();
    let lm = scratch.join("lm");
    let lm_model = write(&lm, "Usual.gguf", b"usual");
    let hermes = scratch.join("hermes").join("models");
    let hermes_model = write(&hermes, "Home.gguf", b"home");
    let chosen = scratch.join("chosen");
    let chosen_model = write(&chosen, "Chosen.gguf", b"chosen");
    let sources = sources(&scratch, &[&lm], &[&hermes], &[&chosen]);
    let refusal = |file: &Path| match remove_now(&models, &sources, &[], &text(file)) {
        Err(Failure::Refused(refusal)) => refusal,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refusal(&lm_model),
        Refusal::OtherApp(text(&lm_model), "LM Studio")
    );
    assert_eq!(
        refusal(&hermes_model),
        Refusal::OtherApp(text(&hermes_model), "Hermes")
    );
    assert_eq!(
        refusal(&chosen_model),
        Refusal::ChosenFolder(text(&chosen_model))
    );
    assert_eq!(fs::read(&lm_model).unwrap(), b"usual");
    assert_eq!(fs::read(&hermes_model).unwrap(), b"home");
    assert_eq!(fs::read(&chosen_model).unwrap(), b"chosen");
}

#[test]
fn s19_43_a_hand_put_file_and_unshared_projector_are_removed() {
    let scratch = Scratch::new("kept-hand-put");
    let models = scratch.join("models");
    let file = write(&models, "Mine-Q4_K_M.gguf", b"mine!");
    let projector = write(&models, "mmproj-Mine-f16.gguf", b"ey");
    let unfinished = write(&models, "Mine-Q4_K_M.gguf.part", b"half");
    // Two models in one folder: neither gets the projector (S-19.9).
    let one = write(&models, "sub/One.gguf", b"one");
    let two = write(&models, "sub/Two.gguf", b"two");
    let other_projector = write(&models, "sub/mmproj-x-f16.gguf", b"xx");
    let none = Sources::default();
    let known = listed(&models, &none, &[], &text(&file));
    assert!(known.removable, "S-19.43: removable");
    let freed = remove_now(&models, &none, &[], &text(&file)).unwrap();
    assert_eq!(freed, 7, "the file and its projector");
    assert!(!file.exists());
    assert!(!projector.exists(), "no other model uses it");
    assert!(!unfinished.exists(), "its unfinished copy too");
    let freed = remove_now(&models, &none, &[], &text(&one)).unwrap();
    assert_eq!(freed, 3);
    assert!(!one.exists());
    assert_eq!(fs::read(&two).unwrap(), b"two");
    assert_eq!(fs::read(&other_projector).unwrap(), b"xx", "not One's");
    let names: Vec<String> = scan(&models, &none, &[])
        .into_iter()
        .map(|known| known.name)
        .collect();
    assert_eq!(names, [text(&two)]);
}

#[test]
fn s19_43_s19_26_a_projector_a_local_model_entry_names_by_path_is_kept() {
    let scratch = Scratch::new("kept-entry-projector");
    let models = scratch.join("models");
    let file = write(&models, "Mine.gguf", b"mine!");
    let projector = write(&models, "mmproj-Mine-f16.gguf", b"ey");
    let local = [entry("eyes", &text(&projector))];
    let none = Sources::default();
    let freed = remove_now(&models, &none, &local, &text(&file)).unwrap();
    assert_eq!(freed, 5, "the projector is not counted");
    assert!(!file.exists());
    assert_eq!(fs::read(&projector).unwrap(), b"ey");
}

#[test]
fn s19_26_s19_43_a_hand_put_file_an_entry_reaches_through_a_link_is_refused() {
    let scratch = Scratch::new("kept-entry-link");
    let models = scratch.join("models");
    let file = write(&models, "Mine.gguf", b"mine!");
    let alias = scratch.join("alias");
    link_folder(&models, &alias);
    let local = [entry("mine", &text(&alias.join("Mine.gguf")))];
    let none = Sources::default();
    let refused = remove_now(&models, &none, &local, &text(&file)).unwrap_err();
    assert!(
        matches!(&refused, Failure::Refused(Refusal::SetByPath(name)) if *name == text(&file)),
        "{refused:?}"
    );
    let refused = remove_now(&models, &none, &local, "mine").unwrap_err();
    assert!(
        matches!(&refused, Failure::Refused(Refusal::SetByPath(_))),
        "{refused:?}"
    );
    assert_eq!(fs::read(&file).unwrap(), b"mine!");
}

#[test]
fn s19_26_s19_43_a_scan_or_app_folder_inside_the_models_folder_keeps_its_files() {
    let scratch = Scratch::new("kept-inside");
    let models = scratch.join("models");
    let chosen = models.join("chosen");
    let in_chosen = write(&chosen, "In.gguf", b"in");
    let lm = models.join("lm");
    let in_lm = write(&lm, "Lm.gguf", b"lm");
    // A scan folder holding a download.
    let acme = models.join("acme");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"tiny")],
        None,
        true,
    );
    // A scan folder holding the models folder keeps nothing of it.
    let free = write(&models, "Free.gguf", b"free");
    let sources = sources(&scratch, &[&lm], &[], &[&chosen, &acme, scratch.path()]);
    for file in [&in_chosen, &in_lm] {
        let known = listed(&models, &sources, &[], &text(file));
        assert_eq!(known.added_by, "models_folder");
        assert!(!known.removable, "{}", file.display());
    }
    assert!(!listed(&models, &sources, &[], "acme/Tiny-GGUF:Q8_0").removable);
    let refusal = |name: &str| match remove_now(&models, &sources, &[], name) {
        Err(Failure::Refused(refusal)) => refusal,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        refusal(&text(&in_chosen)),
        Refusal::ChosenFolder(text(&in_chosen))
    );
    assert_eq!(
        refusal(&text(&in_lm)),
        Refusal::OtherApp(text(&in_lm), "LM Studio")
    );
    assert_eq!(
        refusal("acme/Tiny-GGUF:Q8_0"),
        Refusal::ChosenFolder("acme/Tiny-GGUF:Q8_0".to_owned())
    );
    let known = scan(&models, &sources, &[]);
    assert_eq!(
        would_free(&models, &sources, &known, "acme/Tiny-GGUF", None),
        0
    );
    assert_eq!(fs::read(&in_chosen).unwrap(), b"in");
    assert_eq!(fs::read(&in_lm).unwrap(), b"lm");
    assert_eq!(fs::read(repo_dir.join("Tiny-Q8_0.gguf")).unwrap(), b"tiny");
    assert!(repo_dir.join(".runvil-Q8_0.json").exists());
    assert_eq!(remove_now(&models, &sources, &[], &text(&free)).unwrap(), 4);
    assert!(!free.exists());
}

#[tokio::test]
async fn s19_43_s3_11_removal_takes_a_location_code_never_a_public_name() {
    let scratch = Scratch::new("kept-code");
    let models = scratch.join("models");
    let file = write(&models, "Mine.gguf", b"mine!");
    let library =
        Arc::new(Library::new(models.clone(), Vec::new(), Models::new(Vec::new(), 0)).unwrap());
    let public = Arc::clone(&library).removal("Mine").await.unwrap_err();
    assert!(
        matches!(
            public,
            crate::LibraryError::RemoveRefused(Refusal::NotFound)
        ),
        "never by its public name"
    );
    let code = library.shown(&text(&file), false);
    assert!(code.starts_with("loc:"), "{code}");
    let plan = Arc::clone(&library).removal(&code).await.unwrap();
    assert_eq!(plan.name, text(&file));
    assert_eq!(plan.repo, None);
    let freed = Arc::clone(&library).remove(plan.name, ()).await.unwrap();
    assert_eq!(freed, 5);
    assert!(!file.exists());
    let unknown = Arc::clone(&library)
        .removal("loc:00000000000000000000000000000000")
        .await
        .unwrap_err();
    assert!(matches!(
        unknown,
        crate::LibraryError::RemoveRefused(Refusal::NotFound)
    ));
}

#[test]
fn s19_28_cache_versions_count_zero() {
    let scratch = Scratch::new("kept-cache-preview");
    let models = scratch.join("models");
    fs::create_dir_all(&models).unwrap();
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Cached-GGUF",
        "1",
        &[("Cached-Q4_K_M.gguf", b"cached")],
    );
    let sources = Sources {
        cache: Some(cache),
        ..Sources::default()
    };
    let known = scan(&models, &sources, &[]);
    assert_eq!(known.len(), 1);
    for version in [None, Some("q4_k_m")] {
        assert_eq!(
            would_free(&models, &sources, &known, "acme/cached-gguf", version),
            0
        );
    }
    assert_eq!(
        fs::read(place.join("Cached-Q4_K_M.gguf")).unwrap(),
        b"cached"
    );
}

#[test]
fn s19_26_an_entry_naming_a_download_in_a_kept_folder_is_not_removable() {
    let scratch = Scratch::new("kept-entry-download");
    let models = scratch.join("models");
    let acme = models.join("acme");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"tiny")],
        None,
        true,
    );
    let sources = sources(&scratch, &[], &[], &[&acme]);
    let local = [entry("mine", "acme/Tiny-GGUF:Q8_0")];
    let known = listed(&models, &sources, &local, "mine");
    assert_eq!(known.added_by, "config");
    assert!(!known.removable, "its download sits in a scan folder");
    let refused = remove_now(&models, &sources, &local, "mine").unwrap_err();
    assert!(
        matches!(&refused, Failure::Refused(Refusal::ChosenFolder(name)) if name == "mine"),
        "{refused:?}"
    );
    assert_eq!(fs::read(repo_dir.join("Tiny-Q8_0.gguf")).unwrap(), b"tiny");
}

#[test]
fn s19_26_a_folder_swapped_for_a_junction_into_a_kept_folder_deletes_nothing() {
    let scratch = Scratch::new("kept-swap");
    let models = scratch.join("models");
    let chosen = models.join("chosen");
    let kept_file = write(&chosen, "A.gguf", b"kept");
    // Checked while `sub` was a real folder; swapped for a junction into the
    // scan folder before the delete: the handle's own path is judged again.
    let sub = models.join("sub");
    let target = write(&sub, "A.gguf", b"mine");
    fs::remove_dir_all(&sub).unwrap();
    link_folder(&chosen, &sub);
    let sources = sources(&scratch, &[], &[], &[&chosen]);
    let kept = Kept::new(&models, &sources);
    let folder = resolved(&models).unwrap();
    let keep = |real: &Path| kept.holds(real).is_some();
    let refused = delete_inside(&folder, &keep, &target).unwrap_err();
    assert!(matches!(refused, Refused::Kept(_)), "{refused:?}");
    assert!(matches!(
        measure_inside(&folder, &keep, &target),
        Err(Refused::Kept(_))
    ));
    assert_eq!(fs::read(&kept_file).unwrap(), b"kept");
}

#[test]
fn s19_26_s19_43_a_hand_put_link_to_another_app_s_file_deletes_only_the_link() {
    let scratch = Scratch::new("kept-hand-put-link");
    let models = scratch.join("models");
    fs::create_dir_all(&models).unwrap();
    let lm = scratch.join("lm");
    let usual = write(&lm, "Usual.gguf", b"usual");
    // A hard link: this account can make no file links (decision 56).
    let linked = models.join("Linked.gguf");
    fs::hard_link(&usual, &linked).unwrap();
    let sources = sources(&scratch, &[&lm], &[], &[]);
    let known = scan(&models, &sources, &[]);
    assert!(listed(&models, &sources, &[], &text(&linked)).removable);
    assert_eq!(known.len(), 2, "the link and LM Studio's file");
    let freed = remove_now(&models, &sources, &[], &text(&linked)).unwrap();
    assert_eq!(freed, 0, "its bytes are LM Studio's");
    assert!(!linked.exists());
    assert_eq!(fs::read(&usual).unwrap(), b"usual");
}

#[test]
fn s19_24_an_unknown_kind_gets_the_general_refusal() {
    let scratch = Scratch::new("kept-unknown-kind");
    let models = scratch.join("models");
    let file = write(&models, "x/y/Z.gguf", b"z");
    let known = Known {
        name: text(&file),
        title: "Z".to_owned(),
        author: "local file".to_owned(),
        quant: "GGUF".to_owned(),
        repo: None,
        source_quant: None,
        files: Some(vec![file.clone()]),
        size: 1,
        location: Some("path"),
        removable: true,
        added_by: "download_folder",
        vision: false,
        ollama: None,
        link_folder: None,
        scan_folder: None,
    };
    let kept = Kept::default();
    let refused =
        removable(&known, std::slice::from_ref(&file), &kept, &HashSet::new()).unwrap_err();
    assert_eq!(refused, Refusal::NotRemovable(text(&file)));
    assert!(file.exists());
}
