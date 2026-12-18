//! Being found: the run folder, `gateway.json`, the executable's name and
//! the two locks (C-1.1, C-1.2, C-3.1, C-3.3, C-3.4, C-13.3).

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fs;

    use gateway_conformance::discovery::{
        LOCK_RELEASE_TIMEOUT, discovery_path, lock_file_within, run_dir, settings_path, start_live,
        try_lock_file,
    };
    use gateway_conformance::http::request;
    use gateway_conformance::{GatewayCommand, NO_HF, TestHome, gateway_exe};

    /// The civil date and time of `epoch` (Unix seconds, UTC), written as
    /// RFC 3339 with `Z`.
    fn rfc3339(epoch: u64) -> String {
        let days = i64::try_from(epoch / 86_400).unwrap();
        let seconds = epoch % 86_400;
        // Howard Hinnant's days-to-civil algorithm.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let day_of_era = z.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_index + 2) / 5 + 1;
        let month = if month_index < 10 {
            month_index + 3
        } else {
            month_index - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }

    /// `major.minor.patch` of a version, a leading `v` and a `-` or `+`
    /// suffix tolerated (C-13.3).
    fn version_numbers(version: &str) -> Vec<u64> {
        let version = version.strip_prefix('v').unwrap_or(version);
        let core = version.split(['-', '+']).next().unwrap();
        core.split('.').map(|part| part.parse().unwrap()).collect()
    }

    #[test]
    fn rfc3339_helper_matches_known_instants() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_757_000_000), "2025-09-04T15:33:20Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn c1_1_c1_2_c13_3_first_start_publishes_a_valid_gateway_json() {
        let home =
            TestHome::new("c1_1_c1_2_c13_3_first_start_publishes_a_valid_gateway_json").unwrap();
        assert!(!run_dir(&home).exists());
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        assert!(run_dir(&home).is_dir());
        // UTF-8 JSON with no byte-order mark.
        assert_eq!(found.bytes.first(), Some(&b'{'), "{:?}", found.bytes);
        assert_ne!(found.port, 0);
        assert!(!found.api_key.is_empty());
        assert!(!found.api_key.contains(['\r', '\n']));
        assert_eq!(found.pid, gateway.id());
        assert_ne!(found.epoch, 0);
        assert_eq!(found.started_at, rfc3339(found.epoch));
        assert_eq!(found.version, "0.4.0-dev");
        assert!(version_numbers(&found.version) >= vec![0, 3, 1]);
        // The port answers, and the key is the one that opens keyed routes.
        let answer = request(found.port, "GET", "/v1/models", &[&found.bearer()]).unwrap();
        assert_eq!(answer.status, 200, "{}", answer.text());
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn c3_1_the_executable_is_named_runvil_gateway() {
        let exe = gateway_exe().unwrap();
        let expected = if cfg!(windows) {
            "runvil-gateway.exe"
        } else {
            "runvil-gateway"
        };
        assert_eq!(exe.file_name().unwrap(), expected);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&exe).unwrap().permissions().mode();
            assert_ne!(
                mode & 0o111,
                0,
                "{} has no execute bit (mode {mode:o})",
                exe.display()
            );
        }
    }

    #[test]
    fn c3_3_the_instance_lock_is_held_while_serving_and_freed_when_killed() {
        let home =
            TestHome::new("c3_3_the_instance_lock_is_held_while_serving_and_freed_when_killed")
                .unwrap();
        let (gateway, _) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let lock = run_dir(&home).join("gateway.instance.lock");
        assert!(try_lock_file(&lock).unwrap().is_none(), "the lock was free");
        gateway.kill().unwrap();
        let taken = lock_file_within(&lock, LOCK_RELEASE_TIMEOUT).unwrap();
        assert!(
            taken.is_some(),
            "the lock stayed held after the process died"
        );
        drop(taken);
        home.remove().unwrap();
    }

    #[test]
    fn c3_4_comes_up_while_the_launch_lock_is_held() {
        let home = TestHome::new("c3_4_comes_up_while_the_launch_lock_is_held").unwrap();
        let launch_lock = run_dir(&home).join("gateway.json.lock");
        let held = try_lock_file(&launch_lock).unwrap().unwrap();
        let (gateway, found) =
            start_live(&home, GatewayCommand::new(&home).like_workshop()).unwrap();
        assert_eq!(found.pid, gateway.id());
        // The Gateway never took it: it is still ours alone.
        assert!(try_lock_file(&launch_lock).unwrap().is_none());
        gateway.kill().unwrap();
        drop(held);
        home.remove().unwrap();
    }

    #[test]
    fn s2_15_the_first_run_key_is_saved_and_kept_across_restarts() {
        let home =
            TestHome::new("s2_15_the_first_run_key_is_saved_and_kept_across_restarts").unwrap();
        let (gateway, first) = start_live(&home, GatewayCommand::new(&home).first_run()).unwrap();
        gateway.kill().unwrap();
        let settings = fs::read_to_string(settings_path(&home)).unwrap();
        // The first-run profile loads the MVP's model (PLAN.md) and names
        // the recommended speech models: test builds never read the real
        // registry, so the installer's choice is "absent" (C-3.11, S-23.3).
        assert!(
            settings.contains(
                "models = [\"Qwen/Qwen3-4B-GGUF:Q4_K_M\", \"whisper-base-en\", \"whisper-small-en\"]"
            ),
            "{settings}"
        );
        assert_eq!(settings.matches("[[stt_model]]\n").count(), 2, "{settings}");
        // At a 32,768-token context with 8-bit conversation memory (PLAN.md,
        // the owner's decision of 2026-11-19).
        assert!(
            settings
                .contains("context = 32768\ncache_type_k = \"q8_0\"\ncache_type_v = \"q8_0\"\n"),
            "{settings}"
        );
        assert_eq!(first.api_key.len(), 64, "{}", first.api_key);
        assert!(
            first
                .api_key
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{}",
            first.api_key
        );
        assert!(
            settings.contains(&format!("api_key = \"{}\"", first.api_key)),
            "{settings}"
        );
        assert!(settings.contains("bind = \"127.0.0.1:0\""), "{settings}");
        assert!(settings.contains("name = \"default\""), "{settings}");
        // The first Gateway has exited; Windows may free its lock a moment later.
        let lock = run_dir(&home).join("gateway.instance.lock");
        drop(
            lock_file_within(&lock, LOCK_RELEASE_TIMEOUT)
                .unwrap()
                .unwrap(),
        );
        // The harness starts a Gateway only with a Hugging Face address on
        // this computer, so the restart gets one added to the file.
        let settings = format!("{settings}\n[hf]\nbase_url = \"{NO_HF}\"\n");
        fs::write(settings_path(&home), &settings).unwrap();
        let (gateway, second) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        assert_eq!(second.api_key, first.api_key);
        assert_eq!(fs::read_to_string(settings_path(&home)).unwrap(), settings);
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn s2_15_an_existing_settings_file_is_used_and_never_overwritten() {
        let home =
            TestHome::new("s2_15_an_existing_settings_file_is_used_and_never_overwritten").unwrap();
        let path = settings_path(&home);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = "config-version = 0\n\n[server]\napi_key = \"chosen-by-hand\"\n\n\
                    [hf]\nbase_url = \"http://127.0.0.1:0\"\n";
        fs::write(&path, text).unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        assert_eq!(found.api_key, "chosen-by-hand");
        gateway.kill().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        assert!(discovery_path(&home).exists());
        home.remove().unwrap();
    }
}
