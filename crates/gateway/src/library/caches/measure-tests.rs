//! Every folder here is made inside the test's own folder; drive roots,
//! the real home folder and other computers are only ever named as text.

use super::Guard;
use super::Judge;
use super::Named;
use super::Root;
use super::entries;
use super::judged;
use super::too_close;
use super::walk;
use crate::library::browse::Fake;
use crate::library::browse::Place;
use crate::library::browse::StandIn;
use crate::library::browse::Table;
use crate::library::browse::place_of;
use crate::library::remove::tests::link_folder;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// `path` as the disk names it.
fn real(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    crate::library::disk::plain(&real).unwrap()
}

fn later() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "each check of S-19.35 in order, one case each"
)]
fn s19_35_each_check_message() {
    let scratch = Scratch::new("s19_35_each_check_message");
    let table = Fake::here();
    let local = |place: &Path| place_of(&table, place) == Place::Local;
    let links = scratch.join("no-links");
    let judge = Judge {
        local: &local,
        links: &links,
    };
    let home = scratch.join("home");
    let state = home.join(".runvil");
    let runtime = state.join("runtime");
    let hf_home = home.join(".cache").join("huggingface");
    let caches = scratch.join("caches");
    let hub = caches.join("hub");
    let mpl = scratch.join("mpl-holder").join("mpl");
    for folder in [&runtime.join("sub"), &hf_home, &hub, &mpl] {
        fs::create_dir_all(folder).unwrap();
    }
    let named = |places: &[&PathBuf]| -> Vec<Named> {
        places
            .iter()
            .map(|place| Named::new((*place).clone(), &judge))
            .collect()
    };
    let guard = Guard {
        protected: named(&[&home, &state, &runtime, &hf_home, &hf_home.join("token")]),
        protected_for_own: named(&[&home, &hf_home]),
        program: named(&[&state, &runtime]),
        held: vec![
            ("hf_hub", Named::new(hub.clone(), &judge), false),
            ("matplotlib", Named::new(mpl.clone(), &judge), true),
        ],
    };
    let check = |folder: &Path, key: &str, own: bool| judged(folder, key, own, &guard, &judge);
    let blocked = |shown: bool, message: String| Root::Blocked(shown, message);
    let p = |path: &Path| path.display().to_string();

    let relative = Path::new(r"relative\cache");
    assert_eq!(
        check(relative, "uv", false),
        blocked(
            false,
            format!("Cache root is not an absolute path: {}", p(relative))
        )
    );
    let target = scratch.join("target");
    fs::create_dir(&target).unwrap();
    let link = scratch.join("link");
    link_folder(&target, &link);
    assert_eq!(
        check(&link, "uv", false),
        blocked(true, format!("Cache root is a symlink: {}", p(&link)))
    );
    assert!(too_close(Path::new(r"C:\")));
    assert!(too_close(Path::new(r"C:\one")));
    assert!(!too_close(Path::new(r"C:\one\two")));
    let file = scratch.join("file");
    write(&file, 1);
    assert_eq!(
        check(&file, "uv", false),
        blocked(
            false,
            format!("Cache root is not a directory: {}", p(&file))
        )
    );
    assert_eq!(
        check(&home, "uv", false),
        blocked(
            true,
            format!("Refusing to delete a protected location: {}", p(&home))
        )
    );
    assert_eq!(
        check(&scratch.join("."), "uv", false),
        blocked(
            true,
            format!(
                "Refusing to empty {}: it contains the protected location {}",
                p(&scratch.join(".")),
                p(&home)
            )
        )
    );
    let inside = runtime.join("sub");
    assert_eq!(
        check(&inside, "uv", false),
        blocked(
            true,
            format!(
                "Refusing to empty {}: it sits inside the protected folder {}",
                p(&inside),
                p(&state)
            )
        )
    );
    assert_eq!(
        check(&caches, "uv", false),
        blocked(
            true,
            format!(
                "Refusing to empty {}: it holds the opt-in cache {}, which is only ever cleared when it is asked for by name",
                p(&caches),
                p(&hub)
            )
        )
    );
    let holder = scratch.join("mpl-holder");
    assert_eq!(
        check(&holder, "numba", false),
        blocked(
            true,
            format!(
                "Refusing to empty {}: it holds the matplotlib cache {}",
                p(&holder),
                p(&mpl)
            )
        )
    );
    // A row is never refused for holding its own folder.
    assert_eq!(check(&hub, "hf_hub", false), Root::Folder(real(&hub)));
    assert_eq!(check(&mpl, "matplotlib", false), Root::Folder(real(&mpl)));
    // The program's own rows are checked only against the home folder and
    // the Hugging Face homes.
    assert_eq!(
        check(&runtime, "gateway_runtime", true),
        Root::Folder(real(&runtime))
    );
    assert_eq!(
        check(&home, "gateway_runtime", true),
        blocked(
            true,
            format!("Refusing to delete a protected location: {}", p(&home))
        )
    );
    // Not there, or in another app's private folder (named, never made):
    // left out.
    assert_eq!(check(&scratch.join("missing"), "uv", false), Root::Away);
    assert_eq!(
        check(&scratch.join(".unsloth").join("cache"), "uv", false),
        Root::Away
    );
}

#[test]
fn s19_35_s2_18_a_folder_on_another_computer_s_drive_is_never_touched() {
    let scratch = Scratch::new("s19_35_another_computer");
    let remote = scratch.join("remote");
    fs::create_dir(&remote).unwrap();
    write(&remote.join("file"), 3);
    let mut table = Fake::here();
    table.remote_folders = vec![remote.clone()];
    let missing = table.no_device_letter();
    let table: Arc<dyn Table> = Arc::new(table);
    let _stand_in = StandIn::put(Arc::clone(&table));
    let local = |place: &Path| place_of(table.as_ref(), place) == Place::Local;
    let links = scratch.join("no-links");
    let judge = Judge {
        local: &local,
        links: &links,
    };
    let guard = Guard::default();
    for folder in [
        remote.clone(),
        remote.join("inner"),
        PathBuf::from(format!(r"{missing}:\caches\uv")),
        PathBuf::from(r"\\server\share\cache"),
    ] {
        assert_eq!(
            judged(&folder, "uv", false, &guard, &judge),
            Root::Away,
            "{folder:?}"
        );
        assert!(!judge.may_touch(&folder), "{folder:?}");
    }
    // A junction leading to the remote folder is not followed either.
    let link = scratch.join("link");
    link_folder(&remote, &link);
    assert!(!judge.may_touch(&link.join("inner")));
}

#[test]
fn s19_35_links_junctions_and_link_folders_are_never_entered() {
    let scratch = Scratch::new("s19_35_links_never_entered");
    let root = scratch.join("cache");
    let outside = scratch.join("outside");
    let links = root.join("ollama-links");
    write(&root.join("a"), 3);
    write(&root.join("sub").join("deeper").join("b"), 5);
    write(&outside.join("big"), 1000);
    write(&links.join("hard-link-stand-in"), 1000);
    link_folder(&outside, &root.join("junction"));
    let walked = walk(&root, false, &links, later());
    assert_eq!((walked.size, walked.entries, walked.whole), (8, 3, true));
    // Past its deadline a walk stops and says so.
    let walked = walk(&root, false, &links, Instant::now());
    assert!(!walked.whole);
    assert!(walked.size < 8);
}

#[test]
fn s19_33_matplotlib_entries_only_count_in_the_walk() {
    let scratch = Scratch::new("s19_33_matplotlib_walk");
    let root = scratch.join("mpl");
    write(&root.join("fontlist-v390.json"), 4);
    write(&root.join("tex.cache").join("x"), 2);
    write(&root.join("ttfcache"), 1);
    write(&root.join("matplotlibrc"), 100);
    write(&root.join("stylelib").join("y"), 50);
    let links = scratch.join("no-links");
    let walked = walk(&root, true, &links, later());
    assert_eq!((walked.size, walked.entries), (7, 3));
    let walked = walk(&root, false, &links, later());
    assert_eq!((walked.size, walked.entries), (157, 5));
}

#[test]
fn s19_37_entries_directly_in_a_folder_links_left_out() {
    let scratch = Scratch::new("s19_37_entries");
    let root = scratch.join("hub");
    let links = scratch.join("no-links");
    write(&root.join("models--a--b").join("blobs").join("x"), 10);
    write(&root.join("models--a--b").join("refs").join("main"), 2);
    write(&root.join("version.txt"), 1);
    write(&scratch.join("elsewhere").join("big"), 1000);
    link_folder(&scratch.join("elsewhere"), &root.join("linked"));
    let (mut found, whole) = entries(&root, &links, later());
    found.sort();
    assert!(whole);
    assert_eq!(
        found,
        [
            ("models--a--b".to_owned(), root.join("models--a--b"), 12),
            ("version.txt".to_owned(), root.join("version.txt"), 1),
        ]
    );
}

#[test]
fn s19_35_s19_37_the_time_limit_is_checked_at_every_entry() {
    let scratch = Scratch::new("s19_35_time_limit_every_entry");
    let root = scratch.join("cache");
    for name in ["a", "b", "c", "d"] {
        write(&root.join(name), 5);
    }
    let links = scratch.join("no-links");
    let walked = walk(&root, false, &links, Instant::now());
    assert_eq!((walked.size, walked.whole), (0, false));
    let (found, whole) = entries(&root, &links, Instant::now());
    assert!(found.is_empty(), "{found:?}");
    assert!(!whole);
}

#[test]
fn s19_35_a_walk_goes_at_most_64_folders_down() {
    let scratch = Scratch::new("s19_35_64_folders_down");
    let root = scratch.join("c");
    let mut deep = root.clone();
    for depth in 1..=66 {
        deep.push("d");
        // One byte in the folder 64 down and the folder 65 down; only the
        // first is counted.
        if depth == 64 {
            write(&deep.join("counted"), 1);
        }
        if depth == 65 {
            write(&deep.join("too-deep"), 100);
        }
    }
    fs::create_dir_all(&deep).unwrap();
    let walked = walk(&root, false, &scratch.join("no-links"), later());
    assert_eq!((walked.size, walked.entries), (1, 1));
}
