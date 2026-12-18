//! Stand-in Ollama folders and the Gateway's link folder are made inside
//! each test's own temporary folder ([`Scratch`]). On this laptop file
//! links cannot be made, so links fall back to hard links (same drive).

use super::Made;
use super::NO_LINK_FOLDER;
use super::NO_MODEL_LINK;
use super::NO_PROJECTOR_LINK;
use super::folder;
use super::link_name;
use super::make;
use super::prepare;
use super::same_file;
use super::tag_folder;
use crate::disk::ollama::Tag;
use crate::disk::ollama::tags;
use crate::disk::ollama::tests::blob;
use crate::disk::ollama::tests::blob_file;
use crate::disk::ollama::tests::layer;
use crate::disk::ollama::tests::manifest;
use crate::disk::ollama::tests::pulled;
use crate::scratch::Scratch;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// The tags of the Ollama folder `ollama`.
fn found(ollama: &Path) -> Vec<Tag> {
    tags(ollama, Path::new("unused-links"))
        .into_iter()
        .map(|model| model.tag)
        .collect()
}

/// Every entry under `root`, links not followed: path and size.
fn listing(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(place) = pending.pop() {
        let meta = fs::symlink_metadata(&place).unwrap();
        entries.push((place.clone(), meta.len()));
        if meta.is_dir() && !meta.file_type().is_symlink() {
            for entry in fs::read_dir(&place).unwrap() {
                pending.push(entry.unwrap().path());
            }
        }
    }
    entries.sort();
    entries
}

/// Removes a folder link: a directory link on Windows, a symlink elsewhere.
fn remove_link(path: &Path) {
    #[cfg(windows)]
    fs::remove_dir(path).unwrap();
    #[cfg(unix)]
    fs::remove_file(path).unwrap();
}

#[test]
fn s19_12_link_names_never_collide_across_folders_or_tags() {
    let scratch = Scratch::new("links-collide");
    let links = folder(&scratch.join("runtime"));
    let one = scratch.join("one");
    let two = scratch.join("two");
    pulled(&one, "registry.ollama.ai/library/tiny/latest", b"one");
    pulled(&two, "registry.ollama.ai/library/tiny/latest", b"two");
    // `foo-bar:x` and `foo:bar-x` both read `foo-bar-x.gguf`.
    pulled(&one, "registry.ollama.ai/library/foo-bar/x", b"foo-bar");
    pulled(&one, "registry.ollama.ai/library/foo/bar-x", b"foo");
    pulled(&one, "hf.co/org/repo/Q8_0", b"hf");
    let mut made = Vec::new();
    for tag in found(&one).iter().chain(&found(&two)) {
        let link = prepare(&links, tag).unwrap();
        assert!(link.model.starts_with(&links), "{link:?}");
        assert_eq!(link.model.parent().unwrap(), tag_folder(&links, tag));
        assert_eq!(
            link.model.file_name().unwrap().to_string_lossy(),
            link_name(tag)
        );
        assert!(same_file(
            &link.model,
            &crate::disk::ollama::read(tag).unwrap().model
        ));
        made.push(link.model);
    }
    let names: Vec<String> = made
        .iter()
        .map(|link| link.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "hf.co-org-repo-Q8_0.gguf",
            "foo-bar-x.gguf",
            "foo-bar-x.gguf",
            "tiny-latest.gguf",
            "tiny-latest.gguf"
        ]
    );
    let mut distinct = made.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), made.len(), "{made:?}");
    assert_eq!(fs::read(&made[0]).unwrap(), b"hf");
    assert_eq!(fs::read(&made[1]).unwrap(), b"foo");
    assert_eq!(fs::read(&made[2]).unwrap(), b"foo-bar");
    assert_eq!(fs::read(&made[3]).unwrap(), b"one");
    assert_eq!(fs::read(&made[4]).unwrap(), b"two");
    // The folder is named by 16 hex digits of the Ollama folder, then of
    // the tag.
    let parts: Vec<String> = made[3]
        .strip_prefix(&links)
        .unwrap()
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    assert_eq!(parts.len(), 3);
    for hex in &parts[..2] {
        assert_eq!(hex.len(), 16);
        assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()), "{hex}");
    }
}

#[test]
fn s19_12_an_existing_same_file_link_is_kept() {
    let scratch = Scratch::new("links-kept");
    let links = folder(&scratch.join("runtime"));
    let ollama = scratch.join("ollama");
    let model = pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let tag = found(&ollama).remove(0);
    let first = make(&links, &tag, &model, None).unwrap();
    // Held open without letting it be replaced: making it again must keep
    // it, not put a new link in its place.
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_SHARE_READ only: a rename over it fails while it is open.
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&first.model)
            .unwrap()
    };
    let again = make(&links, &tag, &model, None).unwrap();
    assert_eq!(again, first);
    #[cfg(windows)]
    drop(held);
    // Another file in its place is replaced by a link.
    fs::remove_file(&first.model).unwrap();
    fs::write(&first.model, b"another file").unwrap();
    let replaced = make(&links, &tag, &model, None).unwrap();
    assert!(same_file(&replaced.model, &model));
    assert_eq!(fs::read(&replaced.model).unwrap(), b"tiny");
    // No temporary file is left beside it.
    let beside: Vec<_> = fs::read_dir(first.model.parent().unwrap())
        .unwrap()
        .collect();
    assert_eq!(beside.len(), 1);
}

#[test]
fn s19_12_a_tag_without_a_projector_loses_only_its_old_projector_link() {
    let scratch = Scratch::new("links-projector");
    let links = folder(&scratch.join("runtime"));
    let ollama = scratch.join("ollama");
    let model = blob(&ollama, b"model");
    let eyes = blob(&ollama, b"eyes");
    let path = "registry.ollama.ai/library/tiny/latest";
    manifest(
        &ollama,
        path,
        &json!({"layers": [layer("model", &model), layer("projector", &eyes)]}),
    );
    let tag = found(&ollama).remove(0);
    let with = prepare(&links, &tag).unwrap();
    let projector = with.projector.clone().unwrap();
    assert_eq!(
        projector.file_name().unwrap().to_string_lossy(),
        "tiny-latest-mmproj.gguf"
    );
    assert!(same_file(&projector, &blob_file(&ollama, &eyes)));
    // Pulled again without a projector.
    manifest(&ollama, path, &json!({"layers": [layer("model", &model)]}));
    let without = prepare(&links, &tag).unwrap();
    assert_eq!(
        without,
        Made {
            model: with.model.clone(),
            projector: None
        }
    );
    assert!(fs::symlink_metadata(&projector).is_err());
    assert_eq!(fs::read(blob_file(&ollama, &eyes)).unwrap(), b"eyes");
}

#[test]
fn s19_12_no_link_possible_gives_the_spec_message() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("links-none");
    let ollama = scratch.join("ollama");
    let model = pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let tag = found(&ollama).remove(0);
    let links = folder(&scratch.join("runtime"));
    let missing = ollama.join("blobs").join("sha256-missing");
    assert_eq!(make(&links, &tag, &missing, None), Err(NO_MODEL_LINK));
    assert_eq!(
        make(&links, &tag, &model, Some(&missing)),
        Err(NO_PROJECTOR_LINK)
    );
    // The link folder is a file.
    let runtime = scratch.join("runtime-file");
    fs::create_dir_all(&runtime).unwrap();
    fs::write(folder(&runtime), b"").unwrap();
    assert_eq!(
        make(&folder(&runtime), &tag, &model, None),
        Err(NO_LINK_FOLDER)
    );
    // The link folder is a link or junction into Ollama's folder: nothing
    // is ever made there.
    let runtime = scratch.join("runtime-link");
    fs::create_dir_all(&runtime).unwrap();
    let before = listing(&ollama);
    link_folder(&ollama, &folder(&runtime));
    assert_eq!(
        make(&folder(&runtime), &tag, &model, None),
        Err(NO_LINK_FOLDER)
    );
    // A manifest that no longer names a model.
    fs::write(&tag.manifest, b"{}").unwrap();
    assert_eq!(
        prepare(&links, &tag).map_err(|error| error.to_string()),
        Err(NO_MODEL_LINK.to_owned())
    );
    fs::remove_dir(folder(&runtime)).unwrap_or_else(|_| fs::remove_file(folder(&runtime)).unwrap());
    let mut after = listing(&ollama);
    // Only the test's own change to the manifest.
    let manifest_at = after
        .iter()
        .position(|(path, _)| *path == tag.manifest)
        .unwrap();
    after[manifest_at].1 = before[manifest_at].1;
    assert_eq!(before, after);
}

#[test]
fn s19_46_a_tag_pulled_again_links_the_new_blob() {
    let scratch = Scratch::new("links-again");
    let links = folder(&scratch.join("runtime"));
    let ollama = scratch.join("ollama");
    pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"first");
    let tag = found(&ollama).remove(0);
    let first = prepare(&links, &tag).unwrap();
    assert_eq!(fs::read(&first.model).unwrap(), b"first");
    let second = pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"second");
    let again = prepare(&links, &tag).unwrap();
    assert_eq!(again.model, first.model);
    assert!(same_file(&again.model, &second));
    assert_eq!(fs::read(&again.model).unwrap(), b"second");
}

#[test]
fn s19_12_a_link_or_junction_at_any_level_of_the_gateway_s_folders_is_refused() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("links-levels");
    let ollama = scratch.join("ollama");
    let model = pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let tag = found(&ollama).remove(0);
    let before = listing(&ollama);
    // `.runvil` itself a junction into another app's folder.
    let home = scratch.join("home-a");
    fs::create_dir_all(&home).unwrap();
    link_folder(&ollama, &home.join(".runvil"));
    let links = folder(&home.join(".runvil").join("runtime"));
    assert_eq!(make(&links, &tag, &model, None), Err(NO_LINK_FOLDER));
    // `runtime` a junction.
    let state = scratch.join("home-b").join(".runvil");
    fs::create_dir_all(&state).unwrap();
    link_folder(&ollama, &state.join("runtime"));
    let links = folder(&state.join("runtime"));
    assert_eq!(make(&links, &tag, &model, None), Err(NO_LINK_FOLDER));
    // A hex folder inside `ollama-links` a junction.
    let links = folder(&scratch.join("home-c").join(".runvil").join("runtime"));
    let by_folder = tag_folder(&links, &tag).parent().unwrap().to_path_buf();
    fs::create_dir_all(&links).unwrap();
    link_folder(&ollama, &by_folder);
    assert_eq!(make(&links, &tag, &model, None), Err(NO_LINK_FOLDER));
    // The tag's own folder a junction.
    let links = folder(&scratch.join("home-d").join(".runvil").join("runtime"));
    let own = tag_folder(&links, &tag);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    link_folder(&ollama, &own);
    assert_eq!(make(&links, &tag, &model, None), Err(NO_LINK_FOLDER));
    assert_eq!(
        before,
        listing(&ollama),
        "nothing was made in Ollama's folder"
    );
    for link in [
        scratch.join("home-a").join(".runvil"),
        state.join("runtime"),
        by_folder,
        own,
    ] {
        remove_link(&link);
    }
}

#[test]
fn s19_12_a_folder_or_junction_at_the_link_s_own_name_is_refused() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("links-own-name");
    let ollama = scratch.join("ollama");
    let model = pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let tag = found(&ollama).remove(0);
    let before = listing(&ollama);
    let links = folder(&scratch.join("runtime"));
    let place = tag_folder(&links, &tag).join(link_name(&tag));
    fs::create_dir_all(&place).unwrap();
    assert_eq!(make(&links, &tag, &model, None), Err(NO_MODEL_LINK));
    assert!(fs::symlink_metadata(&place).unwrap().is_dir());
    fs::remove_dir(&place).unwrap();
    link_folder(&ollama, &place);
    assert_eq!(make(&links, &tag, &model, None), Err(NO_MODEL_LINK));
    assert!(
        fs::symlink_metadata(&place)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    remove_link(&place);
    assert_eq!(
        before,
        listing(&ollama),
        "nothing was made in Ollama's folder"
    );
}
