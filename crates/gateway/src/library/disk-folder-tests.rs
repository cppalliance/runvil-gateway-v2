//! Folders here are made inside each test's own temporary folder
//! ([`Scratch`]).

use super::FolderModel;
use super::Kind;
use super::Picked;
use super::entries;
use super::files;
use super::models;
use super::pick;
use crate::llama::scratch::Scratch;
use std::fs;
fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn picked(model: &str, parts: &[&str], projector: Option<&str>) -> Picked {
    Picked {
        model: model.to_owned(),
        parts: names(parts),
        projector: projector.map(str::to_owned),
    }
}

#[test]
fn s19_9_one_model_gets_the_f16_projector_several_get_none() {
    // One model: `-f16.` first, whatever the order.
    let one = names(&[
        "MMPROJ-model-bf16.gguf",
        "Model-Q4_K_M.GGUF",
        "mmproj-model-F16.gguf",
        "notes.txt",
        "readme.gguf.txt",
    ]);
    assert_eq!(
        pick(&one),
        [picked(
            "Model-Q4_K_M.GGUF",
            &[],
            Some("mmproj-model-F16.gguf")
        )]
    );
    // Then `-bf16.`, then `-f32.`, then the first in name order.
    let bf16 = names(&["Model.gguf", "mmproj-a-f32.gguf", "mmproj-b-bf16.gguf"]);
    assert_eq!(
        pick(&bf16)[0].projector.as_deref(),
        Some("mmproj-b-bf16.gguf")
    );
    let f32 = names(&["Model.gguf", "mmproj-a.gguf", "mmproj-b-f32.gguf"]);
    assert_eq!(
        pick(&f32)[0].projector.as_deref(),
        Some("mmproj-b-f32.gguf")
    );
    let first = names(&["Model.gguf", "mmproj-a.gguf", "mmproj-b.gguf"]);
    assert_eq!(pick(&first)[0].projector.as_deref(), Some("mmproj-a.gguf"));
    // A projector is named by its start only: `x-mmproj.gguf` is a model.
    let several = names(&["A-Q4.gguf", "B-Q8.gguf", "mmproj-f16.gguf"]);
    assert_eq!(
        pick(&several),
        [
            picked("A-Q4.gguf", &[], None),
            picked("B-Q8.gguf", &[], None)
        ]
    );
    let not_projector = names(&["x-mmproj.gguf"]);
    assert_eq!(pick(&not_projector), [picked("x-mmproj.gguf", &[], None)]);
    assert!(pick(&names(&["mmproj-f16.gguf"])).is_empty());
}

#[test]
fn s19_9_only_the_first_part_of_a_split_model_counts() {
    let split = names(&[
        "Big-Q4_K_M-00001-of-00003.gguf",
        "Big-Q4_K_M-00002-of-00003.gguf",
        "Big-Q4_K_M-00003-of-00003.gguf",
        "Lone-00002-of-00002.gguf",
        "mmproj-Big-f16.gguf",
    ]);
    assert_eq!(
        pick(&split),
        [picked(
            "Big-Q4_K_M-00001-of-00003.gguf",
            &[
                "Big-Q4_K_M-00002-of-00003.gguf",
                "Big-Q4_K_M-00003-of-00003.gguf"
            ],
            Some("mmproj-Big-f16.gguf")
        )]
    );
    // A part missing: the first part still counts, with what is there.
    let missing = names(&["Big-00001-of-00003.gguf", "Big-00003-of-00003.gguf"]);
    assert_eq!(
        pick(&missing),
        [picked(
            "Big-00001-of-00003.gguf",
            &["Big-00003-of-00003.gguf"],
            None
        )]
    );
}

#[test]
fn s19_9_a_folder_s_models_with_their_files_and_sizes() {
    let scratch = Scratch::new("folder-models");
    let folder = scratch.join("models");
    fs::create_dir_all(folder.join("sub")).unwrap();
    for (name, bytes) in [
        ("b-00001-of-00002.gguf", b"one".as_slice()),
        ("b-00002-of-00002.gguf", b"two!"),
        ("mmproj-b-f16.gguf", b"ey"),
        ("a.txt", b"not a model"),
    ] {
        fs::write(folder.join(name), bytes).unwrap();
    }
    let mut budget = 3;
    let listed = entries(&folder, &mut budget);
    assert_eq!(budget, 0, "taken from the budget");
    assert_eq!(
        listed,
        [
            ("a.txt".to_owned(), Kind::File),
            ("b-00001-of-00002.gguf".to_owned(), Kind::File),
            ("b-00002-of-00002.gguf".to_owned(), Kind::File),
        ]
    );
    let mut budget = 100;
    let all = entries(&folder, &mut budget);
    assert_eq!(budget, 95);
    assert!(all.contains(&("sub".to_owned(), Kind::Folder)));
    let found = models(&folder, &files(&all), 10);
    assert_eq!(
        found,
        [FolderModel {
            file: folder.join("b-00001-of-00002.gguf"),
            parts: vec![folder.join("b-00002-of-00002.gguf")],
            projector: Some(folder.join("mmproj-b-f16.gguf")),
            size: 9,
        }]
    );
    assert_eq!(found[0].all_files().len(), 3);
    assert!(
        models(&folder, &files(&all), 0).is_empty(),
        "at most `most`"
    );
}

#[test]
fn s19_45_dot_underscore_files_are_not_models() {
    let scratch = Scratch::new("folder-dot-underscore");
    let folder = scratch.join("models");
    fs::create_dir_all(&folder).unwrap();
    for name in [
        "._Model-Q4_K_M.gguf",
        "._mmproj-f16.gguf",
        "Model-Q4_K_M.gguf",
    ] {
        fs::write(folder.join(name), b"x").unwrap();
    }
    let mut budget = 2_000;
    let all = entries(&folder, &mut budget);
    assert_eq!(all, [("Model-Q4_K_M.gguf".to_owned(), Kind::File)]);
    let found = models(&folder, &files(&all), 10);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].projector, None);
}
