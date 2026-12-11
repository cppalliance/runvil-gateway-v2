//! The stand-in Hugging Face caches here are made inside each test's own
//! temporary folder ([`Scratch`]); the real cache is never named.

use super::CacheVersion;
use super::ENTRIES;
use super::readable;
use super::versions;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;
/// Writes `files` (path in the snapshot, bytes) into
/// `<cache>/<folder>/snapshots/<snapshot>`; that snapshot folder.
pub(crate) fn snapshot(
    cache: &Path,
    folder: &str,
    snapshot: &str,
    files: &[(&str, &[u8])],
) -> PathBuf {
    let place = cache.join(folder).join("snapshots").join(snapshot);
    fs::create_dir_all(&place).unwrap();
    for (path, bytes) in files {
        let file = place.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, bytes).unwrap();
    }
    place
}

/// Sets the modified time of the folder `folder`.
pub(crate) fn set_folder_time(folder: &Path, time: SystemTime) {
    let mut options = fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS to open a
        // folder.
        options.access_mode(0x100).custom_flags(0x0200_0000);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(folder).unwrap().set_modified(time).unwrap();
}

/// The names `<org>/<repo>:<label>` of `found`.
fn names(found: &[CacheVersion]) -> Vec<String> {
    found.iter().map(CacheVersion::name).collect()
}

#[test]
fn s19_6_each_complete_version_of_the_newest_snapshot_is_a_model() {
    let scratch = Scratch::new("hf-cache-newest");
    let cache = scratch.join("hub");
    // The newer snapshot has the smaller name, so only its time picks it.
    let old = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "ffff",
        &[("Tiny-Q2_K.gguf", b"old")],
    );
    let new = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1111",
        &[
            ("Tiny-Q4_K_M.gguf", b"four"),
            ("Tiny-Q8_0.gguf", b"eight!!"),
            ("deep/er/Tiny-Q5_K_M.gguf", b"five5"),
            ("README.md", b"# Tiny"),
        ],
    );
    let now = SystemTime::now();
    set_folder_time(&old, now - Duration::from_secs(3_600));
    set_folder_time(&new, now);
    // A repo without a snapshot, and one with an empty snapshots folder.
    fs::create_dir_all(cache.join("models--acme--Empty-GGUF")).unwrap();
    fs::create_dir_all(cache.join("models--acme--Bare-GGUF").join("snapshots")).unwrap();
    let found = versions(&cache);
    assert_eq!(
        names(&found),
        [
            "acme/Tiny-GGUF:Q4_K_M",
            "acme/Tiny-GGUF:Q8_0",
            "acme/Tiny-GGUF:Q5_K_M"
        ]
    );
    assert_eq!(found[0].files, [new.join("Tiny-Q4_K_M.gguf")]);
    assert_eq!(found[0].size, 4);
    assert_eq!(found[1].size, 7);
    assert_eq!(
        found[2].files,
        [new.join("deep").join("er").join("Tiny-Q5_K_M.gguf")]
    );
    assert!(found.iter().all(|version| version.projector.is_none()));
    // On a tie, the greater path.
    set_folder_time(&old, now);
    assert_eq!(names(&versions(&cache)), ["acme/Tiny-GGUF:Q2_K"]);
}

#[test]
fn s19_6_datasets_files_and_bad_names_are_skipped() {
    let scratch = Scratch::new("hf-cache-skipped");
    let cache = scratch.join("hub");
    let model = [("X-Q4_K_M.gguf", b"x".as_slice())];
    snapshot(&cache, "datasets--acme--Data", "1", &model);
    snapshot(&cache, "spaces--acme--Space", "1", &model);
    snapshot(&cache, "models--gpt2", "1", &model);
    snapshot(&cache, "models--acme--bad..name", "1", &model);
    snapshot(&cache, "models--acme--x.git", "1", &model);
    snapshot(&cache, "models--acme--a--b", "1", &model);
    snapshot(&cache, "models---acme--Tiny", "1", &model);
    snapshot(&cache, "models--acme--Good-GGUF", "1", &model);
    fs::create_dir_all(cache.join(".locks")).unwrap();
    fs::write(cache.join("version.txt"), b"1").unwrap();
    fs::write(cache.join("models--acme--File-GGUF"), b"not a folder").unwrap();
    assert_eq!(names(&versions(&cache)), ["acme/Good-GGUF:Q4_K_M"]);
    // A cache that is missing gives nothing.
    assert!(versions(&scratch.join("missing")).is_empty());
}

#[test]
fn s19_45_dot_underscore_files_in_a_snapshot_are_not_models() {
    let scratch = Scratch::new("hf-cache-dot-underscore");
    let cache = scratch.join("hub");
    let files = [
        ("._Tiny-Q8_0.gguf", b"meta".as_slice()),
        ("sub/._Tiny-Q2_K.gguf", b"meta".as_slice()),
        ("Tiny-Q4_K_M.gguf", b"tiny".as_slice()),
    ];
    snapshot(&cache, "models--acme--Tiny-GGUF", "1", &files);
    assert_eq!(names(&versions(&cache)), ["acme/Tiny-GGUF:Q4_K_M"]);
}

#[test]
fn s19_6_at_most_2000_entries_are_looked_at() {
    let scratch = Scratch::new("hf-cache-entries");
    let cache = scratch.join("hub");
    fs::create_dir_all(&cache).unwrap();
    // `a-…` sorts before `models--`.
    for at in 0..ENTRIES - 1 {
        fs::write(cache.join(format!("a-{at:04}")), b"").unwrap();
    }
    let model = [("X-Q4_K_M.gguf", b"x".as_slice())];
    snapshot(&cache, "models--acme--First-GGUF", "1", &model);
    snapshot(&cache, "models--acme--Second-GGUF", "1", &model);
    assert_eq!(names(&versions(&cache)), ["acme/First-GGUF:Q4_K_M"]);
}

#[test]
fn s19_6_a_split_model_missing_a_part_is_left_out() {
    let scratch = Scratch::new("hf-cache-split");
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Big-GGUF",
        "1",
        &[
            ("Big-Q4_K_M-00001-of-00002.gguf", b"a"),
            ("Q6_K/Big-Q6_K-00001-of-00002.gguf", b"bb"),
            ("Q6_K/Big-Q6_K-00002-of-00002.gguf", b"ccc"),
            ("Big-Q8_0.gguf", b"dddd"),
        ],
    );
    let found = versions(&cache);
    assert_eq!(names(&found), ["acme/Big-GGUF:Q8_0", "acme/Big-GGUF:Q6_K"]);
    assert_eq!(
        found[1].files,
        [
            place.join("Q6_K").join("Big-Q6_K-00001-of-00002.gguf"),
            place.join("Q6_K").join("Big-Q6_K-00002-of-00002.gguf"),
        ]
    );
    assert_eq!(found[1].size, 5);
}

#[test]
fn s19_6_the_projector_follows_s17_16() {
    let scratch = Scratch::new("hf-cache-projector");
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Eyes-GGUF",
        "1",
        &[
            ("Eyes-Q4_K_M.gguf", b"model"),
            ("Eyes-UD-Q4_K_M.gguf", b"ud model"),
            ("mmproj-Eyes-BF16.gguf", b"b"),
            ("mmproj-Eyes-F16.gguf", b"ff"),
            ("mmproj-Eyes-f32.gguf", b"f32"),
            ("mtp-Eyes-Q8_0.gguf", b"helper"),
            ("imatrix-Eyes.gguf", b"calibration"),
        ],
    );
    let found = versions(&cache);
    assert_eq!(
        names(&found),
        ["acme/Eyes-GGUF:Q4_K_M", "acme/Eyes-GGUF:UD-Q4_K_M"]
    );
    for version in &found {
        assert_eq!(version.projector, Some(place.join("mmproj-Eyes-F16.gguf")));
    }
    assert_eq!(found[0].size, 5 + 2);
    assert_eq!(
        found[0].all_files(),
        [
            place.join("Eyes-Q4_K_M.gguf"),
            place.join("mmproj-Eyes-F16.gguf")
        ]
    );
    // Without an `-f16.` one, the first in name order.
    let scratch = Scratch::new("hf-cache-projector-first");
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Eyes-GGUF",
        "1",
        &[
            ("Eyes-Q4_K_M.gguf", b"model"),
            ("mmproj-b.gguf", b"b"),
            ("mmproj-a.gguf", b"a"),
        ],
    );
    assert_eq!(
        versions(&cache)[0].projector,
        Some(place.join("mmproj-a.gguf"))
    );
}

#[test]
fn s19_6_s2_18_s2_19_a_network_private_system_or_credential_cache_is_never_read() {
    let scratch = Scratch::new("hf-cache-readable");
    let none = |_: &str| None;
    assert!(readable(&scratch.join("hub"), &none));
    // Named only: no such folder is made.
    assert!(!readable(&scratch.join(".unsloth").join("hub"), &none));
    assert!(!readable(
        &scratch.join("x").join("..").join(".UNSLOTH").join("hub"),
        &none
    ));
    // A credential or configuration folder (`HF_HOME=~/.config/...`).
    let config = scratch.join(".config").join("huggingface").join("hub");
    assert!(!readable(&config, &none));
    assert!(!readable(&scratch.join(".ssh").join("hub"), &none));
    if cfg!(windows) {
        assert!(!readable(Path::new(r"\\server\share\hub"), &none));
        assert!(!readable(Path::new(r"\??\C:\hub"), &none));
        assert!(!readable(Path::new("//server/share/hub"), &none));
        // A system folder, at its usual place or where its variable says.
        assert!(!readable(Path::new(r"C:\Windows\hub"), &none));
        let system = |name: &str| (name == "SystemRoot").then(|| r"D:\Win".into());
        assert!(!readable(Path::new(r"D:\win\x\hub"), &system));
    } else {
        assert!(!readable(Path::new("/etc/hub"), &none));
    }
}

#[test]
fn s19_6_a_folder_link_inside_the_cache_is_never_entered() {
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("hf-cache-folder-links");
    let cache = scratch.join("hub");
    let elsewhere = scratch.join("elsewhere");
    let outside = snapshot(
        &elsewhere,
        "models--acme--Linked-GGUF",
        "1",
        &[("Linked-Q4_K_M.gguf", b"l"), ("sub/Tiny-Q4_K_M.gguf", b"t")],
    );
    let place = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[("Tiny-Q8_0.gguf", b"eight")],
    );
    // A snapshot's subfolder, a snapshot and a repo folder, each a link.
    link_folder(&outside.join("sub"), &place.join("sub"));
    let snapshots = cache.join("models--acme--Snap-GGUF").join("snapshots");
    fs::create_dir_all(&snapshots).unwrap();
    link_folder(&outside, &snapshots.join("1"));
    link_folder(
        &elsewhere.join("models--acme--Linked-GGUF"),
        &cache.join("models--acme--Linked-GGUF"),
    );
    assert_eq!(names(&versions(&cache)), ["acme/Tiny-GGUF:Q8_0"]);
}

#[test]
fn s17_18_a_cache_blob_name_is_a_copy_identity() {
    use super::cache_copy;
    let scratch = Scratch::new("hf-cache-identity");
    let cache = scratch.join("hub");
    let repo = cache.join("models--acme--Tiny-GGUF");
    let blob_name = "a".repeat(64);
    let blobs = repo.join("blobs");
    fs::create_dir_all(&blobs).unwrap();
    fs::write(blobs.join(&blob_name), b"weights").unwrap();
    // A copy, not a link: known only by its size, so it counts.
    let copied = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[("Copy-Q8_0.gguf", b"weights")],
    );
    let other = Some("b".repeat(64));
    assert_eq!(
        cache_copy(
            &cache,
            ("acme", "Tiny-GGUF"),
            "Copy-Q8_0.gguf",
            7,
            other.as_deref()
        ),
        Some(copied.join("Copy-Q8_0.gguf"))
    );
    assert_eq!(
        cache_copy(&cache, ("acme", "Tiny-GGUF"), "Copy-Q8_0.gguf", 8, None),
        None
    );
    assert_eq!(
        cache_copy(&cache, ("acme", "Tiny-GGUF"), "../Copy-Q8_0.gguf", 7, None),
        None
    );
    assert_eq!(
        cache_copy(&cache, ("acme", "Other"), "Copy-Q8_0.gguf", 7, None),
        None
    );
    // A link to a blob named by 64 hexadecimal digits: that is its identity.
    let snap = repo.join("snapshots").join("2");
    fs::create_dir_all(&snap).unwrap();
    let link = snap.join("Tiny-Q8_0.gguf");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(blobs.join(&blob_name), &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(blobs.join(&blob_name), &link);
    if let Err(error) = made {
        // Windows without Developer Mode cannot make file links at all.
        assert_eq!(error.raw_os_error(), Some(1314), "{error}");
        eprintln!("skipped the link half: this account may not make file links ({error})");
        return;
    }
    let same = Some("A".repeat(64));
    assert_eq!(
        cache_copy(
            &cache,
            ("acme", "Tiny-GGUF"),
            "Tiny-Q8_0.gguf",
            7,
            same.as_deref()
        ),
        Some(link.clone()),
        "the same SHA-256, any letter case"
    );
    assert_eq!(
        cache_copy(
            &cache,
            ("acme", "Tiny-GGUF"),
            "Tiny-Q8_0.gguf",
            7,
            other.as_deref()
        ),
        None,
        "known to be another version"
    );
    assert_eq!(
        cache_copy(&cache, ("acme", "Tiny-GGUF"), "Tiny-Q8_0.gguf", 7, None),
        Some(link),
        "no SHA-256 listed: its size decides"
    );
}

#[test]
fn s17_18_s19_6_a_folder_link_on_the_way_to_a_cache_copy_is_never_followed() {
    use super::cache_copy;
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("hf-cache-copy-links");
    let cache = scratch.join("hub");
    let elsewhere = scratch.join("elsewhere");
    fs::create_dir_all(elsewhere.join("Q4_K_M")).unwrap();
    fs::write(elsewhere.join("Q4_K_M").join("X-Q4_K_M.gguf"), b"four").unwrap();
    // A linked folder inside a snapshot.
    let place = snapshot(&cache, "models--acme--X-GGUF", "1", &[]);
    link_folder(&elsewhere.join("Q4_K_M"), &place.join("Q4_K_M"));
    assert_eq!(
        cache_copy(&cache, ("acme", "X-GGUF"), "Q4_K_M/X-Q4_K_M.gguf", 4, None),
        None
    );
    // A linked `snapshots` folder: neither copies nor versions are read.
    let repo = cache.join("models--acme--Y-GGUF");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(elsewhere.join("snaps").join("1")).unwrap();
    fs::write(elsewhere.join("snaps").join("1").join("Y-Q8_0.gguf"), b"y").unwrap();
    link_folder(&elsewhere.join("snaps"), &repo.join("snapshots"));
    assert_eq!(
        cache_copy(&cache, ("acme", "Y-GGUF"), "Y-Q8_0.gguf", 1, None),
        None
    );
    assert!(
        versions(&cache).is_empty(),
        "{:?}",
        names(&versions(&cache))
    );
}

#[test]
fn s17_18_a_blob_s_name_decides_a_copy_by_text() {
    use super::{blob_identity_of, counts};
    let hex = "c".repeat(64);
    let target = std::path::Path::new("../../blobs").join(&hex);
    assert_eq!(blob_identity_of(&target), Some(hex.clone()));
    assert_eq!(
        blob_identity_of(std::path::Path::new("../../blobs/short")),
        None
    );
    let not_hex = format!("{}g", "c".repeat(63));
    assert_eq!(blob_identity_of(std::path::Path::new(&not_hex)), None);
    let upper = hex.to_uppercase();
    assert!(counts(Some(&upper), Some(&hex)), "same, any letter case");
    assert!(
        !counts(Some(&"d".repeat(64)), Some(&hex)),
        "another version"
    );
    assert!(counts(None, Some(&hex)), "no SHA-256 listed");
    assert!(counts(Some(&hex), None), "known only by its size");
}
