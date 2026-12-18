//! Part 22d: LM Studio's, Ollama's and Hermes' models (S-19.10 to S-19.14,
//! S-19.46), seen through `GET /admin/library` and the load route. Every
//! app folder is a stand-in made inside the test's own folder, reached
//! through the test home (`~/.lmstudio`, `~/.cache/lm-studio`,
//! `LOCALAPPDATA`) or through `OLLAMA_MODELS` and `HERMES_HOME` set to the
//! test's own folders; each is checked untouched at the end. No Ollama or
//! LM Studio server is ever asked anything.

use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::{post, request};
use gateway_conformance::{GatewayCommand, TestHome, fake_exe};
use gateway_fakes::apps::{Ollama, Untouched};
use gateway_fakes::llama;
use serde_json::{Value, json};

use super::models_folder::{library, page};

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

/// A row found on disk outside the Gateway's folders (S-19.14).
fn row(
    name: &str,
    title: &str,
    author: &str,
    quant: &str,
    size: u64,
    files: &[&Path],
    added_by: &str,
) -> Value {
    let files: Vec<String> = files.iter().map(|file| text(file)).collect();
    json!({
        "name": name, "title": title, "author": author, "quant": quant, "repo": null,
        "downloaded": true, "size_bytes": size, "location": "path", "removable": false,
        "files": files, "added_by": added_by, "state": "unloaded", "error": null,
        "loaded": false, "reload_required": false, "memory_warning": null
    })
}

#[test]
fn s19_10_s19_14_lm_studio_models_listed_by_path() {
    let home = TestHome::new("s19_10_lm_studio_models_listed_by_path").unwrap();
    let lmstudio = home.home().join(".lmstudio");
    let downloads = home.root().join("lm-downloads");
    let chosen = write(&downloads, "acme/Tiny-GGUF/Tiny-Q4_K_M.gguf", b"tiny");
    let eyes = write(&downloads, "acme/Tiny-GGUF/mmproj-Tiny-f16.gguf", b"ey");
    let escaped = serde_json::to_string(&text(&downloads)).unwrap();
    let mut settings = b"\xEF\xBB\xBF".to_vec();
    settings.extend(format!("{{\"downloadsFolder\": {escaped}}}").bytes());
    write(&lmstudio, "settings.json", &settings);
    let usual = write(&lmstudio, "models/Usual.gguf", b"usual");
    let older_root = home.home().join(".cache").join("lm-studio");
    let older = write(&older_root, "models/pub/Older.gguf", b"older!");
    let folders = [lmstudio.clone(), older_root.clone(), downloads.clone()];
    let before: Vec<Untouched> = folders
        .iter()
        .map(|folder| Untouched::record(folder).unwrap())
        .collect();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let rows = library(&found);
    assert_eq!(
        rows,
        [
            row(
                &text(&chosen),
                "Tiny-Q4_K_M",
                "local file",
                "GGUF",
                6,
                &[&chosen, &eyes],
                "lmstudio"
            ),
            row(
                &text(&usual),
                "Usual",
                "local file",
                "GGUF",
                5,
                &[&usual],
                "lmstudio"
            ),
            row(
                &text(&older),
                "Older",
                "local file",
                "GGUF",
                6,
                &[&older],
                "lmstudio"
            ),
        ]
    );
    // With the key: location codes, no paths.
    let keyed = request(found.port, "GET", "/admin/library", &[&found.bearer()]).unwrap();
    let keyed = keyed.json().unwrap()["models"].clone();
    assert!(
        keyed[0]["name"].as_str().unwrap().starts_with("loc"),
        "{keyed}"
    );
    assert_eq!(keyed[0]["files"], json!(["", ""]));
    // Remove from disk refuses it and deletes nothing.
    let cookie = page(&found);
    let headers: Vec<&str> = cookie.iter().map(String::as_str).collect();
    let body = json!({"model": text(&usual)}).to_string();
    let answer = post(found.port, "/admin/library/remove", &headers, &body).unwrap();
    assert_eq!(answer.status, 409, "{}", answer.text());
    gateway.kill().unwrap();
    for (folder, before) in folders.iter().zip(&before) {
        before.check(folder).unwrap();
    }
    home.remove().unwrap();
}

#[test]
fn s19_13_hermes_models_listed() {
    let home = TestHome::new("s19_13_hermes_models_listed").unwrap();
    // `HERMES_HOME` outside Hermes' home folder: it is the root.
    let root = home.root().join("hermes-root");
    let in_root = write(&root, "models/Root-00001-of-00002.gguf", b"one");
    let second = write(&root, "models/Root-00002-of-00002.gguf", b"two");
    write(&root, "models/mmproj-Root.gguf", b"eyes");
    write(&root, "models/deeper/Deep.gguf", b"deep");
    // Hermes' home folder: `~/.hermes` on Linux, `%LOCALAPPDATA%/hermes` on
    // Windows.
    let hermes_home = if cfg!(windows) {
        home.home().join("AppData").join("Local").join("hermes")
    } else {
        home.home().join(".hermes")
    };
    let in_home = write(&hermes_home, "models/Home.gguf", b"home");
    let folders = [root.clone(), hermes_home.clone()];
    let before: Vec<Untouched> = folders
        .iter()
        .map(|folder| Untouched::record(folder).unwrap())
        .collect();
    let command = GatewayCommand::new(&home).env("HERMES_HOME", &root);
    let (gateway, found) = start_live(&home, command).unwrap();
    let rows = library(&found);
    assert_eq!(
        rows,
        [
            row(
                &text(&in_root),
                "Root",
                "local file",
                "GGUF",
                6,
                &[&in_root, &second],
                "hermes"
            ),
            row(
                &text(&in_home),
                "Home",
                "local file",
                "GGUF",
                4,
                &[&in_home],
                "hermes"
            ),
        ]
    );
    gateway.kill().unwrap();
    for (folder, before) in folders.iter().zip(&before) {
        before.check(folder).unwrap();
    }
    home.remove().unwrap();
}

/// A test Gateway with a fake llama-server and `OLLAMA_MODELS` set to
/// `ollama`; it, what it was found by, and the fake server's state folder.
fn with_model_server(
    home: &TestHome,
    ollama: &Path,
) -> (gateway_conformance::RunningGateway, Discovery, PathBuf) {
    let settings = settings_path(home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(
        &settings,
        format!(
            "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"ollama-key\"\n\n\
             [hf]\nbase_url = \"{}\"\n\n[[profile]]\nname = \"default\"\nmodels = []\n",
            gateway_conformance::NO_HF
        ),
    )
    .unwrap();
    gateway_conformance::select_profile(&settings, "default").unwrap();
    let bin = home.root().join("llama-bin");
    let state = home.root().join("llama-state");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&state).unwrap();
    let program = llama::install(&fake_exe("fake-llama-server").unwrap(), &bin, &state).unwrap();
    let command = GatewayCommand::new(home)
        .env("RUNVIL_LLAMA_SERVER", program)
        .env("OLLAMA_MODELS", ollama);
    let (gateway, found) = start_live(home, command).unwrap();
    (gateway, found, state)
}

/// The `--model` of each start the fake server recorded.
fn models_started(state: &Path) -> Vec<PathBuf> {
    llama::runs(state)
        .unwrap()
        .into_iter()
        .filter(|run| run.start.is_some())
        .map(|run| PathBuf::from(run.args.model.unwrap()))
        .collect()
}

fn load(found: &Discovery, model: &str) {
    let body = json!({"model": model}).to_string();
    let answer = post(found.port, "/admin/load-model", &[&found.bearer()], &body).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
}

#[test]
fn s19_11_s19_12_an_ollama_tag_loads_through_a_link_not_a_copy() {
    let home = TestHome::new("s19_11_an_ollama_tag_loads_through_a_link").unwrap();
    let ollama = Ollama::new(&home.root().join("ollama")).unwrap();
    let (model, eyes) = ollama
        .pull(
            "registry.ollama.ai/library/tiny/latest",
            b"tiny model",
            Some(b"eyes"),
            "Q4_K_M",
        )
        .unwrap();
    let eyes = eyes.unwrap();
    let before = Untouched::record(ollama.root()).unwrap();
    let (gateway, found, state) = with_model_server(&home, ollama.root());
    let rows = library(&found);
    assert_eq!(
        rows,
        [row(
            "ollama/tiny:latest",
            "tiny:latest",
            "ollama",
            "Q4_K_M",
            14,
            &[&model, &eyes],
            "ollama"
        )]
    );
    load(&found, "ollama/tiny:latest");
    let started = models_started(&state);
    assert_eq!(started.len(), 1, "{started:?}");
    let link = &started[0];
    let links = home
        .home()
        .join(".runvil")
        .join("runtime")
        .join("ollama-links");
    assert!(link.starts_with(&links), "{}", link.display());
    assert_eq!(
        link.file_name().unwrap().to_string_lossy(),
        "tiny-latest.gguf"
    );
    assert_eq!(fs::read(link).unwrap(), b"tiny model");
    let projector = link.with_file_name("tiny-latest-mmproj.gguf");
    assert_eq!(fs::read(&projector).unwrap(), b"eyes");
    gateway.kill().unwrap();
    before.check(ollama.root()).unwrap();
    // Not a copy: a change the test itself makes to its stand-in blob (after
    // the check) shows through the link, which is the same file.
    fs::OpenOptions::new()
        .append(true)
        .open(&model)
        .and_then(|mut file| std::io::Write::write_all(&mut file, b"+"))
        .unwrap();
    assert_eq!(fs::read(link).unwrap(), b"tiny model+");
    home.remove().unwrap();
}

/// Models in `OLLAMA_MODELS`, `~/.ollama/models` and both Linux system
/// Ollama folders are listed read-only, in the spec's order (S-19.11).
#[cfg(not(windows))]
#[test]
fn s19_11_linux_system_ollama_folders_are_listed_read_only_in_order() {
    let home = TestHome::new("s19_11_system_ollama_folders_in_order").unwrap();
    let system_root = home.home().join("system-root");
    let folders = [
        home.root().join("ollama-env"),
        home.home().join(".ollama").join("models"),
        system_root
            .join("usr")
            .join("share")
            .join("ollama")
            .join(".ollama")
            .join("models"),
        system_root
            .join("var")
            .join("lib")
            .join("ollama")
            .join(".ollama")
            .join("models"),
    ];
    let labels = ["from-env", "from-home", "from-usr", "from-var"];
    let mut models = Vec::new();
    let mut before = Vec::new();
    for ((folder, label), bytes) in folders.iter().zip(labels).zip([
        &b"env model"[..],
        b"home model",
        b"usr model",
        b"var model",
    ]) {
        let stand_in = Ollama::new(folder).unwrap();
        let (model, _) = stand_in
            .pull(
                &format!("registry.ollama.ai/library/{label}/latest"),
                bytes,
                None,
                "Q4_K_M",
            )
            .unwrap();
        before.push(Untouched::record(folder).unwrap());
        models.push(model);
    }
    let command = GatewayCommand::new(&home).env("OLLAMA_MODELS", &folders[0]);
    let (gateway, found) = start_live(&home, command).unwrap();
    let rows = library(&found);
    let names: Vec<&str> = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "ollama/from-env:latest",
            "ollama/from-home:latest",
            "ollama/from-usr:latest",
            "ollama/from-var:latest",
        ]
    );
    for (row, model) in rows.iter().zip(&models) {
        assert_eq!(row["added_by"], "ollama");
        assert_eq!(row["files"][0], json!(text(model)));
    }
    gateway.kill().unwrap();
    for (folder, recorded) in folders.iter().zip(&before) {
        recorded.check(folder).unwrap();
    }
    home.remove().unwrap();
}

#[test]
fn s19_46_a_tag_pulled_again_loads_the_new_file() {
    let home = TestHome::new("s19_46_a_tag_pulled_again_loads_the_new_file").unwrap();
    let ollama = Ollama::new(&home.root().join("ollama")).unwrap();
    let tag = "registry.ollama.ai/library/tiny/latest";
    ollama.pull(tag, b"first", None, "Q4_K_M").unwrap();
    let (gateway, found, state) = with_model_server(&home, ollama.root());
    load(&found, "ollama/tiny:latest");
    let body = json!({"model": "ollama/tiny:latest"}).to_string();
    let answer = post(found.port, "/admin/unload-model", &[&found.bearer()], &body).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    // Pulled again: a new blob, the manifest rewritten.
    let (second, _) = ollama.pull(tag, b"second!", None, "Q8_0").unwrap();
    let before = Untouched::record(ollama.root()).unwrap();
    load(&found, "ollama/tiny:latest");
    let started = models_started(&state);
    assert_eq!(started.len(), 2, "{started:?}");
    assert_eq!(started[0], started[1], "the same link, made again");
    assert_eq!(fs::read(&started[1]).unwrap(), b"second!");
    assert_eq!(fs::read(&second).unwrap(), b"second!");
    gateway.kill().unwrap();
    before.check(ollama.root()).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_12_no_link_folder_is_502_model_load_failed_with_the_spec_s_words() {
    let home = TestHome::new("s19_12_no_link_folder_is_502").unwrap();
    let ollama = Ollama::new(&home.root().join("ollama")).unwrap();
    ollama
        .pull(
            "registry.ollama.ai/library/tiny/latest",
            b"tiny",
            None,
            "Q4_K_M",
        )
        .unwrap();
    let before = Untouched::record(ollama.root()).unwrap();
    let (gateway, found, state) = with_model_server(&home, ollama.root());
    // The link folder's place holds a file.
    let runtime = home.home().join(".runvil").join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    fs::write(runtime.join("ollama-links"), b"not a folder").unwrap();
    let body = json!({"model": "ollama/tiny:latest"}).to_string();
    let answer = post(found.port, "/admin/load-model", &[&found.bearer()], &body).unwrap();
    assert_eq!(answer.status, 502, "{}", answer.text());
    let error = answer.json().unwrap()["error"].clone();
    assert_eq!(error["code"], "model_load_failed");
    assert_eq!(
        error["message"],
        "model \"ollama/tiny:latest\": Invalid Ollama manifest: link directory is unavailable"
    );
    assert!(models_started(&state).is_empty());
    gateway.kill().unwrap();
    before.check(ollama.root()).unwrap();
    home.remove().unwrap();
}
