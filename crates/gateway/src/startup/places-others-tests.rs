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
    // Ollama (S-19.11): `~/.ollama/models` unless `OLLAMA_MODELS` comes first.
    assert_eq!(found.ollama, [home.join(".ollama").join("models")]);
    // Hermes (S-19.13) with neither variable: its home folder is the root.
    assert_eq!(found.hermes_root, hermes);
    assert_eq!(found.hermes_models, [hermes.join("models")]);

    let ollama = Path::new("E:").join("ollama");
    let found = others(&home, &[("OLLAMA_MODELS", &ollama)]);
    assert_eq!(
        found.ollama,
        [ollama.clone(), home.join(".ollama").join("models")]
    );
    let found = others(&home, &[("OLLAMA_MODELS", Path::new(""))]);
    assert_eq!(found.ollama, [home.join(".ollama").join("models")]);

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
    assert_eq!(
        places,
        [
            (
                "LM Studio settings file",
                home.join(".lmstudio").join("settings.json")
            ),
            (
                "LM Studio models folder",
                home.join(".lmstudio").join("models")
            ),
            (
                "LM Studio models folder",
                home.join(".cache").join("lm-studio").join("models")
            ),
            ("Ollama models folder", ollama),
            ("Ollama models folder", home.join(".ollama").join("models")),
            ("Hermes root folder", hermes.clone()),
            ("Hermes models folder", hermes.join("models")),
        ]
    );
}
