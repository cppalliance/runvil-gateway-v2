//! Handing the owner the Settings page: `--print-url` and `--browser` on a
//! launch that serves, and a second launch beside a live Gateway (C-3.5,
//! C-3.6, C-8.3).
//!
//! No test opens a browser: test builds of the Gateway (the test safeguard,
//! R-41) add each URL they would open as a line to
//! `<home>/.runvil/gateway-v2/test-opened-urls.txt` instead, which these
//! tests read.

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::thread;
    use std::time::{Duration, Instant};

    use gateway_conformance::discovery::{
        Discovery, LIVE_TIMEOUT, discovery_path, log_path, run_dir, start_live, try_lock_file,
    };
    use gateway_conformance::http::request;
    use gateway_conformance::{GatewayCommand, TestHome};

    /// For a second launch: its wait for a live Gateway and more.
    const EXIT_TIMEOUT: Duration = Duration::from_secs(60);

    /// Waits until the log holds `text`: the Gateway hands over its
    /// Settings page just after `gateway.json` goes live (S-1.1 step 5).
    fn wait_for_log(home: &TestHome, text: &str) {
        let deadline = Instant::now() + LIVE_TIMEOUT;
        loop {
            let log = fs::read_to_string(log_path(home)).unwrap_or_default();
            if log.contains(text) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the log never said {text:?}:
{log}"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }

    /// Where a test build records the URLs it would have opened.
    fn opened_path(home: &TestHome) -> PathBuf {
        home.home().join(".runvil").join("test-opened-urls.txt")
    }

    /// The URLs recorded as opened, one per line.
    fn opened(home: &TestHome) -> Vec<String> {
        fs::read_to_string(opened_path(home))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The Settings URL of the Gateway `found` names (C-8.3).
    fn settings_url(found: &Discovery) -> String {
        format!("http://127.0.0.1:{}/auth?key={}", found.port, found.api_key)
    }

    /// The lines of `output` that are the Settings URL.
    fn url_lines(output: &str, found: &Discovery) -> usize {
        output
            .lines()
            .filter(|line| line.trim_end() == settings_url(found))
            .count()
    }

    /// Checks `url` signs a browser in: 302 to the page with the cookie.
    fn signs_in(found: &Discovery, url: &str) {
        let prefix = format!("http://127.0.0.1:{}/", found.port);
        let path = format!("/{}", url.strip_prefix(&prefix).unwrap());
        let answer = request(found.port, "GET", &path, &[]).unwrap();
        assert_eq!(answer.status, 302, "{}", answer.text());
        assert_eq!(answer.header("location"), Some("/config/"));
        assert!(
            answer
                .header("set-cookie")
                .unwrap()
                .starts_with("runvil-gateway-session=")
        );
    }

    #[test]
    fn c3_6_print_url_prints_the_settings_url_once_bound() {
        let home = TestHome::new("c3_6_print_url_prints_the_settings_url_once_bound").unwrap();
        let command = GatewayCommand::new(&home).arg("--print-url");
        let (gateway, found) = start_live(&home, command).unwrap();
        wait_for_log(&home, "printed the Settings URL on standard output");
        signs_in(&found, &settings_url(&found));
        let finished = gateway.kill().unwrap();
        assert_eq!(
            url_lines(&finished.stdout, &found),
            1,
            "{}",
            finished.stdout
        );
        assert!(opened(&home).is_empty());
        home.remove().unwrap();
    }

    #[test]
    fn c3_6_browser_opens_the_settings_page_once_bound() {
        let home = TestHome::new("c3_6_browser_opens_the_settings_page_once_bound").unwrap();
        let command = GatewayCommand::new(&home).arg("--browser");
        let (gateway, found) = start_live(&home, command).unwrap();
        wait_for_log(&home, "opened the Settings page in the default browser");
        assert_eq!(opened(&home), [settings_url(&found)]);
        signs_in(&found, &settings_url(&found));
        let finished = gateway.kill().unwrap();
        assert_eq!(url_lines(&finished.stdout, &found), 0);
        home.remove().unwrap();
    }

    #[test]
    fn c3_6_login_never_opens_a_browser_and_a_bare_launch_neither() {
        let home =
            TestHome::new("c3_6_login_never_opens_a_browser_and_a_bare_launch_neither").unwrap();
        let command = GatewayCommand::new(&home).arg("--browser").arg("--login");
        let (gateway, found) = start_live(&home, command).unwrap();
        wait_for_log(
            &home,
            "launched with --login: the Settings page is not opened",
        );
        let finished = gateway.kill().unwrap();
        assert!(opened(&home).is_empty());
        assert_eq!(url_lines(&finished.stdout, &found), 0);
        fs::remove_file(home.home().join(".runvil").join("run").join("gateway.json")).unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let finished = gateway.kill().unwrap();
        assert!(opened(&home).is_empty());
        assert_eq!(url_lines(&finished.stdout, &found), 0);
        home.remove().unwrap();
    }

    #[test]
    fn c3_5_a_second_launch_opens_the_running_gateways_page_signed_in() {
        let home = TestHome::new("c3_5_a_second_launch_opens_the_running_gateways_page_signed_in")
            .unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        assert!(opened(&home).is_empty());
        // As Workshop or a double-click launches it: no arguments.
        let finished = GatewayCommand::new(&home)
            .like_workshop()
            .run(EXIT_TIMEOUT)
            .unwrap();
        assert!(finished.status.success());
        let urls = opened(&home);
        assert_eq!(urls, [settings_url(&found)]);
        signs_in(&found, &urls[0]);
        // `--browser` does the same.
        let finished = GatewayCommand::new(&home)
            .arg("--browser")
            .run(EXIT_TIMEOUT)
            .unwrap();
        assert!(finished.status.success());
        assert_eq!(opened(&home).len(), 2);
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    /// The programs and arguments a release build would have started to
    /// open each URL: a line each, the parts separated by tabs.
    fn opened_commands(home: &TestHome) -> Vec<Vec<String>> {
        let path = home.home().join(".runvil").join("test-opened-commands.txt");
        fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }

    /// Checks `command` opens `url` in the default browser: Windows' own
    /// `rundll32.exe` in the System32 folder, asked to hand the whole URL,
    /// as one argument, to the URL's own program (the default browser); on
    /// macOS `open` with the URL as one argument; elsewhere `xdg-open`.
    fn opens_in_the_browser(command: &[String], url: &str) {
        #[cfg(windows)]
        {
            let root = std::env::var_os("SystemRoot").unwrap();
            let rundll32 = PathBuf::from(root)
                .join("System32")
                .join("rundll32.exe")
                .to_string_lossy()
                .to_lowercase();
            assert_eq!(command.len(), 3, "{command:?}");
            assert_eq!(command[0].to_lowercase(), rundll32, "{command:?}");
            assert_eq!(command[1], "url.dll,FileProtocolHandler", "{command:?}");
            assert_eq!(command[2], url, "{command:?}");
        }
        #[cfg(target_os = "macos")]
        {
            assert_eq!(command.len(), 2, "{command:?}");
            assert_eq!(command[0], "/usr/bin/open", "{command:?}");
            assert_eq!(command[1], url, "{command:?}");
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert_eq!(command.len(), 2, "{command:?}");
            let trusted = [
                "/usr/bin/xdg-open",
                "/bin/xdg-open",
                "/run/current-system/sw/bin/xdg-open",
            ];
            assert!(trusted.contains(&command[0].as_str()), "{command:?}");
            assert!(
                std::path::Path::new(&command[0]).is_absolute(),
                "{command:?}"
            );
            assert_eq!(command[1], url, "{command:?}");
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = (command, url);
        }
    }

    /// The owner's bug of 2026-11-21: a double-click beside a running
    /// Gateway opened File Explorer at a folder instead of the page.
    #[test]
    fn c3_5_c3_6_c8_3_the_page_opens_in_the_default_browser_not_explorer() {
        let home =
            TestHome::new("c3_5_c3_6_c8_3_the_page_opens_in_the_default_browser_not_explorer")
                .unwrap();
        let command = GatewayCommand::new(&home).arg("--browser");
        let (gateway, found) = start_live(&home, command).unwrap();
        wait_for_log(&home, "opened the Settings page in the default browser");
        // As a double-click launches it: no arguments.
        let finished = GatewayCommand::new(&home)
            .like_workshop()
            .run(EXIT_TIMEOUT)
            .unwrap();
        assert!(finished.status.success());
        let commands = opened_commands(&home);
        assert_eq!(commands.len(), 2, "{commands:?}");
        for command in &commands {
            opens_in_the_browser(command, &settings_url(&found));
        }
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn c3_5_a_launch_that_waited_for_a_starting_gateway_opens_nothing() {
        let home = TestHome::new("c3_5_a_launch_that_waited_for_a_starting_gateway_opens_nothing")
            .unwrap();
        // A live Gateway in another home stands for this home's Gateway once
        // it has finished starting.
        let other = TestHome::new("c3_5_waited_other").unwrap();
        let (gateway, found) = start_live(&other, GatewayCommand::new(&other)).unwrap();
        // This home's Gateway is starting: its lock is held, and there is no
        // live gateway.json yet.
        let held = try_lock_file(&run_dir(&home).join("gateway.instance.lock"))
            .unwrap()
            .unwrap();
        // With no arguments, as Workshop or a double-click launches it, while
        // that one starts; its output collected, as a waiting launch writes
        // to standard error only (S-1.1, D-105).
        let launch = GatewayCommand::new(&home).spawn().unwrap();
        let deadline = Instant::now() + LIVE_TIMEOUT;
        while !launch.stderr_so_far().contains("waiting up to 30 seconds") {
            assert!(Instant::now() < deadline, "{}", launch.stderr_so_far());
            thread::sleep(Duration::from_millis(25));
        }
        // The starting Gateway goes live.
        fs::write(discovery_path(&home), &found.bytes).unwrap();
        let finished = launch.wait(EXIT_TIMEOUT).unwrap();
        drop(held);
        assert!(finished.status.success());
        assert!(opened(&home).is_empty(), "{:?}", opened(&home));
        gateway.kill().unwrap();
        home.remove().unwrap();
        other.remove().unwrap();
    }

    #[test]
    fn c3_5_a_second_launch_with_print_url_prints_the_running_gateways_url() {
        let home =
            TestHome::new("c3_5_a_second_launch_with_print_url_prints_the_running_gateways_url")
                .unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let finished = GatewayCommand::new(&home)
            .arg("--print-url")
            .run(EXIT_TIMEOUT)
            .unwrap();
        assert!(finished.status.success());
        assert_eq!(
            url_lines(&finished.stdout, &found),
            1,
            "{}",
            finished.stdout
        );
        assert!(opened(&home).is_empty());
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn c3_5_a_second_launch_at_login_does_nothing() {
        let home = TestHome::new("c3_5_a_second_launch_at_login_does_nothing").unwrap();
        let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let finished = GatewayCommand::new(&home)
            .arg("--login")
            .run(EXIT_TIMEOUT)
            .unwrap();
        assert!(finished.status.success());
        assert_eq!(url_lines(&finished.stdout, &found), 0);
        assert!(opened(&home).is_empty());
        let now = request(found.port, "GET", "/health", &[]).unwrap();
        assert_eq!(now.status, 200);
        gateway.kill().unwrap();
        home.remove().unwrap();
    }
}
