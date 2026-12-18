//! The computer and its cards, `GET /admin/system`, from outside: what it
//! reports with the key and with the sign-in cookie, and the cards the fake
//! llama-server's device list gives (S-12.1, S-12.6, S-12.9, S-12.10,
//! C-8.5).

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use gateway_conformance::discovery::{Discovery, start_live};
    use gateway_conformance::http::request;
    use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe};
    use gateway_fakes::llama::{self, Control, Mode};
    use serde_json::{Value, json};

    /// How long start-up may take to find the fake llama-server.
    const FOUND_LIMIT: Duration = Duration::from_secs(30);

    fn finish(home: TestHome, gateway: RunningGateway) {
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    /// `GET /admin/system` with `headers`; its status and JSON body.
    fn system(found: &Discovery, headers: &[&str]) -> (u16, Value) {
        let answer = request(found.port, "GET", "/admin/system", headers).unwrap();
        if answer.status == 200 {
            assert_eq!(answer.header("content-type"), Some("application/json"));
        }
        (answer.status, answer.json().unwrap())
    }

    fn with_key(found: &Discovery) -> Value {
        let (status, body) = system(found, &[&found.bearer()]);
        assert_eq!(status, 200, "{body}");
        body
    }

    /// The sign-in cookie `/auth` sets, as a `Cookie` header.
    fn cookie(found: &Discovery) -> String {
        let answer = request(
            found.port,
            "GET",
            &format!("/auth?key={}", found.api_key),
            &[],
        )
        .unwrap();
        assert_eq!(answer.status, 302);
        let set = answer.header("set-cookie").unwrap();
        format!("Cookie: {}", set.split(';').next().unwrap())
    }

    /// A home whose Gateway finds the fake llama-server, in a folder that
    /// also holds `libraries`, told by `control`; its state folder.
    fn with_fake(
        test: &str,
        control: &Control,
        libraries: &[&str],
    ) -> (TestHome, RunningGateway, Discovery, PathBuf) {
        let home = TestHome::new(test).unwrap();
        let bin = home.root().join("llama-bin");
        let state = home.root().join("llama-state");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&state).unwrap();
        let program =
            llama::install(&fake_exe("fake-llama-server").unwrap(), &bin, &state).unwrap();
        for library in libraries {
            fs::write(bin.join(library), b"not a real library").unwrap();
        }
        llama::write_control(&state, control).unwrap();
        let command = GatewayCommand::new(&home).env("RUNVIL_LLAMA_SERVER", program);
        let (gateway, found) = start_live(&home, command).unwrap();
        (home, gateway, found, state)
    }

    /// Asks until `done` holds for the answer; the answer then.
    fn until(found: &Discovery, done: impl Fn(&Value) -> bool) -> Value {
        let started = Instant::now();
        loop {
            let body = with_key(found);
            if done(&body) {
                return body;
            }
            assert!(started.elapsed() < FOUND_LIMIT, "never: {body}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// How many times the fake was asked for its device list.
    fn device_lists(state: &std::path::Path) -> usize {
        llama::runs(state)
            .unwrap_or_default()
            .iter()
            .filter(|run| run.args.mode == Mode::ListDevices)
            .count()
    }

    #[test]
    fn s12_10_c8_5_the_computers_report_with_the_key_and_with_the_cookie() {
        let test = "s12_10_c8_5_the_computers_report_with_the_key_and_with_the_cookie";
        let home = TestHome::new(test).unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();

        let (status, refused) = system(&found, &[]);
        assert_eq!(status, 401, "{refused}");
        assert_eq!(refused["error"]["code"], json!("unauthorized"));

        let body = with_key(&found);
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "cpu",
                "disk",
                "gpu_backend",
                "gpu_note",
                "gpu_source",
                "gpus",
                "hub",
                "ram"
            ]
        );
        let logical = body["cpu"]["logical_cores"].as_u64().unwrap();
        assert!(logical >= 1, "{body}");
        #[cfg(any(windows, target_os = "linux"))]
        {
            let physical = body["cpu"]["physical_cores"].as_u64().unwrap();
            assert!(physical >= 1 && physical <= logical, "{body}");
            let total = body["ram"]["total_bytes"].as_u64().unwrap();
            let free = body["ram"]["free_bytes"].as_u64().unwrap();
            assert!(total > 0 && free <= total, "{body}");
            let disk = &body["disk"];
            assert_eq!(disk["path"], json!(""), "key holders see no folder (S-3.9)");
            let total_gb = disk["total_gb"].as_f64().unwrap();
            let free_gb = disk["free_gb"].as_f64().unwrap();
            let used = disk["percent_used"].as_f64().unwrap();
            assert!(total_gb > 0.0 && free_gb <= total_gb, "{body}");
            assert!((0.0..=100.0).contains(&used), "{body}");
            for value in [total_gb * 100.0, free_gb * 100.0, used * 10.0] {
                assert!((value - value.round()).abs() < 1e-6, "{body}");
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        assert!(
            body["disk"]["path"].is_null(),
            "no disk path reading on this platform yet: {body}"
        );
        // No model server program: no cards, and no tool asked.
        assert_eq!(body["gpu_backend"], json!("unknown"));
        assert_eq!(body["gpu_source"], json!("none"));
        assert_eq!(body["gpu_note"], json!(null));
        assert_eq!(body["gpus"], json!([]));
        assert_eq!(body["hub"], json!("huggingface"));

        // The sign-in cookie sees the located folder: inside the test home.
        let cookie = cookie(&found);
        let (status, signed_in) = system(&found, &[&cookie, "Sec-Fetch-Site: same-origin"]);
        assert_eq!(status, 200, "{signed_in}");
        #[cfg(any(windows, target_os = "linux"))]
        {
            let path = signed_in["disk"]["path"].as_str().unwrap().to_lowercase();
            let inside = home.home().to_string_lossy().to_lowercase();
            assert!(path.starts_with(&inside), "{path} is in {inside}");
        }
        finish(home, gateway);
    }

    #[test]
    fn s12_1_s12_6_s12_9_the_cards_come_from_the_device_list_detected_at_most_5_seconds_before() {
        let control = Control {
            devices: Some(
                "ggml_vulkan: Found 2 Vulkan devices:\n\
                 Available devices:\n  \
                 Vulkan0: Intel(R) Arc(TM) 140V GPU (16GB) (18432 MiB, 17000 MiB free)\n  \
                 Vulkan1: NVIDIA GeForce RTX 4060 (8188 MiB, 9000 MiB free)\n"
                    .to_owned(),
            ),
            ..Control::default()
        };
        let (home, gateway, found, state) = with_fake(
            "s12_1_s12_6_s12_9_the_cards_come_from_the_device_list",
            &control,
            &["ggml-base.dll", "ggml-vulkan.dll"],
        );
        let body = until(&found, |body| body["gpu_source"] == json!("list-devices"));
        assert_eq!(body["gpu_backend"], json!("vulkan"));
        assert_eq!(body["gpu_note"], json!(null));
        let mib = 1024 * 1024_u64;
        assert_eq!(
            body["gpus"],
            json!([
                {"index": 0, "device": "Vulkan0", "vendor": "intel", "backend": "vulkan",
                 "name": "Intel(R) Arc(TM) 140V GPU (16GB)", "total_bytes": 18432 * mib,
                 "free_bytes": 17000 * mib, "integrated": null},
                {"index": 1, "device": "Vulkan1", "vendor": "nvidia", "backend": "vulkan",
                 "name": "NVIDIA GeForce RTX 4060", "total_bytes": 8188 * mib,
                 "free_bytes": 8188 * mib, "integrated": null}
            ])
        );
        // A detection at most 5 seconds old is used again (S-12.9).
        assert_eq!(device_lists(&state), 1);
        with_key(&found);
        assert_eq!(device_lists(&state), 1);
        std::thread::sleep(Duration::from_millis(5_500));
        with_key(&found);
        assert_eq!(device_lists(&state), 2);
        finish(home, gateway);
    }

    #[test]
    fn s12_6_s12_10_a_failing_device_list_gives_no_cards_and_says_why() {
        let control = Control {
            devices: Some("no devices today".to_owned()),
            list_devices_exit_code: 3,
            ..Control::default()
        };
        let (home, gateway, found, _) = with_fake(
            "s12_6_s12_10_a_failing_device_list_gives_no_cards_and_says_why",
            &control,
            &[],
        );
        let body = until(&found, |body| !body["gpu_note"].is_null());
        assert_eq!(body["gpu_backend"], json!("unknown"));
        assert_eq!(body["gpu_source"], json!("none"));
        assert_eq!(body["gpus"], json!([]));
        let note = body["gpu_note"].as_str().unwrap();
        assert!(
            note.starts_with("llama-server --list-devices failed (")
                && note.ends_with("no devices today"),
            "{note}"
        );
        finish(home, gateway);
    }

    #[test]
    fn s12_9_s12_10_a_slow_device_list_never_holds_up_the_report_and_runs_once() {
        // Longer than a request waits for it, shorter than its 30 s limit.
        let control = Control {
            list_devices_delay_ms: 20_000,
            ..Control::default()
        };
        let (home, gateway, found, state) = with_fake(
            "s12_9_s12_10_a_slow_device_list_never_holds_up_the_report",
            &control,
            &[],
        );
        // Workshop waits 30 s for an answer's head (C-8.4); each answer
        // comes well within it, with the computer's own readings.
        let started = Instant::now();
        let mut waiting = None;
        while waiting.is_none() {
            let asked = Instant::now();
            let body = with_key(&found);
            assert!(
                asked.elapsed() < Duration::from_secs(9),
                "{:?}",
                asked.elapsed()
            );
            #[cfg(any(windows, target_os = "linux"))]
            assert!(body["ram"]["total_bytes"].as_u64().unwrap() > 0, "{body}");
            if body["gpu_note"] == json!("llama-server --list-devices has not answered yet") {
                assert_eq!(body["gpus"], json!([]));
                assert_eq!(body["gpu_source"], json!("none"));
                waiting = Some(body);
            }
            assert!(started.elapsed() < FOUND_LIMIT, "no detection under way");
        }
        // Later and dropped requests share the one detection under way.
        drop(request(
            found.port,
            "GET",
            "/admin/system",
            &[&found.bearer()],
        ));
        let body = until(&found, |body| body["gpu_source"] == json!("list-devices"));
        assert_eq!(body["gpus"][0]["device"], json!("Vulkan0"));
        assert_eq!(device_lists(&state), 1, "one detection for every request");
        // Its age counts from when it ended (S-12.9).
        with_key(&found);
        assert_eq!(device_lists(&state), 1);
        finish(home, gateway);
    }
}
