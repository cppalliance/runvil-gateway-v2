//! Stand-in Hermes folders here are made inside each test's own temporary
//! folder ([`Scratch`]); the real ones are never named.

use super::HERMES_ENTRIES;
use super::hermes_models;
use super::title;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::PathBuf;
#[test]
fn s19_13_hermes_models_top_level_split_complete_helpers_left_out() {
    let scratch = Scratch::new("hermes-models");
    let folder = scratch.join("models");
    fs::create_dir_all(folder.join("sub")).unwrap();
    let write = |name: &str| {
        let file = folder.join(name);
        fs::write(&file, b"gguf").unwrap();
        file
    };
    let plain = write("Alpha-Q4_K_M.GGUF");
    let first = write("Big-Q8_0-00001-of-00002.gguf");
    write("Big-Q8_0-00002-of-00002.gguf");
    // A split model missing a part, and a later part alone.
    write("Gap-00001-of-00003.gguf");
    write("Gap-00002-of-00003.gguf");
    write("Lone-00002-of-00002.gguf");
    // Not models: a projector, helper files, calibration files, others.
    write("mmproj-Alpha-f16.gguf");
    write("Alpha-MMPROJ.gguf");
    write("mtp-Alpha.gguf");
    write("Alpha-dspark-Q4_K_M.gguf");
    write("imatrix.gguf");
    write("notes.txt");
    fs::write(folder.join("sub").join("Deep.gguf"), b"deep").unwrap();
    let found = hermes_models(&folder);
    let files: Vec<PathBuf> = found.iter().map(|model| model.file.clone()).collect();
    assert_eq!(files, [plain, first]);
    assert_eq!(
        found[1].parts,
        [folder.join("Big-Q8_0-00002-of-00002.gguf")]
    );
    assert_eq!(found[1].projector, None);
    assert_eq!(found[1].size, 8);
    assert!(hermes_models(&scratch.join("missing")).is_empty());
}

#[test]
fn s19_13_at_most_2000_entries_looked_at_in_one_hermes_folder() {
    // Decision 346 (the owner's answer to 261): 2,000 entries per folder.
    let scratch = Scratch::new("hermes-entries");
    let folder = scratch.join("models");
    fs::create_dir_all(&folder).unwrap();
    let model = folder.join("Model.gguf");
    fs::write(&model, b"gguf").unwrap();
    let pad = |at: usize| fs::write(folder.join(format!("0pad-{at:04}.txt")), b"").unwrap();
    for at in 0..HERMES_ENTRIES - 1 {
        pad(at);
    }
    let files = |found: Vec<crate::library::disk::FolderModel>| -> Vec<PathBuf> {
        found.into_iter().map(|model| model.file).collect()
    };
    assert_eq!(files(hermes_models(&folder)), [model]);
    // One more and the model, last in name order, is never looked at.
    pad(HERMES_ENTRIES - 1);
    assert!(hermes_models(&folder).is_empty(), "past the 2,000 entries");
}

#[test]
fn s19_14_hermes_titles_drop_gguf_and_the_split_suffix() {
    assert_eq!(title("Alpha-Q4_K_M.GGUF"), "Alpha-Q4_K_M");
    assert_eq!(title("Big-Q8_0-00001-of-00002.gguf"), "Big-Q8_0");
    assert_eq!(title("Plain"), "Plain");
    assert_eq!(title("Big-00001-OF-00002.GGUF"), "Big");
    assert_eq!(title("Zero-00001-of-00000.gguf"), "Zero-00001-of-00000");
}

#[test]
fn s19_13_split_parts_match_in_any_letter_case_and_a_count_of_zero_is_no_split() {
    let scratch = Scratch::new("hermes-split-case");
    let folder = scratch.join("models");
    fs::create_dir_all(&folder).unwrap();
    let write = |name: &str| {
        let file = folder.join(name);
        fs::write(&file, b"gguf").unwrap();
        file
    };
    let first = write("Big-00001-of-00002.GGUF");
    let second = write("Big-00002-OF-00002.gguf");
    let zero = write("Zero-00001-of-00000.gguf");
    let found = hermes_models(&folder);
    let files: Vec<PathBuf> = found.iter().map(|model| model.file.clone()).collect();
    assert_eq!(files, [first, zero]);
    assert_eq!(found[0].parts, [second]);
    assert!(found[1].parts.is_empty());
}
