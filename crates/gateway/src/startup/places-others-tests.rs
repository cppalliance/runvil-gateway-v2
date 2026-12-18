use super::Others;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
fn others(home: &Path, vars: &[(&str, &Path)]) -> Others {
    let map: HashMap<String, OsString> = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.as_os_str().to_owned()))
        .collect();
    Others::from_env(home, &|name| map.get(name).cloned())
}

/// Hermes' own home folder with `LOCALAPPDATA` not set (S-19.13).
fn hermes_home(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("AppData").join("Local").join("hermes")
    } else {
        home.join(".hermes")
    }
}

/// The two Linux system Ollama folders under `root`.
fn system_ollama(root: &Path) -> [PathBuf; 2] {
    [
        root.join("usr")
            .join("share")
            .join("ollama")
            .join(".ollama")
            .join("models"),
        root.join("var")
            .join("lib")
            .join("ollama")
            .join(".ollama")
            .join("models"),
    ]
}

/// Ollama's folders when `OLLAMA_MODELS` is not set, in spec order.
fn default_ollama(home: &Path) -> Vec<PathBuf> {
    let mut folders = vec![home.join(".ollama").join("models")];
    if !cfg!(windows) {
        let root = if cfg!(debug_assertions) {
            home.join("system-root")
        } else {
            PathBuf::from("/")
        };
        folders.extend(system_ollama(&root));
    }
    folders
}

#[test]
fn s19_10_s19_11_s19_13_other_apps_folders_come_from_home_and_variables() {
    let home = Path::new("H:").join("home");
    let hermes = hermes_home(&home);
    let found = others(&home, &[]);
    // LM Studio (S-19.10): its settings file and its two models folders.
    assert_eq!(
        found.lm_studio_settings,
        home.join(".lmstudio").join("settings.json")
    );
    assert_eq!(
        found.lm_studio,
        [
            home.join(".lmstudio").join("models"),
            home.join(".cache").join("lm-studio").join("models"),
        ]
    );
    // Ollama (S-19.11): `~/.ollama/models` and the Linux system folders
    // unless `OLLAMA_MODELS` comes first.
    assert_eq!(found.ollama, default_ollama(&home));
    // Hermes (S-19.13) with neither variable: its home folder is the root.
    assert_eq!(found.hermes_root, hermes);
    assert_eq!(found.hermes_models, [hermes.join("models")]);

    let ollama = Path::new("E:").join("ollama");
    let found = others(&home, &[("OLLAMA_MODELS", &ollama)]);
    let mut with_custom = vec![ollama.clone()];
    with_custom.extend(default_ollama(&home));
    assert_eq!(found.ollama, with_custom);
    let found = others(&home, &[("OLLAMA_MODELS", Path::new(""))]);
    assert_eq!(found.ollama, default_ollama(&home));

    // `HERMES_HOME` empty, or inside Hermes' home folder: the home folder.
    for value in [
        PathBuf::new(),
        hermes.clone(),
        hermes.join("x"),
        hermes.join("profiles").join("work"),
    ] {
        let found = others(&home, &[("HERMES_HOME", &value)]);
        assert_eq!(found.hermes_root, hermes, "{}", value.display());
        assert_eq!(found.hermes_models, [hermes.join("models")]);
    }
    // `.../profiles/<name>`: the folder holding `profiles`.
    let data = Path::new("E:").join("hermes-data");
    let found = others(
        &home,
        &[("HERMES_HOME", &data.join("profiles").join("work"))],
    );
    assert_eq!(found.hermes_root, data);
    assert_eq!(
        found.hermes_models,
        [data.join("models"), hermes.join("models")]
    );
    // Anything else: `HERMES_HOME` itself.
    let elsewhere = Path::new("E:").join("hermes");
    let found = others(&home, &[("HERMES_HOME", &elsewhere)]);
    assert_eq!(found.hermes_root, elsewhere);
    assert_eq!(
        found.hermes_models,
        [elsewhere.join("models"), hermes.join("models")]
    );

    #[cfg(windows)]
    {
        // `%LOCALAPPDATA%\hermes`; letter case ignored for "inside".
        let local = Path::new(r"L:\local");
        let found = others(&home, &[("LOCALAPPDATA", local)]);
        assert_eq!(found.hermes_root, local.join("hermes"));
        let found = others(
            &home,
            &[
                ("LOCALAPPDATA", local),
                ("HERMES_HOME", Path::new(r"l:\LOCAL\Hermes\x")),
            ],
        );
        assert_eq!(found.hermes_root, local.join("hermes"));
        assert_eq!(found.hermes_models, [local.join("hermes").join("models")]);
    }

    // Each is a place the safeguard checks (R-41.3).
    let found = others(&home, &[("OLLAMA_MODELS", &ollama)]);
    let places: Vec<(&str, PathBuf)> = found
        .places()
        .into_iter()
        .map(|place| (place.name, place.path))
        .collect();
    let mut expected: Vec<(&str, PathBuf)> = vec![
        (
            "LM Studio settings file",
            home.join(".lmstudio").join("settings.json"),
        ),
        (
            "LM Studio models folder",
            home.join(".lmstudio").join("models"),
        ),
        (
            "LM Studio models folder",
            home.join(".cache").join("lm-studio").join("models"),
        ),
        ("Ollama models folder", ollama),
    ];
    expected.extend(
        default_ollama(&home)
            .into_iter()
            .map(|path| ("Ollama models folder", path)),
    );
    expected.extend([
        ("Hermes root folder", hermes.clone()),
        ("Hermes models folder", hermes.join("models")),
    ]);
    assert_eq!(places, expected);
}

#[cfg(not(windows))]
#[test]
fn s19_11_linux_system_ollama_folders_follow_ollama_models_and_home() {
    let home = Path::new("/home/me");
    let none = |_: &str| None;
    let found = Others::from_env_with_system_root(home, &none, Path::new("/"));
    assert_eq!(
        found.ollama,
        [
            home.join(".ollama").join("models"),
            PathBuf::from("/usr/share/ollama/.ollama/models"),
            PathBuf::from("/var/lib/ollama/.ollama/models"),
        ]
    );
    // A debug/test build roots them under its own home folder, inside the
    // temporary folder the safeguard checks (R-41).
    let isolated = Path::new("/tmp/isolated-root");
    let found = Others::from_env_with_system_root(home, &none, isolated);
    assert_eq!(
        found.ollama,
        [
            home.join(".ollama").join("models"),
            isolated
                .join("usr")
                .join("share")
                .join("ollama")
                .join(".ollama")
                .join("models"),
            isolated
                .join("var")
                .join("lib")
                .join("ollama")
                .join(".ollama")
                .join("models"),
        ]
    );
    // `OLLAMA_MODELS` still comes first, then the home folder, then both
    // system folders.
    let custom = Path::new("/custom/models");
    let map: HashMap<String, OsString> =
        [("OLLAMA_MODELS".to_owned(), custom.as_os_str().to_owned())]
            .into_iter()
            .collect();
    let found =
        Others::from_env_with_system_root(home, &|name| map.get(name).cloned(), Path::new("/"));
    assert_eq!(
        found.ollama,
        [
            custom.to_path_buf(),
            home.join(".ollama").join("models"),
            PathBuf::from("/usr/share/ollama/.ollama/models"),
            PathBuf::from("/var/lib/ollama/.ollama/models"),
        ]
    );
    // Every one is a place the safeguard checks (R-41.3).
    let places: Vec<PathBuf> = found
        .places()
        .into_iter()
        .filter(|place| place.name == "Ollama models folder")
        .map(|place| place.path)
        .collect();
    assert_eq!(places, found.ollama);
}

#[cfg(all(not(windows), debug_assertions))]
#[test]
fn s19_11_the_default_debug_system_root_stays_inside_the_home_folder() {
    let home = Path::new("/tmp/test-home");
    let found = others(home, &[]);
    let system_root = home.join("system-root");
    assert_eq!(
        found.ollama,
        [
            home.join(".ollama").join("models"),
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
        ]
    );
    assert!(
        found
            .ollama
            .iter()
            .skip(1)
            .all(|path| path.starts_with(home))
    );
}
