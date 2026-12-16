//! Part 22h: suggested folders, `GET /admin/folders/suggested` (S-19.20),
//! and the folder browser, `GET /admin/folders` (S-19.21 to S-19.23), seen
//! from outside. Every folder browsed is inside the test's own folder;
//! network paths are only ever sent as text, which the Gateway refuses
//! before any file call, and the private folder named is never made.
//! No test lists drive roots: test builds list
//! none, and drive roots are tested inside the Gateway's code with a
//! made-up table of drives (the owner's answer).
//! The LM Studio and Ollama folders are stand-ins, checked untouched.

use std::fs;
use std::path::Path;

use gateway_conformance::discovery::{Discovery, start_live};
use gateway_conformance::http::{RawResponse, request};
use gateway_conformance::{GatewayCommand, TestHome};
use gateway_fakes::apps::{Ollama, Untouched};
use serde_json::{Value, json};

/// `path` as the disk names it, as text.
fn real(path: &Path) -> String {
    let real = fs::canonicalize(path).unwrap();
    let text = real.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `value` written for a query string.
fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// `GET /admin/folders?<query>` with the key.
fn folders(found: &Discovery, query: &str) -> RawResponse {
    let path = format!("/admin/folders?{query}");
    request(found.port, "GET", &path, &[&found.bearer()]).unwrap()
}

/// `GET /admin/folders?path=<path>` with the key.
fn browse(found: &Discovery, path: &str) -> RawResponse {
    folders(found, &format!("path={}", encoded(path)))
}

fn error(answer: &RawResponse) -> Value {
    answer.json().unwrap()["error"].clone()
}

fn names(listing: &Value) -> Vec<(String, bool, bool)> {
    listing["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().unwrap().to_owned(),
                entry["has_models"].as_bool().unwrap(),
                entry["hidden"].as_bool().unwrap(),
            )
        })
        .collect()
}

#[test]
fn s19_21_browse_the_temp_home() {
    let home = TestHome::new("s19_21_browse_the_temp_home").unwrap();
    let h = home.home();
    fs::create_dir_all(h.join("AI").join("models--a--b")).unwrap();
    fs::create_dir_all(h.join("Plain")).unwrap();
    fs::create_dir_all(h.join(".secret-stuff")).unwrap();
    fs::write(h.join("loose.gguf"), b"x").unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let answer = folders(&found, "");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let listing = answer.json().unwrap();
    assert_eq!(listing["current"], real(&h));
    // The temporary folder above the home folder is not an allowed place.
    assert_eq!(listing["parent"], Value::Null);
    assert_eq!(listing["suggestions"][0], real(&h));
    assert_eq!(listing["truncated"], false);
    assert_eq!(listing["model_files_here"], json!(["loose.gguf"]));
    let shown = names(&listing);
    assert_eq!(shown[0], ("AI".to_owned(), true, false));
    assert!(shown.contains(&("Plain".to_owned(), false, false)));
    assert!(shown.iter().all(|(_, _, hidden)| !hidden), "{shown:?}");
    // With hidden folders: they come last among folders without models.
    let all = folders(&found, "show_hidden=TRUE").json().unwrap();
    assert!(names(&all).contains(&(".secret-stuff".to_owned(), false, true)));
    for asked in ["~/AI".to_owned(), text(&h.join("AI")), real(&h.join("AI"))] {
        let answer = browse(&found, &asked);
        assert_eq!(answer.status, 200, "{asked}: {}", answer.text());
        let listing = answer.json().unwrap();
        assert_eq!(listing["current"], real(&h.join("AI")), "{asked}");
        assert_eq!(listing["parent"], real(&h), "{asked}");
        assert_eq!(names(&listing), [("models--a--b".to_owned(), true, false)]);
    }
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_22_outside_allowed_places_is_403() {
    let home = TestHome::new("s19_22_outside_allowed_places_is_403").unwrap();
    let h = home.home();
    let outside = home.root().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&h).unwrap();
    fs::write(h.join("loose.gguf"), b"x").unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let network = "A network or device path can't be browsed: only folders on this computer's drives may be (Windows would contact the computer it names).";
    let allowlist = "Path is not in the browseable allowlist. Add it as a scan folder first, or pick a folder under your home folder.";
    // Named as text only, never made.
    let private = h.join(".unsloth").join("models");
    let missing = h.join("missing");
    let mut cases = vec![
        (
            text(&outside),
            403,
            "folder_not_browsable",
            allowlist.to_owned(),
        ),
        (
            text(&outside.join("missing")),
            403,
            "folder_not_browsable",
            allowlist.to_owned(),
        ),
        (
            text(&missing),
            404,
            "folder_not_found",
            format!("Path does not exist: {}", text(&missing)),
        ),
        (
            text(&h.join("loose.gguf")),
            400,
            "invalid_folder",
            format!("Not a directory: {}", text(&h.join("loose.gguf"))),
        ),
        (
            text(&private),
            403,
            "folder_not_browsable",
            format!(
                "path ({}) is inside another app's private folder, which the Gateway never reads or writes.",
                text(&private)
            ),
        ),
    ];
    if cfg!(windows) {
        // Refused from the text, before any file call: nothing is contacted.
        for asked in [r"\\server\share", "//server/share", r"\??\UNC\server\share"] {
            cases.push((
                asked.to_owned(),
                403,
                "folder_not_browsable",
                network.to_owned(),
            ));
        }
    }
    for (asked, status, code, message) in cases {
        let answer = browse(&found, &asked);
        assert_eq!(answer.status, status, "{asked}: {}", answer.text());
        assert_eq!(error(&answer)["code"], code, "{asked}");
        assert_eq!(error(&answer)["message"], message, "{asked}");
    }
    let bad = folders(&found, "show_hidden=maybe");
    assert_eq!(bad.status, 400);
    assert_eq!(error(&bad)["code"], "malformed_request");
    assert!(!h.join(".unsloth").exists());
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_20_suggests_the_fake_lm_studio_and_ollama_folders() {
    let home = TestHome::new("s19_20_suggests_the_fake_lm_studio_and_ollama").unwrap();
    let h = home.home();
    let lm_studio = h.join(".lmstudio").join("models");
    let model = lm_studio.join("pub").join("tiny");
    fs::create_dir_all(&model).unwrap();
    fs::write(model.join("Tiny-Q4_K_M.gguf"), b"tiny").unwrap();
    // A folder holding no model is not suggested.
    let older = h.join(".cache").join("lm-studio").join("models");
    fs::create_dir_all(&older).unwrap();
    fs::write(older.join("notes.txt"), b"notes").unwrap();
    let ollama = Ollama::new(&home.root().join("ollama")).unwrap();
    ollama
        .pull(
            "registry.ollama.ai/library/tiny/latest",
            b"tiny model",
            None,
            "Q4_K_M",
        )
        .unwrap();
    let roots = [
        h.join(".lmstudio"),
        h.join(".cache").join("lm-studio"),
        ollama.root().to_path_buf(),
    ];
    let before: Vec<Untouched> = roots
        .iter()
        .map(|root| Untouched::record(root).unwrap())
        .collect();
    let command = GatewayCommand::new(&home).env("OLLAMA_MODELS", ollama.root());
    let (gateway, found) = start_live(&home, command).unwrap();
    let answer = request(
        found.port,
        "GET",
        "/admin/folders/suggested",
        &[&found.bearer()],
    )
    .unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.json().unwrap(),
        json!({"folders": [real(&lm_studio), real(ollama.root())]})
    );
    gateway.kill().unwrap();
    for (root, untouched) in roots.iter().zip(&before) {
        untouched.check(root).unwrap();
    }
    home.remove().unwrap();
}
