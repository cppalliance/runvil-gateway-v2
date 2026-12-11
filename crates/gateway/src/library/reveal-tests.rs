use super::Asked;
use super::Blocked;
use super::Command;
use super::Opener;
use super::Part;
use super::System;
use super::by_file;
use super::command;
use super::place_of;
use crate::library::Library;
use crate::library::disk::Sources;
use crate::library::found::tests::download;
use crate::library::routes::RevealRequest;
use crate::library::routes::asked;
use crate::library::routes::reveal_refused as refused;
use crate::library::scan;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use axum::http::StatusCode;
use std::fs;
use std::path::Path;
use std::sync::Arc;
fn entry(name: &str, source: &Path) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_string_lossy().into_owned(),
        ..LocalModel::default()
    }
}

fn plain(text: &str) -> Part {
    Part::Plain(text.into())
}

/// Explorer, by its full path in the folder Windows names (as the
/// `SystemRoot` variable also says on this computer).
#[cfg(windows)]
fn explorer() -> std::path::PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap();
    Path::new(&root).join("explorer.exe")
}

#[cfg(windows)]
#[test]
fn s19_32_windows_command_for_file_folder_and_quote_in_name() {
    let file = Path::new(r"C:\models\My Model-Q4_K_M.gguf");
    let built = command(System::Windows, file, false).unwrap();
    // Started by its full path, never looked for (review fix 1).
    assert!(built.program.is_absolute(), "{}", built.program.display());
    assert_eq!(
        built.program.to_string_lossy().to_lowercase(),
        explorer().to_string_lossy().to_lowercase()
    );
    assert_eq!(
        built.parts,
        vec![Part::Raw(
            r#"/select,"C:\models\My Model-Q4_K_M.gguf""#.to_owned()
        )]
    );
    // A folder is always quoted, so a comma cannot split it (review fix 5).
    for folder in [r"C:\models\acme\Tiny GGUF", r"C:\models\a,b", r"C:\m"] {
        let built = command(System::Windows, Path::new(folder), true).unwrap();
        assert_eq!(built.parts, vec![Part::Raw(format!("\"{folder}\""))]);
    }
    // A `"` in the name: the folder above is opened instead.
    let quoted = Path::new("/models/odd\"name.gguf");
    let built = command(System::Windows, quoted, false).unwrap();
    assert_eq!(built.parts, vec![Part::Raw("\"/models\"".to_owned())]);
    assert_eq!(
        command(System::Windows, file, false).unwrap().line(),
        format!(
            "{}\t/select,\"C:\\models\\My Model-Q4_K_M.gguf\"",
            built.program.display()
        )
    );
}

#[tokio::test]
async fn s19_31_nothing_is_opened_once_the_time_is_up() {
    let scratch = Scratch::new("reveal-time-up");
    let models = scratch.join("models");
    download(
        &models,
        ("acme", "Tiny-GGUF", "Q4_K_M"),
        &[("Tiny-Q4_K_M.gguf", b"tiny")],
        None,
        true,
    );
    let record = scratch.join("state").join("test-revealed.txt");
    let library = Library::new(models.clone(), Vec::new(), Models::new(Vec::new(), 0))
        .unwrap()
        .with_wait(std::time::Duration::ZERO)
        .with_opener(Opener::Record(record.clone()));
    let blocked = Arc::new(library)
        .reveal(Asked::Repo("acme/Tiny-GGUF".to_owned()))
        .await
        .unwrap_err();
    assert!(matches!(blocked, Blocked::Task(_)), "{blocked:?}");
    // The disk work may still be running: it must not open anything late.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!record.exists());
}

#[test]
fn s19_32_macos_and_other_commands() {
    let file = Path::new("/m/acme/Tiny.gguf");
    let folder = Path::new("/m/acme");
    assert_eq!(
        command(System::MacOs, file, false).unwrap(),
        Command {
            program: "open".into(),
            parts: vec![plain("-R"), plain("/m/acme/Tiny.gguf")],
        }
    );
    assert_eq!(
        command(System::MacOs, folder, true).unwrap(),
        Command {
            program: "open".into(),
            parts: vec![plain("/m/acme")],
        }
    );
    assert_eq!(
        command(System::Other, file, false).unwrap(),
        Command {
            program: "xdg-open".into(),
            parts: vec![plain("/m/acme")],
        }
    );
    assert_eq!(
        command(System::Other, folder, true).unwrap(),
        Command {
            program: "xdg-open".into(),
            parts: vec![plain("/m/acme")],
        }
    );
}

#[tokio::test]
async fn s19_31_cannot_start_gives_500_reveal_error() {
    let scratch = Scratch::new("reveal-cannot-start");
    let models = scratch.join("models");
    download(
        &models,
        ("acme", "Tiny-GGUF", "Q4_K_M"),
        &[("Tiny-Q4_K_M.gguf", b"tiny")],
        None,
        true,
    );
    let library = Library::new(models.clone(), Vec::new(), Models::new(Vec::new(), 0))
        .unwrap()
        .with_opener(Opener::Fails);
    let blocked = Arc::new(library)
        .reveal(Asked::Repo("acme/Tiny-GGUF".to_owned()))
        .await
        .unwrap_err();
    assert!(matches!(blocked, Blocked::CannotOpen(_)), "{blocked:?}");
    let error = refused(blocked, ("reveal_path_not_found", "x"));
    assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(error.code(), "reveal_error");
    let body = axum::body::to_bytes(error.into_response().into_body(), 4096)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["error"]["message"], "Failed to open file manager");
}

#[tokio::test]
async fn s19_31_s19_32_a_test_build_records_the_command_and_opens_nothing() {
    let scratch = Scratch::new("reveal-records");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q4_K_M"),
        &[("Tiny-Q4_K_M.gguf", b"tiny")],
        None,
        true,
    );
    let record = scratch.join("state").join("test-revealed.txt");
    let library = Library::new(models.clone(), Vec::new(), Models::new(Vec::new(), 0))
        .unwrap()
        .with_opener(Opener::Record(record.clone()));
    let opened = Arc::new(library)
        .reveal(Asked::Repo("acme/Tiny-GGUF:Q4_K_M".to_owned()))
        .await
        .unwrap();
    assert_eq!(opened, repo_dir.join("Tiny-Q4_K_M.gguf"));
    let line = command(System::this(), &opened, false).unwrap().line();
    assert_eq!(fs::read_to_string(&record).unwrap(), format!("{line}\n"));
}

#[test]
fn s19_31_checks_in_order() {
    let scratch = Scratch::new("reveal-checks");
    let models = scratch.join("models");
    fs::create_dir_all(&models).unwrap();
    let shared = scratch.join("mine").join("Shared.gguf");
    let own = scratch.join("mine").join("Own.gguf");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&shared, b"shared").unwrap();
    fs::write(&own, b"own").unwrap();
    let local = vec![
        entry("one", &shared),
        entry("two", &shared),
        entry("own", &own),
    ];
    let known = scan(&models, &Sources::default(), &local);
    // Blank.
    assert_eq!(by_file(&known, "  ", None), Err(Blocked::NoPathOrModel));
    // Another computer or a device, from the text alone.
    for path in [
        r"\\server\share\m.gguf",
        "//server/share/m.gguf",
        r"\??\C:\m.gguf",
    ] {
        if cfg!(windows) {
            assert_eq!(by_file(&known, path, None), Err(Blocked::Network), "{path}");
        }
    }
    // Another app's private folder, from the text (never made).
    let private = scratch.join(".unsloth").join("m.gguf");
    assert!(matches!(
        by_file(&known, &private.to_string_lossy(), None),
        Err(Blocked::Private(_))
    ));
    assert!(!scratch.join(".unsloth").exists());
    // Several models share the file, unless one is named.
    let shared_text = shared.to_string_lossy().into_owned();
    assert_eq!(by_file(&known, &shared_text, None), Err(Blocked::Several));
    assert_eq!(
        by_file(&known, &shared_text, Some("two")),
        Ok(shared.clone())
    );
    // Letter case ignored on Windows.
    let own_text = own.to_string_lossy().into_owned();
    let cased = if cfg!(windows) {
        own_text.to_uppercase()
    } else {
        own_text.clone()
    };
    assert_eq!(by_file(&known, &cased, None), Ok(own.clone()));
    // None.
    let other = scratch.join("mine").join("Other.gguf");
    fs::write(&other, b"other").unwrap();
    assert_eq!(
        by_file(&known, &other.to_string_lossy(), None),
        Err(Blocked::NotFound)
    );
    assert_eq!(
        by_file(&known, &own_text, Some("one")),
        Err(Blocked::NotFound)
    );
    // Gone.
    fs::remove_file(&own).unwrap();
    assert_eq!(by_file(&known, &own_text, None), Err(Blocked::NotFound));
}

#[test]
fn s19_29_places_of_a_repo_and_a_version() {
    let scratch = Scratch::new("reveal-places");
    let models = scratch.join("models");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q4_K_M"),
        &[("Tiny-Q4_K_M.gguf", b"tiny")],
        None,
        true,
    );
    let place = place_of(&models, None, "acme/Tiny-GGUF", None).unwrap();
    assert_eq!((place.path, place.folder), (repo_dir.clone(), true));
    let place = place_of(&models, None, "acme/Tiny-GGUF", Some("Q4_K_M")).unwrap();
    assert_eq!(
        (place.path, place.folder),
        (repo_dir.join("Tiny-Q4_K_M.gguf"), false)
    );
    assert_eq!(
        place_of(&models, None, "acme/Tiny-GGUF", Some("Q8_0")),
        Err(Blocked::NoVersion(
            "acme/Tiny-GGUF".to_owned(),
            "Q8_0".to_owned()
        ))
    );
    assert_eq!(
        place_of(&models, None, "acme/Missing", None),
        Err(Blocked::NoRepo)
    );
}

#[test]
fn s19_31_bodies_and_e2_2_the_documented_example() {
    let example = include_str!("examples/reveal_model-request.json");
    let typed: RevealRequest = serde_json::from_str(example).unwrap();
    let read = asked(example.as_bytes()).unwrap();
    assert_eq!(typed.path, None);
    assert_eq!(read, Asked::Repo(typed.model.unwrap()));
    assert_eq!(
        asked(br#"{"path": "C:\\m.gguf", "model": "m"}"#).unwrap(),
        Asked::File(r"C:\m.gguf".to_owned(), Some("m".to_owned()))
    );
    for body in [&b"nope"[..], b"[]", b"{}", br#"{"path": 1}"#] {
        let error = asked(body).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.code(), "malformed_request");
    }
}
