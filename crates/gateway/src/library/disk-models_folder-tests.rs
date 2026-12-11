//! Models folders here are made inside each test's own temporary folder
//! ([`Scratch`]).

use super::ENTRIES;
use super::hand_put;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::PathBuf;
#[test]
fn s19_8_two_levels_only_at_most_2000() {
    let scratch = Scratch::new("models-folder-levels");
    let models = scratch.join("models");
    let write = |path: &str| {
        let place = path
            .split('/')
            .fold(models.clone(), |place, part| place.join(part));
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::write(&place, b"gguf").unwrap();
        place
    };
    let top = write("Top-Q4.gguf");
    let in_org = write("acme/Loose-Q8.gguf");
    // Two levels down: a download's folder, never looked at here.
    write("acme/Tiny-GGUF/Tiny-Q8_0.gguf");
    let other = write("zeta/Z.gguf");
    let found: Vec<PathBuf> = hand_put(&models)
        .into_iter()
        .map(|model| model.file)
        .collect();
    assert_eq!(found, [top, in_org, other.clone()]);

    // At most 2,000 entries, counted together: the models folder's own
    // first, then each folder in name order.
    for at in 0..ENTRIES {
        fs::write(models.join("acme").join(format!("pad-{at:04}.txt")), b"").unwrap();
    }
    let found: Vec<PathBuf> = hand_put(&models)
        .into_iter()
        .map(|model| model.file)
        .collect();
    assert!(found.contains(&models.join("Top-Q4.gguf")), "{found:?}");
    assert!(!found.contains(&other), "past the 2,000: {found:?}");
    assert!(hand_put(&scratch.join("missing")).is_empty());
}

#[test]
fn s19_8_s2_19_a_folder_link_in_the_models_folder_is_never_entered() {
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("models-folder-link");
    let models = scratch.join("models");
    let elsewhere = scratch.join("elsewhere");
    fs::create_dir_all(&models).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("Away.gguf"), b"away").unwrap();
    link_folder(&elsewhere, &models.join("linked"));
    assert!(hand_put(&models).is_empty());
}
