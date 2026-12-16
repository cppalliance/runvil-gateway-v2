//! Each test lists a folder made inside its own temporary folder. Links are
//! judged from their stored text; no link to another computer is ever
//! made: such targets are judged as text, and the drive check is stood in
//! for by a closure, so nothing could be contacted.

use super::Entry;
#[cfg(windows)]
use super::FakeDrives;
use super::Listed;
use super::Rules;
use super::judged_link;
use super::listed;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
fn none(_: &str) -> Option<OsString> {
    None
}

fn anywhere(_: &Path) -> bool {
    true
}

/// `folder` listed with `local` deciding the drives, and the system
/// folders read through `var`.
fn look(
    folder: &Path,
    show_hidden: bool,
    local: &dyn Fn(&Path) -> bool,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Listed {
    let links = folder.join("ollama-links");
    let rules = Rules {
        local,
        links: &links,
        var,
    };
    listed(folder, fs::read_dir(folder).unwrap(), show_hidden, &rules)
}

/// Writes an empty file at `path` (with `/`) under `root`.
fn touch(root: &Path, path: &str) {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(place, b"").unwrap();
}

fn folder(root: &Path, path: &str) {
    fs::create_dir_all(root.join(path)).unwrap();
}

fn entry(name: &str, has_models: bool, hidden: bool) -> Entry {
    Entry {
        name: name.to_owned(),
        has_models,
        hidden,
    }
}

#[test]
fn s19_23_entries_sorted_models_plain_hidden() {
    let scratch = Scratch::new("browse-entries");
    let root = scratch.path();
    folder(root, "zeta");
    folder(root, "Alpha");
    touch(root, "beta/x.gguf");
    folder(root, "models--a--b");
    folder(root, ".hidden");
    touch(root, ".cache/config.json");
    touch(root, "deep/sub/model.safetensors");
    touch(root, "deeper/a/b/x.gguf");
    touch(root, "Adapter/adapter_config.json");
    touch(root, "file.gguf");
    touch(root, "B.safetensors");
    touch(root, ".quiet.gguf");
    touch(root, "notes.txt");
    let shown = look(root, false, &anywhere, &none);
    assert_eq!(
        shown.entries,
        [
            entry("Adapter", true, false),
            entry("beta", true, false),
            entry("deep", true, false),
            entry("models--a--b", true, false),
            entry("Alpha", false, false),
            entry("deeper", false, false),
            entry("zeta", false, false),
        ]
    );
    assert_eq!(shown.model_files_here, ["B.safetensors", "file.gguf"]);
    assert!(!shown.truncated);
    let all = look(root, true, &anywhere, &none);
    assert_eq!(
        all.entries,
        [
            entry(".cache", true, true),
            entry("Adapter", true, false),
            entry("beta", true, false),
            entry("deep", true, false),
            entry("models--a--b", true, false),
            entry("Alpha", false, false),
            entry("deeper", false, false),
            entry("zeta", false, false),
            entry(".hidden", false, true),
        ]
    );
    assert_eq!(
        all.model_files_here,
        [".quiet.gguf", "B.safetensors", "file.gguf"]
    );
}

#[test]
#[cfg(windows)]
fn s19_23_has_models_looks_at_a_folder_s_first_64_entries() {
    let scratch = Scratch::new("browse-first-64");
    let root = scratch.path();
    for at in 0..64 {
        touch(root, &format!("late/a{at:02}.txt"));
        touch(root, &format!("in-time/a{at:02}.txt"));
    }
    // Windows lists names in order: `z.gguf` comes 65th.
    touch(root, "late/z.gguf");
    touch(root, "in-time/0.gguf");
    let names: Vec<(String, bool)> = look(root, false, &anywhere, &none)
        .entries
        .into_iter()
        .map(|entry| (entry.name, entry.has_models))
        .collect();
    assert_eq!(
        names,
        [("in-time".to_owned(), true), ("late".to_owned(), false)]
    );
}

#[test]
fn s19_23_name_filters_credential_system_and_own_link_folders() {
    let scratch = Scratch::new("browse-filters");
    let root = scratch.path();
    for name in [".aws", "keyrings", "Mozilla", "sys", "ollama-links", "kept"] {
        touch(root, &format!("{name}/x.gguf"));
    }
    let system = root.join("sys");
    let var = |name: &str| (name == "SystemRoot").then(|| OsString::from(&system));
    let names: Vec<String> = look(root, true, &anywhere, &var)
        .entries
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    if cfg!(windows) {
        assert_eq!(names, ["kept"]);
    } else {
        // SystemRoot has no special meaning on Unix.
        assert_eq!(names, ["kept", "sys"]);
    }
}

#[test]
fn s19_23_truncated_after_2000() {
    let scratch = Scratch::new("browse-truncated");
    let root = scratch.path();
    for at in 0..2_000 {
        touch(root, &format!("f{at:04}.txt"));
    }
    assert!(!look(root, false, &anywhere, &none).truncated);
    touch(root, "one-more.txt");
    assert!(look(root, false, &anywhere, &none).truncated);
}

#[test]
fn s19_45_dot_underscore_files_left_out() {
    let scratch = Scratch::new("browse-dot-underscore");
    let root = scratch.path();
    touch(root, "._model.gguf");
    touch(root, "._weights.safetensors");
    touch(root, "only-meta/._a.gguf");
    touch(root, "only-meta/._config.json");
    folder(root, "._folder");
    for show_hidden in [false, true] {
        let shown = look(root, show_hidden, &anywhere, &none);
        assert_eq!(shown.entries, [entry("only-meta", false, false)]);
        assert!(shown.model_files_here.is_empty());
    }
}

#[test]
fn s19_23_s2_18_link_targets_are_judged_from_their_text() {
    let scratch = Scratch::new("browse-link-targets");
    let link = scratch.join("models").join("link");
    for stored in [
        scratch.join("elsewhere").join(".unsloth").join("models"),
        Path::new("..").join(".unsloth"),
    ] {
        assert_eq!(judged_link(&link, &stored, &anywhere), None);
    }
    assert_eq!(
        judged_link(&link, Path::new("sub"), &anywhere),
        Some(scratch.join("models").join("sub"))
    );
    if cfg!(windows) {
        let link = Path::new(r"C:\models\link");
        for stored in [
            r"\\server\share",
            r"//server/share",
            r"\??\UNC\server\share",
            r"\\?\UNC\server\share",
            r"\\?\GLOBALROOT\Device\Mup\server\share",
            r"\??\Volume{01234567-89ab-cdef-0123-456789abcdef}\x",
            r"C:\elsewhere\.unsloth\models",
            r"..\.unsloth",
        ] {
            assert_eq!(
                judged_link(link, Path::new(stored), &anywhere),
                None,
                "{stored}"
            );
        }
        for (stored, leads) in [
            (r"\??\C:\work", r"C:\work"),
            (r"\\?\D:\work", r"D:\work"),
            (r"..\other", r"C:\other"),
            (r"sub", r"C:\models\sub"),
        ] {
            assert_eq!(
                judged_link(link, Path::new(stored), &anywhere),
                Some(PathBuf::from(leads)),
                "{stored}"
            );
        }
        // A drive that is not this computer's: refused from the table.
        let nowhere = |_: &Path| false;
        assert_eq!(judged_link(link, Path::new(r"\??\Z:\x"), &nowhere), None);
    }
}

#[test]
#[cfg(windows)]
fn s19_23_a_link_naming_another_computer_is_left_out_unread() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("browse-far-link");
    let root = scratch.join("root");
    touch(&scratch.join("near-target"), "x.gguf");
    folder(&root, "");
    link_folder(&scratch.join("near-target"), &root.join("near"));
    // Windows makes no junction to a drive that is not there, so the
    // drive check stands in: it calls the far folder another computer's.
    // The folder is a real local one, so even a mistake contacts nothing.
    touch(&scratch.join("far-target"), "x.gguf");
    link_folder(&scratch.join("far-target"), &root.join("far"));
    let drives = FakeDrives::here().into_drives();
    let local =
        |path: &Path| !path.to_string_lossy().contains("far-target") && drives.is_local(path);
    let shown = look(&root, true, &local, &none);
    assert_eq!(shown.entries, [entry("near", true, false)]);
}
