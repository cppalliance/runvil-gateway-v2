use super::Judged;
use super::MESSAGE_START;
use super::System;
use super::check;
use super::judge;
use super::lexical;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Place;
use crate::startup::places::Placed;
use crate::startup::places::Places;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
/// A folder for one test, inside the computer's temporary folder, named
/// from the test, the process id and a counter (R-40); removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("rgw-unit-{test}-{}-{count}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        // While a test is already failing, a second panic would abort and
        // hide the real failure: then the removal is only best effort.
        if std::thread::panicking() {
            return;
        }
        removed.unwrap();
        assert!(!self.0.exists(), "{} was not removed", self.0.display());
    }
}

/// A stand-in computer: its temporary folder and real home are both inside
/// the scratch folder, so no test looks at the real ones.
fn system(scratch: &Scratch) -> System {
    System {
        temp_dir: scratch.dir("tmp"),
        real_home: Some(scratch.dir("real-home")),
        cwd: scratch.0.clone(),
    }
}

fn places_with_home(home: &Path) -> Vec<Place> {
    let home = home.as_os_str().to_owned();
    Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone()))
        .unwrap()
        .all()
}

fn place(path: PathBuf) -> Vec<Place> {
    vec![Place {
        name: "test place",
        path,
    }]
}

fn refusal_text(places: &[Place], system: &System) -> String {
    check(places, system).unwrap_err().to_string()
}

#[test]
#[expect(
    clippy::assertions_on_constants,
    reason = "the point is that this build has debug assertions, so the safeguard"
)]
fn safeguard_is_on_in_test_builds() {
    assert!(cfg!(debug_assertions));
    assert_eq!(MESSAGE_START, "test safeguard");
}

#[test]
fn places_inside_the_temporary_folder_pass() {
    let scratch = Scratch::new("inside");
    let system = system(&scratch);
    let home = system.temp_dir.join("home");
    check(&places_with_home(&home), &system).unwrap();
}

#[test]
fn r41_3_a_scan_folder_outside_the_temporary_folder_is_refused() {
    let scratch = Scratch::new("scan");
    let system = system(&scratch);
    let home = system.temp_dir.join("home").into_os_string();
    let outside = scratch.0.join("elsewhere-scan");
    let inside = system.temp_dir.join("scan");
    let places = Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone()))
        .unwrap()
        .with_folders(&Placed {
            scan_dirs: vec![inside, outside.clone()],
            ..Placed::default()
        })
        .all();
    let text = refusal_text(&places, &system);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("the scan folder"), "{text}");
    assert!(text.contains(&outside.display().to_string()), "{text}");
}

#[test]
fn every_line_starts_with_test_safeguard_and_names_the_place() {
    let scratch = Scratch::new("outside");
    let system = system(&scratch);
    let outside = scratch.0.join("elsewhere");
    let text = refusal_text(&places_with_home(&outside), &system);
    // The program's 23 places, other apps' 6 (R-41.3) and, on Linux and
    // macOS, Ollama's two system folders (S-19.11).
    // (secret.key and the saved keys file are two of them, S-2.13; the
    // staged settings and saved keys files two more, S-2.7, with the record
    // of the file they were made from; the saved keys kept while applying
    // one more, S-2.9; the change log one more, E-1.19; the named API keys
    // file one more, S-3.16; the cloudflared folder one more, S-3.21; the
    // speech runtime folder one more, S-23.4.)
    let system_ollama = if cfg!(windows) { 0 } else { 2 };
    assert_eq!(text.lines().count(), 29 + system_ollama, "{text}");
    for line in text.lines() {
        assert!(line.starts_with("test safeguard: "), "{line}");
        assert!(line.contains(&outside.display().to_string()), "{line}");
    }
}

#[test]
fn the_real_runvil_is_named_as_such() {
    let scratch = Scratch::new("real-runvil");
    let system = system(&scratch);
    let real_home = system.real_home.clone().unwrap();
    let text = refusal_text(&places_with_home(&real_home), &system);
    assert!(text.contains("the settings file"), "{text}");
    assert!(text.contains("is in the real ~/.runvil"), "{text}");
    assert!(text.contains("is in the real Hugging Face cache"), "{text}");
}

#[test]
fn the_real_hugging_face_cache_is_named_as_such() {
    let scratch = Scratch::new("real-hf");
    let system = system(&scratch);
    let real_hf = system
        .real_home
        .clone()
        .unwrap()
        .join(".cache")
        .join("huggingface");
    let text = refusal_text(&place(real_hf.join("hub")), &system);
    assert!(text.contains("the real Hugging Face cache"), "{text}");
}

#[test]
fn the_temporary_folder_itself_is_not_inside_it() {
    let scratch = Scratch::new("temp-itself");
    let system = system(&scratch);
    let text = refusal_text(&place(system.temp_dir.clone()), &system);
    assert!(
        text.contains("is not inside the temporary folder"),
        "{text}"
    );
}

#[test]
fn dot_dot_cannot_climb_out() {
    let scratch = Scratch::new("dot-dot");
    let system = system(&scratch);
    let climbing = system.temp_dir.join("home").join("..").join("..").join("x");
    let text = refusal_text(&place(climbing), &system);
    assert!(
        text.contains("is not inside the temporary folder"),
        "{text}"
    );
    let staying = system.temp_dir.join("a").join(".").join("..").join("b");
    check(&place(staying), &system).unwrap();
}

#[test]
fn relative_places_are_judged_from_the_working_folder() {
    let scratch = Scratch::new("relative");
    let mut system = system(&scratch);
    system.cwd.clone_from(&system.temp_dir);
    check(&place(PathBuf::from("home")), &system).unwrap();
    let text = refusal_text(&place(PathBuf::from("..").join("home")), &system);
    assert!(text.contains("is not inside"), "{text}");
}

#[test]
fn a_temporary_folder_holding_the_real_home_refuses_everything() {
    let scratch = Scratch::new("temp-holds-home");
    let mut system = system(&scratch);
    system.temp_dir.clone_from(&scratch.0);
    let text = refusal_text(&place(scratch.0.join("tmp").join("x")), &system);
    assert!(text.contains("holds the real home folder"), "{text}");
}

#[test]
fn a_temporary_folder_in_the_real_runvil_is_refused() {
    let scratch = Scratch::new("temp-in-runvil");
    let mut system = system(&scratch);
    system.temp_dir = system
        .real_home
        .clone()
        .unwrap()
        .join(".runvil")
        .join("tmp");
    let text = refusal_text(&place(system.temp_dir.join("x")), &system);
    assert!(text.contains("is in the real ~/.runvil"), "{text}");
}

#[test]
fn lexical_works_out_dots_and_long_prefixes() {
    let cwd = Path::new(if cfg!(windows) { r"C:\work" } else { "/work" });
    let folded = lexical(Path::new("a/./b/../c"), cwd).unwrap();
    assert_eq!(folded, cwd.join("a").join("c"));
    if cfg!(windows) {
        assert_eq!(
            lexical(Path::new(r"\\?\D:\x\..\y"), cwd).unwrap(),
            PathBuf::from(r"D:\y")
        );
        assert_eq!(
            lexical(Path::new(r"\\?\UNC\host\share\x"), cwd).unwrap(),
            PathBuf::from(r"\\host\share\x")
        );
    }
}

#[cfg(windows)]
#[test]
fn long_prefix_and_letter_case_are_the_same_place() {
    let scratch = Scratch::new("long-and-case");
    let system = system(&scratch);
    let temp = system.temp_dir.display().to_string();
    let long = PathBuf::from(format!(r"\\?\{temp}\home"));
    check(&place(long), &system).unwrap();
    let upper = PathBuf::from(format!(r"{}\HOME", temp.to_uppercase()));
    check(&place(upper), &system).unwrap();
    let real_runvil = system.real_home.clone().unwrap().join(".runvil");
    let shouting = PathBuf::from(format!(r"\\?\{}", real_runvil.display()).to_uppercase());
    let text = refusal_text(&place(shouting), &system);
    assert!(text.contains("the real ~/.runvil"), "{text}");
}

#[test]
fn guarded_places_stop_the_walk() {
    let scratch = Scratch::new("guard-stop");
    let Judged::At(guard) = judge(&scratch.dir("guarded"), &scratch.0, &[]) else {
        panic!("the guarded folder cannot be judged");
    };
    let inside = scratch.0.join("guarded").join("deeper");
    assert_eq!(
        judge(&inside, &scratch.0, std::slice::from_ref(&guard)),
        Judged::Guarded(0)
    );
}

/// Makes `link` lead to the folder `target`: a symbolic link where allowed,
/// otherwise (Windows without the privilege) a junction.
fn link_folder(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_err() {
            let status = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[test]
fn links_are_judged_where_they_lead() {
    let scratch = Scratch::new("links");
    let system = system(&scratch);
    let outside = scratch.dir("outside");
    let link = system.temp_dir.join("link");
    link_folder(&outside, &link);
    let text = refusal_text(&place(link.join("home")), &system);
    assert!(
        text.contains("is not inside the temporary folder"),
        "{text}"
    );

    let real_runvil = system.real_home.clone().unwrap().join(".runvil");
    let to_runvil = system.temp_dir.join("to-runvil");
    fs::create_dir(&real_runvil).unwrap();
    link_folder(&real_runvil, &to_runvil);
    let text = refusal_text(&place(to_runvil.join("run")), &system);
    assert!(text.contains("the real ~/.runvil"), "{text}");

    let inside = system.temp_dir.join("inside");
    fs::create_dir(&inside).unwrap();
    let back_in = system.temp_dir.join("back-in");
    link_folder(&inside, &back_in);
    check(&place(back_in.join("home")), &system).unwrap();
}

#[test]
fn places_written_outside_are_refused_from_their_text_alone() {
    // A link outside the temporary folder that leads into it is still
    // refused: a place written outside is never looked at on disk.
    let scratch = Scratch::new("text-alone");
    let system = system(&scratch);
    let inside = system.temp_dir.join("inside");
    fs::create_dir(&inside).unwrap();
    let outside_link = scratch.0.join("outside-link");
    link_folder(&inside, &outside_link);
    let text = refusal_text(&place(outside_link.join("home")), &system);
    assert!(
        text.contains("is not inside the temporary folder"),
        "{text}"
    );
}

#[test]
fn an_unknown_real_home_is_refused() {
    let scratch = Scratch::new("unknown-home");
    let mut system = system(&scratch);
    system.real_home = None;
    let inside = place(system.temp_dir.join("home"));
    let text = refusal_text(&inside, &system);
    assert!(text.starts_with("test safeguard: "), "{text}");
    assert!(
        text.contains("cannot work out the real home folder"),
        "{text}"
    );
}

#[cfg(windows)]
#[test]
fn an_unjudgeable_real_home_is_refused() {
    let scratch = Scratch::new("unjudgeable-home");
    let mut system = system(&scratch);
    system.real_home = Some(PathBuf::from("D:relative"));
    let text = refusal_text(&place(system.temp_dir.join("home")), &system);
    assert!(
        text.contains("cannot work out the real home folder"),
        "{text}"
    );
}

/// The 8.3 short form of an existing path, as Windows reports it.
#[cfg(windows)]
fn short_form(path: &Path) -> PathBuf {
    use std::os::windows::process::CommandExt;
    let output = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/C for %I in (\"{}\") do @echo %~sI",
            path.display()
        ))
        .output()
        .unwrap();
    assert!(output.status.success());
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}

/// The long form of an existing path.
#[cfg(windows)]
fn long_form(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    let text = real.display().to_string();
    PathBuf::from(text.strip_prefix(r"\?\").unwrap_or(&text))
}

#[cfg(windows)]
#[test]
fn the_real_runvil_in_short_form_is_named_as_such() {
    let scratch = Scratch::new("short-runvil");
    let mut system = system(&scratch);
    let real_home = system.real_home.clone().unwrap();
    let short = short_form(&real_home);
    let long = long_form(&real_home);
    assert_ne!(short, long, "8.3 names are off for this folder");
    system.real_home = Some(long);
    let text = refusal_text(&place(short.join(".runvil").join("run")), &system);
    assert!(text.contains("is in the real ~/.runvil"), "{text}");
    let text = refusal_text(&place(short.join(".cache").join("huggingface")), &system);
    assert!(text.contains("is in the real Hugging Face cache"), "{text}");
}

#[test]
fn a_failing_test_keeps_its_own_panic_message() {
    let result = std::panic::catch_unwind(|| {
        let scratch = Scratch::new("panicking");
        fs::remove_dir_all(&scratch.0).unwrap();
        panic!("the real failure");
    });
    let payload = result.unwrap_err();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the real failure"));
}

#[cfg(windows)]
#[test]
fn r41_3_s2_18_a_place_on_another_computer_s_drive_is_never_looked_at() {
    use gateway_platform::test_support::FakeDrives;
    // The real home written in its 8.3 form would be looked at on disk to
    // name it; put on another computer's drive by the stand-in table, it is
    // not looked at (Windows would contact that computer), and the place is
    // refused from its text alone.
    let scratch = Scratch::new("remote-place");
    let mut system = system(&scratch);
    let real_home = system.real_home.clone().unwrap();
    let short = short_form(&real_home);
    let long = long_form(&real_home);
    assert_ne!(short, long, "8.3 names are off for this folder");
    system.real_home = Some(long);
    let mut fake = FakeDrives::here();
    fake.push_remote_folder(&short);
    let _stand_in = fake.install();
    let text = refusal_text(&place(short.join(".runvil").join("run")), &system);
    assert!(
        text.contains("is not inside the temporary folder"),
        "{text}"
    );
    assert!(!text.contains("real ~/.runvil"), "{text}");
}
