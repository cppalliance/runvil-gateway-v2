use super::Override;
use super::put;
use crate::llama::options::LoadOptions;
use crate::llama::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::time::Duration;
use std::time::SystemTime;
/// Load options `--a 1 --b 2` with `template` to be written at `at`.
fn options(template: Option<Override>) -> LoadOptions {
    LoadOptions {
        args: ["--a", "1", "--b", "2"].map(OsString::from).to_vec(),
        template,
        ..LoadOptions::default()
    }
}

fn texts(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn s11_18_the_template_is_written_and_passed_in_its_place() {
    let scratch = Scratch::new("template-file-written");
    let path = scratch
        .join("chat-templates")
        .join("override-m-62c66a7a.jinja");
    let given = options(Some(Override {
        path: path.clone(),
        text: "{{ messages }}".to_owned(),
        at: 2,
    }));
    let (args, file) = put("m", &given);
    let shown = path.display().to_string();
    assert_eq!(
        texts(&args),
        [
            "--a",
            "1",
            "--chat-template-file",
            shown.as_str(),
            "--b",
            "2"
        ]
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "{{ messages }}");
    // Deleted once, by its remover; a second removal does nothing.
    file.remove();
    assert!(!path.exists());
    file.remove();
    // Let go of without a removal: deleted too.
    let (_, file) = put("m", &given);
    assert!(path.exists());
    drop(file);
    assert!(!path.exists());
}

#[test]
fn s11_18_the_file_is_rewritten_only_when_its_text_changed() {
    let scratch = Scratch::new("template-file-unchanged");
    let path = scratch.join("override-m-62c66a7a.jinja");
    fs::write(&path, "{{ same }}").unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let template = |text: &str| {
        options(Some(Override {
            path: path.clone(),
            text: text.to_owned(),
            at: 4,
        }))
    };
    let (args, file) = put("m", &template("{{ same }}"));
    assert_eq!(texts(&args)[4], "--chat-template-file");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old);
    std::mem::forget(file);
    let (_, file) = put("m", &template("{{ other }}"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{{ other }}");
    assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), old);
    drop(file);
}

#[test]
fn s11_18_a_file_that_cannot_be_written_leaves_the_models_own_template() {
    let scratch = Scratch::new("template-file-unwritten");
    // A file where its folder belongs.
    let blocked = scratch.join("chat-templates");
    fs::write(&blocked, b"not a folder").unwrap();
    let given = options(Some(Override {
        path: blocked.join("override-m-62c66a7a.jinja"),
        text: "{{ messages }}".to_owned(),
        at: 2,
    }));
    let (args, file) = put("m", &given);
    assert_eq!(texts(&args), ["--a", "1", "--b", "2"]);
    drop(file);
    assert_eq!(fs::read(&blocked).unwrap(), b"not a folder");
}

#[test]
fn s11_18_no_template_writes_nothing() {
    let (args, file) = put("m", &options(None));
    assert_eq!(texts(&args), ["--a", "1", "--b", "2"]);
    file.remove();
}

#[test]
#[cfg(windows)]
fn s11_18_a_stopped_model_servers_template_file_is_deleted() {
    use std::process::{Command, Stdio};

    use super::Server;

    let scratch = Scratch::new("stop-template");
    let path = scratch.join("override-m-62c66a7a.jinja");
    let (_, file) = put(
        "m",
        &options(Some(Override {
            path: path.clone(),
            text: "{{ messages }}".to_owned(),
            at: 0,
        })),
    );
    let child = Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server::for_tests_with("m", child, file);
    assert!(path.exists());
    server.stop();
    assert!(!path.exists());
}

/// A start of `m` writing `path`.
fn start(path: &std::path::Path) -> super::TemplateFile {
    put(
        "m",
        &options(Some(Override {
            path: path.to_owned(),
            text: "{{ messages }}".to_owned(),
            at: 0,
        })),
    )
    .1
}

#[test]
fn s11_19_an_old_servers_delete_after_a_new_start_keeps_the_file() {
    let scratch = Scratch::new("template-owner-late-delete");
    let path = scratch.join("override-m-62c66a7a.jinja");
    let old = start(&path);
    // The new start's write is skipped (same text); then the old stop deletes.
    let new = start(&path);
    old.remove();
    assert!(path.exists(), "the new start's file was deleted");
    new.remove();
    assert!(!path.exists());
}

#[test]
fn s11_19_a_new_start_after_the_old_delete_writes_the_file_again() {
    let scratch = Scratch::new("template-owner-early-delete");
    let path = scratch.join("override-m-62c66a7a.jinja");
    let old = start(&path);
    old.remove();
    assert!(!path.exists());
    let new = start(&path);
    assert!(path.exists());
    drop(old);
    assert!(path.exists(), "a second removal deleted the new file");
    drop(new);
    assert!(!path.exists());
}

#[test]
#[cfg(windows)]
fn s11_19_a_failed_write_leaves_the_files_owner_in_place() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new("template-owner-failed-write");
    let path = scratch.join("override-m-62c66a7a.jinja");
    let a = start(&path);
    // A handle sharing nothing makes the next start's write fail.
    let held = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let (args, b) = put(
        "m",
        &options(Some(Override {
            path: path.clone(),
            text: "{{ other }}".to_owned(),
            at: 0,
        })),
    );
    assert_eq!(texts(&args), ["--a", "1", "--b", "2"], "the write worked");
    drop(held);
    drop(b);
    a.remove();
    assert!(!path.exists(), "A's file was left behind");
}
