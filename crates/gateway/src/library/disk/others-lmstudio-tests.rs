//! Stand-in LM Studio folders here are made inside each test's own
//! temporary folder ([`Scratch`]); the real ones are never named.

use super::ENTRIES;
use super::downloads_folder;
use super::models;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

fn files(folder: &Path) -> Vec<PathBuf> {
    models(folder, Path::new("unused-links"))
        .into_iter()
        .map(|model| model.file)
        .collect()
}

#[test]
fn s19_10_downloads_folder_from_settings_json_with_bom() {
    let scratch = Scratch::new("lmstudio-settings");
    let settings = scratch.join("settings.json");
    let folder = scratch.join("Downloads Here");
    let escaped = serde_json::to_string(&folder.to_string_lossy()).unwrap();
    fs::write(
        &settings,
        format!("{{\"downloadsFolder\": {escaped}, \"other\": 1}}"),
    )
    .unwrap();
    assert_eq!(downloads_folder(&settings), Some(folder.clone()));
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend(format!("{{\"downloadsFolder\": {escaped}}}").bytes());
    fs::write(&settings, marked).unwrap();
    assert_eq!(downloads_folder(&settings), Some(folder));
    // Ignored: not text, not JSON, not an object, a missing file.
    for bad in [
        &b"{\"downloadsFolder\": 5}"[..],
        b"{\"downloadsFolder\": null}",
        b"not json",
        b"[]",
        b"{}",
    ] {
        fs::write(&settings, bad).unwrap();
        assert_eq!(
            downloads_folder(&settings),
            None,
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
    assert_eq!(downloads_folder(&scratch.join("missing.json")), None);
}

#[test]
fn s19_10_a_relative_downloads_folder_is_ignored() {
    let scratch = Scratch::new("lmstudio-relative");
    let settings = scratch.join("settings.json");
    for relative in ["models", r"sub\\models", "./models"] {
        fs::write(
            &settings,
            format!("{{\"downloadsFolder\": \"{relative}\"}}"),
        )
        .unwrap();
        assert_eq!(downloads_folder(&settings), None, "{relative}");
    }
}

#[test]
fn s19_10_r41_3_a_downloads_folder_outside_temp_is_never_read() {
    // Named as text only, at the temporary folder's drive root: never made
    // or looked at.
    let temp = std::env::temp_dir();
    let outside = temp
        .ancestors()
        .last()
        .unwrap()
        .join("gateway-v2-outside")
        .join("lm");
    let scratch = Scratch::new("lmstudio-outside");
    let settings = scratch.join("settings.json");
    let escaped = serde_json::to_string(&outside.to_string_lossy()).unwrap();
    fs::write(&settings, format!("{{\"downloadsFolder\": {escaped}}}")).unwrap();
    assert_eq!(downloads_folder(&settings), None);
}

#[test]
fn s19_10_publisher_model_layout_three_levels() {
    let scratch = Scratch::new("lmstudio-layout");
    let root = scratch.join("models");
    let top = write(&root, "Top.gguf", b"top");
    let one = write(&root, "loose/One-Q4.gguf", b"one");
    let model = write(&root, "acme/Tiny-GGUF/Tiny-Q8_0.gguf", b"tiny");
    let projector = write(&root, "acme/Tiny-GGUF/mmproj-Tiny-f16.gguf", b"eyes");
    write(&root, "acme/Tiny-GGUF/deeper/Deep.gguf", b"deep");
    write(&root, "acme/Tiny-GGUF/notes.txt", b"x");
    let found = models(&root, Path::new("unused-links"));
    assert_eq!(
        found
            .iter()
            .map(|model| model.file.clone())
            .collect::<Vec<_>>(),
        [top, model.clone(), one]
    );
    assert_eq!(found[1].projector, Some(projector));
    assert_eq!(found[1].size, 8);
    assert!(files(&scratch.join("missing")).is_empty());
}

#[test]
fn s19_10_at_most_2000_entries_and_never_into_links_or_protected_folders() {
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("lmstudio-limits");
    let root = scratch.join("models");
    let elsewhere = scratch.join("elsewhere");
    write(&elsewhere, "pub/m/Away.gguf", b"away");
    let kept = write(&root, "a/m/Kept.gguf", b"kept");
    link_folder(&elsewhere.join("pub"), &root.join("linked"));
    write(&root, "b/.studio_links/Linked.gguf", b"x");
    let links = root.join("own-links");
    write(&root, "own-links/x/Own.gguf", b"x");
    assert_eq!(
        models(&root, &links)
            .into_iter()
            .map(|model| model.file)
            .collect::<Vec<_>>(),
        [kept]
    );
    for at in 0..ENTRIES {
        fs::write(root.join(format!("0pad-{at:04}.txt")), b"").unwrap();
    }
    assert!(files(&root).is_empty(), "past the 2,000 entries");
}

#[test]
fn s19_10_at_most_2000_entries_looked_at_in_each_folder_on_its_own() {
    // Decision 358 (the owner's answer): the cap is per folder, as for
    // Ollama and Hermes (decision 346), so a big LM Studio folder never
    // quietly loses models.
    let scratch = Scratch::new("lmstudio-entries-each");
    let root = scratch.join("models");
    let first = write(&root, "a/m/A.gguf", b"a");
    let second = write(&root, "b/m/B.gguf", b"b");
    for folder in ["a/m", "b/m"] {
        for at in 0..1_500 {
            write(&root, &format!("{folder}/0pad-{at:04}.txt"), b"");
        }
    }
    assert_eq!(files(&root), [first.clone(), second]);
    // One folder holding more than 2,000 entries: the ones past the first
    // 2,000 in name order are never looked at.
    for at in 1_500..ENTRIES {
        write(&root, &format!("a/m/0pad-{at:04}.txt"), b"");
    }
    assert!(!files(&root).contains(&first), "past the 2,000 entries");
}
