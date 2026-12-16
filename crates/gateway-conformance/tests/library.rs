//! Every local model, `GET /admin/library`, and one model's details,
//! `GET /admin/model-info?model=`, from outside: the settings file's model
//! and the versions downloaded into the models folder (records written by
//! the test), with the key and with the sign-in cookie, and model files
//! that are not GGUF (S-9.7, S-9.16, S-9.17, S-19.7, S-19.14, S-3.9,
//! C-8.5).

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use gateway_conformance::discovery::{Discovery, settings_path, start_live};
    use gateway_conformance::http::request;
    use gateway_conformance::{GatewayCommand, NO_HF, RunningGateway, TestHome};
    use serde_json::{Value, json};

    /// A GGUF header (version 3) with an architecture and its context.
    fn gguf(architecture: &str, context: u32) -> Vec<u8> {
        let mut kv = Vec::new();
        let mut key = |name: &str, kind: u32, value: &[u8]| {
            kv.extend((name.len() as u64).to_le_bytes());
            kv.extend(name.as_bytes());
            kv.extend(kind.to_le_bytes());
            kv.extend(value);
        };
        let mut text = (architecture.len() as u64).to_le_bytes().to_vec();
        text.extend(architecture.as_bytes());
        key("general.architecture", 8, &text);
        key(
            &format!("{architecture}.context_length"),
            4,
            &context.to_le_bytes(),
        );
        let mut out = b"GGUF".to_vec();
        out.extend(3u32.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.extend(2u64.to_le_bytes());
        out.extend(kv);
        out
    }

    /// The models folder, `<home>/.runvil/models`.
    fn models_dir(home: &TestHome) -> PathBuf {
        settings_path(home).parent().unwrap().join("models")
    }

    /// Writes a download of `org/repo:quant`: its model file and projector
    /// and their record (S-18.6). The model file's path.
    fn download(
        models: &Path,
        (org, repo, quant): (&str, &str, &str),
        model: &[u8],
        projector: Option<&[u8]>,
    ) -> PathBuf {
        let repo_dir = models.join(org).join(repo);
        fs::create_dir_all(&repo_dir).unwrap();
        let file = repo_dir.join(format!("{repo}-{quant}.gguf"));
        fs::write(&file, model).unwrap();
        let mmproj = projector.map(|bytes| {
            fs::write(repo_dir.join("mmproj-f16.gguf"), bytes).unwrap();
            json!({"path": "mmproj-f16.gguf", "size": bytes.len(), "sha256": null})
        });
        let record = json!({
            "model": [{"path": format!("{repo}-{quant}.gguf"), "size": model.len(), "sha256": null}],
            "mmproj": mmproj,
            "helpers": []
        });
        fs::write(
            repo_dir.join(format!(".runvil-{quant}.json")),
            serde_json::to_vec_pretty(&record).unwrap(),
        )
        .unwrap();
        file
    }

    /// A home whose settings name Qwen3-4B (not downloaded) and load
    /// nothing at start, with two downloads: a vision model and a file
    /// that is not GGUF. The vision model's file.
    fn setup(test: &str) -> (TestHome, PathBuf) {
        let home = TestHome::new(test).unwrap();
        let settings = settings_path(&home);
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(
            &settings,
            format!(
                "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"library-test-key\"\n\n\
                 [hf]\nbase_url = \"{NO_HF}\"\n\n[[local_model]]\nname = \"Qwen3-4B\"\n\
                 source = \"Qwen/Qwen3-4B-GGUF:Q4_K_M\"\ncontext = 32768\n\n\
                 [[profile]]\nname = \"default\"\nmodels = []\n"
            ),
        )
        .unwrap();
        gateway_conformance::select_profile(&settings, "default").unwrap();
        let models = models_dir(&home);
        let vision = download(
            &models,
            ("acme", "Eyes-GGUF", "Q8_0"),
            &gguf("gemma3", 131_072),
            Some(b"projector"),
        );
        download(
            &models,
            ("acme", "Junk-GGUF", "Q4_0"),
            b"GGUF\x03\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff",
            None,
        );
        (home, vision)
    }

    fn get(found: &Discovery, path: &str, headers: &[&str]) -> (u16, Value) {
        let answer = request(found.port, "GET", path, headers).unwrap();
        if answer.status == 200 {
            assert_eq!(answer.header("content-type"), Some("application/json"));
        }
        (answer.status, answer.json().unwrap())
    }

    /// The sign-in cookie `/auth` sets, as a `Cookie` header.
    fn cookie(found: &Discovery) -> String {
        let path = format!("/auth?key={}", found.api_key);
        let answer = request(found.port, "GET", &path, &[]).unwrap();
        assert_eq!(answer.status, 302);
        let set = answer.header("set-cookie").unwrap();
        format!("Cookie: {}", set.split(';').next().unwrap())
    }

    fn finish(home: TestHome, gateway: RunningGateway) {
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn c8_5_s9_7_s19_7_s19_14_the_library_lists_the_settings_model_then_the_downloads() {
        let test = "c8_5_s9_7_s19_7_s19_14_the_library_lists_the_settings_model_then_the_downloads";
        let (home, vision) = setup(test);
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();

        let (status, refused) = get(&found, "/admin/library", &[]);
        assert_eq!(status, 401, "{refused}");

        let (status, body) = get(&found, "/admin/library", &[&found.bearer()]);
        assert_eq!(status, 200, "{body}");
        let rows = body["models"].as_array().unwrap();
        let names: Vec<&str> = rows
            .iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["Qwen3-4B", "acme/Eyes-GGUF:Q8_0", "acme/Junk-GGUF:Q4_0"]
        );
        assert_eq!(
            rows[0],
            json!({
                "name": "Qwen3-4B", "title": "Qwen3-4B-GGUF", "author": "Qwen",
                "quant": "Q4_K_M", "repo": "Qwen/Qwen3-4B-GGUF:Q4_K_M",
                "downloaded": false, "size_bytes": 0, "location": null,
                "removable": false, "files": null, "added_by": "config",
                "state": "unloaded", "error": null, "loaded": false,
                "reload_required": false, "memory_warning": null
            })
        );
        let eyes = &rows[1];
        assert_eq!(eyes["title"], json!("Eyes-GGUF"));
        assert_eq!(eyes["author"], json!("acme"));
        assert_eq!(eyes["quant"], json!("Q8_0"));
        assert_eq!(eyes["repo"], json!("acme/Eyes-GGUF:Q8_0"));
        assert_eq!(eyes["downloaded"], json!(true));
        assert_eq!(eyes["location"], json!("gateway"));
        assert_eq!(eyes["removable"], json!(true));
        assert_eq!(eyes["added_by"], json!("download"));
        assert_eq!(
            eyes["files"],
            json!(["", ""]),
            "the key sees no paths (S-3.9)"
        );
        let size = fs::metadata(&vision).unwrap().len() + b"projector".len() as u64;
        assert_eq!(eyes["size_bytes"], json!(size));

        let (status, body) = get(
            &found,
            "/admin/library",
            &[&cookie(&found), "Sec-Fetch-Site: same-origin"],
        );
        assert_eq!(status, 200, "{body}");
        let files = &body["models"][1]["files"];
        assert_eq!(files[0], json!(vision.to_string_lossy()));
        assert!(files[1].as_str().unwrap().ends_with("mmproj-f16.gguf"));
        finish(home, gateway);
    }

    #[test]
    fn c8_5_s9_17_s9_16_model_details_read_the_files_header() {
        let test = "c8_5_s9_17_s9_16_model_details_read_the_files_header";
        let (home, _) = setup(test);
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let key = found.bearer();

        let (status, refused) = get(&found, "/admin/model-info?model=Qwen3-4B", &[]);
        assert_eq!(status, 401, "{refused}");

        let (status, eyes) = get(
            &found,
            "/admin/model-info?model=acme%2FEyes-GGUF%3AQ8_0",
            &[&key],
        );
        assert_eq!(status, 200, "{eyes}");
        assert_eq!(eyes["model"], json!("acme/Eyes-GGUF:Q8_0"));
        assert_eq!(eyes["name"], json!("acme/Eyes-GGUF:Q8_0"));
        assert_eq!(eyes["vision"], json!(true));
        assert_eq!(eyes["embedding"], json!(false));
        assert_eq!(eyes["gguf"], json!(true));
        assert_eq!(eyes["quant"], json!("Q8_0"));
        assert_eq!(eyes["native_context"], json!(131_072));
        assert_eq!(eyes["downloaded"], json!(true));
        assert_eq!(eyes["loaded"], json!(false));
        assert_eq!(eyes["load_settings"]["context"], json!(32_768));

        let (status, junk) = get(
            &found,
            "/admin/model-info?model=acme/Junk-GGUF:Q4_0",
            &[&key],
        );
        assert_eq!(
            status, 200,
            "a file that is not GGUF leaves the values unknown: {junk}"
        );
        assert_eq!(junk["native_context"], json!(null));
        // An unreadable header loads with 32,768 (S-11.4).
        assert_eq!(junk["load_settings"]["context"], json!(32_768));
        assert_eq!(junk["vision"], json!(false));

        let (status, qwen) = get(
            &found,
            "/admin/model-info?model=Qwen3-4B",
            &[&cookie(&found), "Sec-Fetch-Site: same-origin"],
        );
        assert_eq!(status, 200, "{qwen}");
        assert_eq!(qwen["downloaded"], json!(false));
        assert_eq!(qwen["size_bytes"], json!(null));
        assert_eq!(qwen["quant"], json!("Q4_K_M"));
        assert_eq!(qwen["load_settings"]["context"], json!(32_768));

        let (status, missing) = get(&found, "/admin/model-info", &[&key]);
        assert_eq!(status, 400, "{missing}");
        assert_eq!(missing["error"]["code"], json!("malformed_request"));
        assert_eq!(missing["error"]["message"], json!("`model` is required"));

        let (status, unknown) = get(&found, "/admin/model-info?model=nobody", &[&key]);
        assert_eq!(status, 404, "{unknown}");
        assert_eq!(unknown["error"]["code"], json!("model_not_found"));
        assert_eq!(
            unknown["error"]["message"],
            json!("The model `nobody` does not exist.")
        );

        let (status, _) = get(&found, "/health", &[]);
        assert_eq!(status, 200, "still serving after the bad file");
        finish(home, gateway);
    }

    /// Model names in `/admin/library`, in order.
    fn library_names(found: &Discovery) -> Vec<String> {
        let (status, body) = get(found, "/admin/library", &[&found.bearer()]);
        assert_eq!(status, 200, "{body}");
        body["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn c12_4_s2_16_s2_23_the_models_folder_is_under_runvil_unless_the_settings_move_it() {
        let test =
            "c12_4_s2_16_s2_23_the_models_folder_is_under_runvil_unless_the_settings_move_it";
        let (home, _) = setup(test);
        // The default: `<home>/.runvil/models` (C-12.4).
        assert_eq!(
            models_dir(&home),
            home.home().join(".runvil").join("models")
        );
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        assert_eq!(
            library_names(&found),
            ["Qwen3-4B", "acme/Eyes-GGUF:Q8_0", "acme/Junk-GGUF:Q4_0"]
        );
        gateway.kill().unwrap();
        // `[local] model_storage_dir` moves it; `[local] cache_dir` alone
        // moves it to `<cache_dir>/models` (S-2.16).
        let store = home.root().join("store");
        let cache = home.root().join("cache");
        download(
            &store,
            ("acme", "Stored-GGUF", "Q4_0"),
            &gguf("llama", 4096),
            None,
        );
        download(
            &cache.join("models"),
            ("acme", "Cached-GGUF", "Q4_0"),
            &gguf("llama", 4096),
            None,
        );
        let settings = settings_path(&home);
        let written = fs::read_to_string(&settings).unwrap();
        let toml_path = |path: &Path| path.display().to_string().replace('\\', "/");
        for (local, expected) in [
            (
                format!("model_storage_dir = \"{}\"", toml_path(&store)),
                "acme/Stored-GGUF:Q4_0",
            ),
            // A relative folder is read from the settings file's folder,
            // `<root>/home/.runvil`, not the working folder `<root>`
            (
                "model_storage_dir = \"../../store\"".to_owned(),
                "acme/Stored-GGUF:Q4_0",
            ),
            (
                format!("cache_dir = \"{}\"", toml_path(&cache)),
                "acme/Cached-GGUF:Q4_0",
            ),
        ] {
            let moved = written.replace("[hf]\n", &format!("[local]\n{local}\n\n[hf]\n"));
            fs::write(&settings, moved).unwrap();
            let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
            assert_eq!(library_names(&found), ["Qwen3-4B", expected]);
            gateway.kill().unwrap();
        }
        home.remove().unwrap();
    }
}
