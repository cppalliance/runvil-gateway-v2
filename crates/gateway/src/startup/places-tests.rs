use super::HOME_VARIABLE;
use super::NoHome;
use super::Placed;
use super::Places;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
fn places(vars: &[(&str, &str)]) -> Result<Places, NoHome> {
    let map: HashMap<String, OsString> = vars
        .iter()
        .map(|(name, value)| ((*name).to_owned(), OsString::from(value)))
        .collect();
    Places::from_env(|name| map.get(name).cloned())
}

#[test]
fn c1_1_c12_1_c12_4_c12_5_s2_16_the_contracts_layout_under_the_home_folder() {
    let home = Path::new("H:").join("home");
    let found = places(&[(HOME_VARIABLE, home.to_str().unwrap())]).unwrap();
    let runvil = home.join(".runvil");
    assert_eq!(found.home, home);
    assert_eq!(found.state_dir, runvil);
    assert_eq!(
        found.discovery_file,
        runvil.join("run").join("gateway.json")
    );
    assert_eq!(
        found.instance_lock,
        runvil.join("run").join("gateway.instance.lock")
    );
    assert_eq!(
        found.launch_lock,
        runvil.join("run").join("gateway.json.lock")
    );
    assert_eq!(found.log_file, runvil.join("logs").join("gateway.log"));
    assert_eq!(found.settings_file, runvil.join("gateway.toml"));
    assert_eq!(found.state_file(), runvil.join("gateway.state.toml"));
    assert_eq!(found.secrets_file(), runvil.join("gateway.secrets.toml"));
    assert_eq!(found.key_file(), runvil.join("secret.key"));
    assert_eq!(found.config_log(), runvil.join("config-log.jsonl"));
    assert_eq!(found.llama_dir, runvil.join("llama.cpp"));
    assert_eq!(found.models_dir, runvil.join("models"));
    assert_eq!(found.runtime_dir, runvil.join("runtime"));
    assert_eq!(
        found.hf_cache,
        home.join(".cache").join("huggingface").join("hub")
    );
}

#[test]
fn every_place_is_listed() {
    let found = places(&[(HOME_VARIABLE, "home")]).unwrap();
    let all = found.all();
    // The program's 23 (the two staged files of S-2.7 with the record of the
    // settings file they were made from, the saved keys kept while
    // applying, S-2.9, the change log, E-1.19, the named API keys file,
    // S-3.16, the cloudflared folder, S-3.21, and the speech runtime
    // folder, S-23.4, included), LM Studio's 3, Ollama's 1 (3 on Linux and
    // macOS, with the two system folders) and Hermes' 2.
    let ollama = if cfg!(windows) { 1 } else { 3 };
    assert_eq!(all.len(), 28 + ollama);
    let paths: Vec<PathBuf> = all.into_iter().map(|place| place.path).collect();
    for path in [
        &found.home,
        &found.hf_cache,
        &found.models_dir,
        &found.llama_dir,
        &found.settings_file,
        &found.secrets_file(),
        &found.key_file(),
        &found.runtime_dir,
        &found.launch_lock,
        &found.config_log(),
        &found.api_keys_file(),
        &found.cloudflared_dir(),
        &found.whisper_dir(),
        &found.others.lm_studio_settings,
        &found.others.hermes_root,
    ]
    .into_iter()
    .chain(&found.others.lm_studio)
    .chain(&found.others.ollama)
    .chain(&found.others.hermes_models)
    {
        assert!(paths.contains(path), "{} missing", path.display());
    }
    for name in [
        "gateway.toml.next",
        "gateway.secrets.toml.next",
        "gateway.secrets.toml.previous",
        "gateway.toml.next.base",
    ] {
        let staged = found.settings_file.with_file_name(name);
        assert!(paths.contains(&staged), "{} missing", staged.display());
    }
}

#[test]
fn r41_3_s19_33_folders_named_by_cache_variables_are_places_the_safeguard_checks() {
    let found = places(&[
        (HOME_VARIABLE, "home"),
        ("UV_CACHE_DIR", r"X:\uv"),
        ("CUDA_CACHE_PATH", r"X:\cuda"),
        ("XDG_CACHE_HOME", r"X:\xdg"),
        ("APPDATA", r"X:\roaming"),
        ("PIP_CACHE_DIR", "  "),
    ])
    .unwrap();
    let cache_places: Vec<PathBuf> = found
        .all()
        .into_iter()
        .filter(|place| place.name == "cache folder")
        .map(|place| place.path)
        .collect();
    assert_eq!(
        cache_places,
        [r"X:\uv", r"X:\cuda", r"X:\roaming", r"X:\xdg"].map(PathBuf::from)
    );
}

#[test]
fn hf_hub_cache_wins_over_hf_home() {
    let found = places(&[
        (HOME_VARIABLE, "home"),
        ("HF_HUB_CACHE", "hub-cache"),
        ("HF_HOME", "hf-home"),
    ])
    .unwrap();
    assert_eq!(found.hf_cache, PathBuf::from("hub-cache"));
}

#[test]
fn hf_home_gives_its_hub_folder() {
    let found = places(&[(HOME_VARIABLE, "home"), ("HF_HOME", "hf-home")]).unwrap();
    assert_eq!(found.hf_cache, Path::new("hf-home").join("hub"));
}

#[test]
fn empty_variables_count_as_not_set() {
    let found = places(&[
        (HOME_VARIABLE, "home"),
        ("HF_HUB_CACHE", ""),
        ("HF_HOME", ""),
    ])
    .unwrap();
    assert_eq!(
        found.hf_cache,
        Path::new("home")
            .join(".cache")
            .join("huggingface")
            .join("hub")
    );
    assert_eq!(places(&[(HOME_VARIABLE, "")]), Err(NoHome));
}

#[test]
fn a_missing_home_is_an_error_naming_the_variable() {
    let error = places(&[]).unwrap_err();
    assert!(error.to_string().contains(HOME_VARIABLE));
}

#[test]
fn rotated_logs_and_new_discovery_files_sit_in_listed_folders() {
    let found = places(&[(HOME_VARIABLE, "home")]).unwrap();
    assert_eq!(found.rotated_log(3), found.logs_dir.join("gateway.log.3"));
    assert_eq!(
        found.discovery_temp(42, 7),
        found.run_dir.join("gateway.json.42-7.rv-tmp")
    );
}

#[test]
fn companions_sit_beside_a_settings_file_named_elsewhere() {
    let elsewhere = Path::new("x").join("work.toml");
    let found = places(&[(HOME_VARIABLE, "home")])
        .unwrap()
        .with_settings_file(elsewhere.clone());
    assert_eq!(found.state_file(), Path::new("x").join("work.state.toml"));
    assert_eq!(
        Places::first_run_temp(&elsewhere, 9),
        Path::new("x").join("work.toml.9.rv-tmp")
    );
}

#[test]
fn s2_16_c12_4_the_settings_place_llama_cpp_and_the_models() {
    let found = places(&[(HOME_VARIABLE, "home")]).unwrap();
    let cache = PathBuf::from("cache");
    let moved = found.clone().with_folders(&Placed {
        cache_dir: Some(cache.clone()),
        ..Placed::default()
    });
    assert_eq!(moved.llama_dir, cache.join("llama.cpp"));
    assert_eq!(moved.models_dir, cache.join("models"));
    assert_eq!(
        moved.llama_work_dir("staging"),
        cache.join("llama.cpp.staging")
    );
    assert_eq!(moved.hf_cache, found.hf_cache);
    let both = found.with_folders(&Placed {
        cache_dir: Some(cache.clone()),
        model_storage_dir: Some(PathBuf::from("store")),
        hf_cache: Some(PathBuf::from("hub")),
        scan_dirs: Vec::new(),
    });
    assert_eq!(both.llama_dir, cache.join("llama.cpp"));
    assert_eq!(both.models_dir, PathBuf::from("store"));
    assert_eq!(both.hf_cache, PathBuf::from("hub"));
}

#[test]
fn r41_3_scan_folders_are_places_the_safeguard_checks() {
    let found = places(&[(HOME_VARIABLE, "home")]).unwrap();
    let first = PathBuf::from("scan-one");
    let second = Path::new("home").join("models");
    let with = found.with_folders(&Placed {
        scan_dirs: vec![first.clone(), second.clone()],
        ..Placed::default()
    });
    assert_eq!(with.scan_dirs, [first.clone(), second.clone()]);
    let scan: Vec<PathBuf> = with
        .all()
        .into_iter()
        .filter(|place| place.name == "scan folder")
        .map(|place| place.path)
        .collect();
    assert_eq!(scan, [first, second]);
}

#[test]
fn r41_3_s1_5_scan_dir_folders_are_places_unless_refused_by_their_text() {
    let base = std::env::temp_dir().join("working");
    let home = std::env::temp_dir().join("home");
    let found = places(&[(HOME_VARIABLE, home.to_str().unwrap())])
        .unwrap()
        .with_scan_dir_args(
            vec![
                " rel ".to_owned(),
                "~/m".to_owned(),
                r"\\server\share".to_owned(),
                // A bare root is refused only after the disk steps (S-19.16
                // steps 5 to 7), so it is never a place the safeguard checks.
                "/".to_owned(),
            ],
            base.clone(),
        );
    let named: Vec<PathBuf> = found
        .all()
        .into_iter()
        .filter(|place| place.name == "scan folder named with --scan-dir")
        .map(|place| place.path)
        .collect();
    if cfg!(windows) {
        assert_eq!(named, [base.join("rel"), home.join("m")]);
    } else {
        // A backslash path is an ordinary relative name outside Windows.
        let mut unc = base.clone();
        unc.push(r"\\server\share");
        assert_eq!(named, [base.join("rel"), home.join("m"), unc]);
    }
    let all = found.command_line_scan_dirs();
    assert_eq!(all[0].0, "rel");
    if cfg!(windows) {
        assert!(
            all[2]
                .1
                .as_ref()
                .unwrap_err()
                .starts_with("A network or device path")
        );
    } else {
        assert!(all[2].1.is_ok());
    }
}

/// S-2.20's problem for `key` at `folder` and the cache `cache`.
fn overlap(key: &str, folder: &Path, cache: &Path) -> String {
    format!(
        "local.{key} ({}) and the Hugging Face cache ({}) overlap; the Gateway deletes files in its own folders, so they must be separate folders",
        folder.display(),
        cache.display()
    )
}

#[test]
fn s2_20_the_program_s_own_folders_and_the_cache_must_not_overlap() {
    let home = Path::new("H:").join("home");
    let found = places(&[(HOME_VARIABLE, home.to_str().unwrap())]).unwrap();
    let none = |_: &str| None;
    // The defaults are apart.
    assert!(found.overlaps(&none).is_empty());
    let hub = home.join("hub");
    let placed = |models: Option<PathBuf>, cache: Option<PathBuf>, hf: PathBuf| {
        found.clone().with_folders(&Placed {
            cache_dir: cache,
            model_storage_dir: models,
            hf_cache: Some(hf),
            scan_dirs: Vec::new(),
        })
    };
    // The models folder inside the cache, the cache inside it, or the same.
    let inside = hub.join("models");
    let with = placed(Some(inside.clone()), None, hub.clone());
    assert_eq!(
        with.overlaps(&none),
        [overlap("model_storage_dir", &inside, &hub)]
    );
    let with = placed(Some(home.clone()), None, hub.clone());
    assert_eq!(
        with.overlaps(&none),
        [overlap("model_storage_dir", &home, &hub)]
    );
    let same = if cfg!(windows) {
        PathBuf::from(hub.to_string_lossy().to_uppercase())
    } else {
        hub.clone()
    };
    let with = placed(Some(same.clone()), None, hub.clone());
    assert_eq!(
        with.overlaps(&none),
        [overlap("model_storage_dir", &same, &hub)]
    );
    // `..` is worked out from the text.
    let climbing = hub.join("x").join("..").join("m");
    let with = placed(Some(climbing.clone()), None, hub.clone());
    assert_eq!(
        with.overlaps(&none),
        [overlap("model_storage_dir", &climbing, &hub)]
    );
    // The llama.cpp folder of `[local] cache_dir`.
    let with = placed(Some(home.join("m")), Some(hub.clone()), hub.clone());
    assert_eq!(
        with.overlaps(&none),
        [overlap("cache_dir", &hub.join("llama.cpp"), &hub)]
    );
    // A name that only starts the same is apart.
    let with = placed(Some(home.join("hub2")), None, hub.clone());
    assert!(with.overlaps(&none).is_empty());
    // A cache S-2.19 refuses is never asked about.
    let refused = home.join(".config").join("hub");
    let with = placed(Some(refused.join("models")), None, refused);
    assert!(with.overlaps(&none).is_empty());
}

#[test]
fn r41_3_s11_19_template_files_are_places_the_safeguard_checks() {
    let found = places(&[(HOME_VARIABLE, "home")])
        .unwrap()
        .with_template_files(vec![
            PathBuf::from("rel/t.jinja"),
            PathBuf::from(r"C:\t\u.jinja"),
        ]);
    let named: Vec<PathBuf> = found
        .all()
        .into_iter()
        .filter(|place| place.name == "chat template file")
        .map(|place| place.path)
        .collect();
    // As the model server is given them: a relative one is read from the
    // working folder, as the safeguard reads every relative place.
    assert_eq!(
        named,
        [PathBuf::from("rel/t.jinja"), PathBuf::from(r"C:\t\u.jinja")]
    );
}

#[test]
fn e1_19_r41_3_the_change_log_is_a_place_the_safeguard_checks() {
    // In the state folder even with a settings file named elsewhere.
    let found = places(&[(HOME_VARIABLE, "home")])
        .unwrap()
        .with_settings_file(PathBuf::from("elsewhere").join("gateway.toml"));
    let log = found.state_dir.join("config-log.jsonl");
    assert_eq!(found.config_log(), log);
    assert!(
        found
            .all()
            .iter()
            .any(|place| place.name == "change log" && place.path == log)
    );
}

#[test]
fn s3_16_r41_3_the_named_keys_file_is_a_place_the_safeguard_checks() {
    // In the state folder even with a settings file named elsewhere.
    let found = places(&[(HOME_VARIABLE, "home")])
        .unwrap()
        .with_settings_file(PathBuf::from("elsewhere").join("gateway.toml"));
    let file = found.state_dir.join("api-keys.toml");
    assert_eq!(found.api_keys_file(), file);
    assert!(
        found
            .all()
            .iter()
            .any(|place| place.name == "named API keys file" && place.path == file)
    );
}

#[test]
fn s3_21_r41_3_the_cloudflared_folder_is_a_place_the_safeguard_checks() {
    // In the state folder even with a settings file named elsewhere.
    let found = places(&[(HOME_VARIABLE, "home")])
        .unwrap()
        .with_settings_file(PathBuf::from("elsewhere").join("gateway.toml"));
    let folder = found.state_dir.join("cloudflared");
    assert_eq!(found.cloudflared_dir(), folder);
    assert!(
        found
            .all()
            .iter()
            .any(|place| place.name == "cloudflared folder" && place.path == folder)
    );
}

#[test]
fn s2_16_r41_3_the_speech_runtime_folder_is_a_place_the_safeguard_checks() {
    // `<cache_dir>/whisper.cpp` (S-2.16, S-23.4), beside llama.cpp.
    let found = places(&[(HOME_VARIABLE, "home")]).unwrap();
    assert_eq!(found.whisper_dir(), found.state_dir.join("whisper.cpp"));
    let cache = PathBuf::from("cache");
    let moved = found.with_folders(&Placed {
        cache_dir: Some(cache.clone()),
        ..Placed::default()
    });
    let folder = cache.join("whisper.cpp");
    assert_eq!(moved.whisper_dir(), folder);
    assert!(
        moved
            .all()
            .iter()
            .any(|place| place.name == "speech runtime folder" && place.path == folder)
    );
}
