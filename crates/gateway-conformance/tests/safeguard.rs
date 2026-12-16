//! The test safeguard's own tests (REQUIREMENTS R-41.5), and the harness's
//! folder rules (R-40, R-42). Each starts the built executable from outside.
//!
//! Tests that point one folder at the real place give the Gateway only that
//! place's path; the Gateway must refuse before it touches anything, and the
//! harness itself never looks inside the real places.

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use gateway_conformance::discovery::{discovery_path, log_path, settings_path};
    use gateway_conformance::{
        CLEARED, Finished, GatewayCommand, HarnessError, NO_HF, TestHome, gateway_exe,
        gateway_places,
    };

    /// For a Gateway in a proper temporary home.
    const TIMEOUT: Duration = Duration::from_secs(60);
    /// For a Gateway pointed at a real place: it must refuse at once, and a
    /// broken safeguard gets as little time as possible before it is stopped
    /// and the test fails.
    const REFUSAL_DEADLINE: Duration = Duration::from_secs(5);

    /// The test process's own value of a variable: the real place.
    fn real(name: &str) -> Option<OsString> {
        std::env::var_os(name).filter(|value| !value.is_empty())
    }

    fn real_home() -> PathBuf {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        PathBuf::from(real(name).expect("the test process has a home folder"))
    }

    /// The real Hugging Face home, as S-2.17 finds it for the real user.
    fn real_hf_home() -> PathBuf {
        real("HF_HOME").map_or_else(
            || real_home().join(".cache").join("huggingface"),
            PathBuf::from,
        )
    }

    /// The real Hugging Face hub cache, as S-2.17 finds it for the real user.
    fn real_hf_hub() -> PathBuf {
        real("HF_HUB_CACHE").map_or_else(|| real_hf_home().join("hub"), PathBuf::from)
    }

    /// Runs the Gateway, skipping the harness's own place check so the Gateway
    /// judges the places itself, and expects the safeguard to refuse.
    fn expect_refusal(home: &TestHome, command: GatewayCommand<'_>) -> String {
        let Finished { status, stderr, .. } = command
            .skip_place_check_for_safeguard_test()
            .run(REFUSAL_DEADLINE)
            .unwrap();
        assert!(!status.success(), "the Gateway started: {stderr}");
        assert!(!stderr.trim().is_empty(), "no message");
        for line in stderr.lines() {
            assert!(line.starts_with("test safeguard: "), "{line}");
        }
        assert!(
            !home.home().join(".runvil").exists(),
            "the Gateway touched its temporary home before refusing"
        );
        stderr
    }

    #[test]
    fn safeguard_is_on_in_every_test_build() {
        // gateway_exe refuses an executable that starts outside the temporary
        // folder without the safeguard stopping it.
        gateway_exe().unwrap();
        let home = TestHome::new("safeguard_is_on_in_every_test_build").unwrap();
        // The safeguard runs before the command line is read, so a Gateway
        // that only prints its version has passed it.
        let finished = GatewayCommand::new(&home)
            .arg("--version")
            .run(TIMEOUT)
            .unwrap();
        assert!(finished.status.success(), "{}", finished.stderr);
        assert!(
            !finished.stdout.contains("test safeguard"),
            "{}",
            finished.stdout
        );
        home.remove().unwrap();
    }

    #[test]
    fn r41_5_redirected_homes_keep_the_real_account_home_guarded() {
        let home =
            TestHome::new("r41_5_redirected_homes_keep_the_real_account_home_guarded").unwrap();
        for name in ["first-home", "second-home"] {
            let redirected = home.home().join(name);
            let stderr = expect_refusal(
                &home,
                GatewayCommand::new(&home)
                    .env("HOME", &redirected)
                    .env("USERPROFILE", &redirected)
                    .env("HF_HOME", real_home().join(".cache").join("huggingface")),
            );
            assert!(stderr.contains("the real Hugging Face cache"), "{stderr}");
            assert!(!redirected.join(".runvil").exists());
            let finished = GatewayCommand::new(&home)
                .env("HOME", &redirected)
                .env("USERPROFILE", &redirected)
                .arg("--version")
                .run(TIMEOUT)
                .unwrap();
            assert!(finished.status.success(), "{}", finished.stderr);
        }
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_the_default_folders() {
        let home = TestHome::new("safeguard_refuses_the_default_folders").unwrap();
        let mut command = GatewayCommand::new(&home);
        for name in [
            "USERPROFILE",
            "HOME",
            "TMP",
            "TEMP",
            "TMPDIR",
            "LOCALAPPDATA",
            "APPDATA",
            "HF_HOME",
            "HF_HUB_CACHE",
        ] {
            if let Some(value) = real(name) {
                command = command.env(name, value);
            }
        }
        let stderr = expect_refusal(&home, command);
        assert!(stderr.contains("the real ~/.runvil"), "{stderr}");
        assert!(
            stderr.contains(&real_home().display().to_string()),
            "{stderr}"
        );
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_folders_the_settings_place_outside_the_temporary_folder() {
        let home = TestHome::new(
            "safeguard_refuses_folders_the_settings_place_outside_the_temporary_folder",
        )
        .unwrap();
        // `[local] cache_dir` naming the real ~/.runvil (S-2.16): refused once
        // the settings are read, before anything is made there.
        let real = real_home().join(".runvil");
        let settings = settings_path(&home);
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let cache_dir = real.display().to_string().replace('\\', "/");
        fs::write(
            &settings,
            format!(
                "config-version = 0\n\n[server]\napi_key = \"sg-key\"\n\n[local]\ncache_dir = \"{cache_dir}\"\n\n\
                 [hf]\nbase_url = \"{NO_HF}\"\n"
            ),
        )
        .unwrap();
        let finished = GatewayCommand::new(&home).run(REFUSAL_DEADLINE).unwrap();
        assert!(!finished.status.success());
        let log = fs::read_to_string(log_path(&home)).unwrap();
        assert!(
            log.contains("test safeguard: the llama.cpp folder"),
            "{log}"
        );
        assert!(log.contains("is in the real ~/.runvil"), "{log}");
        assert!(!discovery_path(&home).exists());
        home.remove().unwrap();
    }

    #[test]
    fn r41_3_s11_19_safeguard_refuses_a_chat_template_file_outside_the_temporary_folder() {
        let home = TestHome::new(
            "r41_3_s11_19_safeguard_refuses_a_chat_template_file_outside_the_temporary_folder",
        )
        .unwrap();
        // Only the model server reads it, but a test build still keeps it
        // inside the temporary folder: refused from the text alone, never
        // looked at.
        let template = real_home()
            .join(".runvil")
            .join("templates")
            .join("t.jinja");
        let written = template.display().to_string().replace('\\', "/");
        let model = home.root().join("m.gguf");
        let source = model.display().to_string().replace('\\', "/");
        let settings = settings_path(&home);
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(
            &settings,
            format!(
                "config-version = 0\n\n[server]\napi_key = \"sg-key\"\n\n[hf]\nbase_url = \"{NO_HF}\"\n\n\
                 [[local_model]]\nname = \"m\"\nsource = \"{source}\"\nchat_template_file = \"{written}\"\n"
            ),
        )
        .unwrap();
        let finished = GatewayCommand::new(&home).run(REFUSAL_DEADLINE).unwrap();
        assert!(!finished.status.success());
        let log = fs::read_to_string(log_path(&home)).unwrap();
        assert!(
            log.contains("test safeguard: the chat template file"),
            "{log}"
        );
        assert!(log.contains("is in the real ~/.runvil"), "{log}");
        assert!(!discovery_path(&home).exists());
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_a_relative_folder_leading_outside_the_temporary_folder() {
        let home = TestHome::new(
            "safeguard_refuses_a_relative_folder_leading_outside_the_temporary_folder",
        )
        .unwrap();
        // A relative `[local] model_storage_dir` is read from the settings
        // file's folder; enough `..` lead to the
        // drive's root, outside the temporary folder: refused from the text.
        let settings = settings_path(&home);
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let outside = format!("{}gateway-v2-outside", "../".repeat(64));
        fs::write(
            &settings,
            format!(
                "config-version = 0\n\n[server]\napi_key = \"sg-key\"\n\n[local]\nmodel_storage_dir = \"{outside}\"\n\n\
                 [hf]\nbase_url = \"{NO_HF}\"\n"
            ),
        )
        .unwrap();
        let finished = GatewayCommand::new(&home).run(REFUSAL_DEADLINE).unwrap();
        assert!(!finished.status.success());
        let log = fs::read_to_string(log_path(&home)).unwrap();
        assert!(log.contains("test safeguard: the models folder"), "{log}");
        assert!(!discovery_path(&home).exists());
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_a_settings_file_named_outside_the_temporary_folder() {
        let home =
            TestHome::new("safeguard_refuses_a_settings_file_named_outside_the_temporary_folder")
                .unwrap();
        // The real ~/.runvil's settings file, named two ways: refused from
        // the text alone, before anything is looked at (C-12.1, R-41).
        let real = real_home().join(".runvil").join("gateway.toml");
        let command = GatewayCommand::new(&home).arg("--config").arg(&real);
        let stderr = expect_refusal(&home, command);
        assert!(
            stderr.contains("the settings file named with --config"),
            "{stderr}"
        );
        assert!(stderr.contains("is in the real ~/.runvil"), "{stderr}");
        let command = GatewayCommand::new(&home).env("RUNVIL_GATEWAY_CONFIG", &real);
        let stderr = expect_refusal(&home, command);
        assert!(
            stderr.contains("the settings file named by RUNVIL_GATEWAY_CONFIG"),
            "{stderr}"
        );
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_the_real_home_folder_on_its_own() {
        let home = TestHome::new("safeguard_refuses_the_real_home_folder_on_its_own").unwrap();
        let temp_hub = home.home().join("hf").join("hub");
        let command = GatewayCommand::new(&home)
            .env("USERPROFILE", real_home())
            .env("HOME", real_home())
            .env("HF_HUB_CACHE", &temp_hub);
        let stderr = expect_refusal(&home, command);
        assert!(stderr.contains("the home folder"), "{stderr}");
        assert!(stderr.contains("is in the real ~/.runvil"), "{stderr}");
        assert!(stderr.contains("the settings file"), "{stderr}");
        assert!(!stderr.contains("Hugging Face cache"), "{stderr}");
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_the_real_hugging_face_hub_cache_on_its_own() {
        let home =
            TestHome::new("safeguard_refuses_the_real_hugging_face_hub_cache_on_its_own").unwrap();
        let hub = real_hf_hub();
        let stderr = expect_refusal(&home, GatewayCommand::new(&home).env("HF_HUB_CACHE", &hub));
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        assert!(stderr.contains("the Hugging Face cache"), "{stderr}");
        assert!(stderr.contains(&hub.display().to_string()), "{stderr}");
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_the_real_hugging_face_home_on_its_own() {
        let home =
            TestHome::new("safeguard_refuses_the_real_hugging_face_home_on_its_own").unwrap();
        let hf_home = real_hf_home();
        let stderr = expect_refusal(&home, GatewayCommand::new(&home).env("HF_HOME", &hf_home));
        // The cache in it, and the folder itself as the base of the cache
        // sizes' Hugging Face folders (S-19.33).
        assert_eq!(stderr.lines().count(), 2, "{stderr}");
        for line in stderr.lines() {
            assert!(line.contains(&hf_home.display().to_string()), "{line}");
        }
        home.remove().unwrap();
    }

    #[test]
    fn safeguard_refuses_in_a_separately_started_executable() {
        // Started directly, with the test process's own environment, as a user
        // would start it: not through the harness at all.
        let mut child = Command::new(gateway_exe().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + REFUSAL_DEADLINE;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("the separately started Gateway kept running");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut stderr = String::new();
        std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut stderr).unwrap();
        assert!(!status.success(), "{stderr}");
        assert!(stderr.starts_with("test safeguard: "), "{stderr}");
    }

    #[test]
    fn harness_refuses_to_start_a_gateway_with_a_real_folder() {
        let home = TestHome::new("harness_refuses_to_start_a_gateway_with_a_real_folder").unwrap();
        let home_variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let temp_variable = if cfg!(windows) { "TMP" } else { "TMPDIR" };
        for (name, value) in [
            (home_variable, real_home()),
            ("HF_HUB_CACHE", real_hf_hub()),
            ("HF_HOME", real_hf_home()),
            (temp_variable, std::env::temp_dir()),
            (
                home_variable,
                home.root().join("home").join("..").join("..").join("x"),
            ),
        ] {
            let error = GatewayCommand::new(&home)
                .env(name, &value)
                .run(REFUSAL_DEADLINE)
                .unwrap_err();
            assert!(
                matches!(error, HarnessError::Outside { .. }),
                "{name}={}: {error}",
                value.display()
            );
        }
        home.remove().unwrap();
    }

    #[test]
    fn harness_gives_each_test_its_own_folder_and_removes_it() {
        let name = "harness_gives_each_test_its_own_folder_and_removes_it";
        let first = TestHome::new(name).unwrap();
        let second = TestHome::new(name).unwrap();
        assert_ne!(first.root(), second.root());
        let pid = std::process::id().to_string();
        for home in [&first, &second] {
            let folder = home
                .root()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(folder.contains(name) && folder.contains(&pid), "{folder}");
            assert!(home.root().starts_with(std::env::temp_dir()));
        }
        let roots = [first.root().to_path_buf(), second.root().to_path_buf()];
        std::fs::write(first.home().join("file"), "x").unwrap();
        first.remove().unwrap();
        second.remove().unwrap();
        assert!(roots.iter().all(|root| !root.exists()));
    }

    #[test]
    fn harness_environment_clears_real_variables_and_stays_inside() {
        let home =
            TestHome::new("harness_environment_clears_real_variables_and_stays_inside").unwrap();
        let vars = GatewayCommand::new(&home).environment();
        for (key, _) in &vars {
            let key = key.to_string_lossy();
            assert!(
                !CLEARED.iter().any(|name| name.eq_ignore_ascii_case(&key)),
                "{key} is passed on"
            );
        }
        for place in gateway_places(&vars) {
            assert!(
                place.path.starts_with(home.root()),
                "{} {}",
                place.name,
                place.path.display()
            );
        }
        home.remove().unwrap();
    }
}
