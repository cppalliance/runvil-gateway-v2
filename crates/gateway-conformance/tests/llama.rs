//! Finding llama-server and the automatic llama.cpp install (S-1.4, S-13),
//! checked from outside: the built Gateway, the fake GitHub serving release
//! `b12503` with the fake llama-server in its Vulkan and processor build
//! files, and the files and log the Gateway leaves. The automatic choice
//! between those two depends on this computer's graphics, so either is
//! accepted here; the choosing rules are tested inside the Gateway
//! (OVERNIGHT-DECISIONS.md 175).

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use gateway_conformance::discovery::{Discovery, log_path, start_live};
    use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe};
    use gateway_fakes::github::{self, Asset, GithubConfig, Release};
    use gateway_fakes::llama::{self, Control};
    use gateway_fakes::record::{self, RequestRecord};
    use gateway_fakes::rule::Rule;
    use gateway_fakes::{FakeServer, sha256_hex};
    use serde_json::Value;

    pub(super) const TAG: &str = "b12503";
    /// The release list's path (S-13.8).
    pub(super) const LIST_PATH: &str = "/repos/ggml-org/llama.cpp/releases";
    /// The start of every release file's download path.
    pub(super) const DOWNLOADS: &str = "/ggml-org/llama.cpp/releases/download/";
    /// The builds the fake serves, both holding the fake llama-server.
    pub(super) const SERVED: [&str; 2] = ["vulkan", "cpu"];

    /// The build file of release `tag` for `backend` on this computer:
    /// a Windows x64 zip on Windows, an Ubuntu x64 `.tar.gz` on Linux.
    pub(super) fn build_asset(tag: &str, backend: &str) -> String {
        if cfg!(windows) {
            format!("llama-{tag}-bin-win-{backend}-x64.zip")
        } else {
            let part = if backend == "cpu" {
                "ubuntu-x64".to_owned()
            } else {
                format!("ubuntu-{backend}-x64")
            };
            format!("llama-{tag}-bin-{part}.tar.gz")
        }
    }

    /// The build file of release `TAG` for `backend`.
    pub(super) fn asset_name(backend: &str) -> String {
        build_asset(TAG, backend)
    }

    /// The file name of a release archive on this computer.
    pub(super) fn build_file() -> &'static str {
        if cfg!(windows) {
            "build.zip"
        } else {
            "build.tar.gz"
        }
    }

    /// A file name with `stem` and this computer's archive ending.
    pub(super) fn archive_file(stem: &str) -> String {
        if cfg!(windows) {
            format!("{stem}.zip")
        } else {
            format!("{stem}.tar.gz")
        }
    }

    /// This computer as llama.cpp's build messages name it.
    pub(super) fn platform_phrase() -> &'static str {
        if cfg!(windows) {
            "windows x86_64"
        } else {
            "linux x86_64"
        }
    }

    /// An exit status as the platform displays it in log messages.
    pub(super) fn exit_phrase(code: u8) -> String {
        if cfg!(windows) {
            format!("exit code: {code}")
        } else {
            format!("exit status: {code}")
        }
    }

    /// The CUDA build and runtime archive names of `tag` for driver-major
    /// `version`, as llama.cpp publishes them on this computer.
    pub(super) fn cuda_names(tag: &str, version: &str) -> (String, String) {
        if cfg!(windows) {
            (
                format!("llama-{tag}-bin-win-cuda-{version}-x64.zip"),
                format!("cudart-llama-bin-win-cuda-{version}-x64.zip"),
            )
        } else {
            (
                format!("llama-{tag}-bin-ubuntu-cuda-{version}-x64.tar.gz"),
                format!("cudart-llama-{tag}-bin-ubuntu-cuda-{version}-x64.tar.gz"),
            )
        }
    }

    /// Names of the CUDA runtime and BLAS library files in a runtime archive
    /// on this computer.
    pub(super) fn cuda_libraries() -> [&'static str; 2] {
        if cfg!(windows) {
            ["cudart64_12.dll", "cublas64_12.dll"]
        } else {
            ["libcudart.so.12", "libcublas.so.12"]
        }
    }

    /// The backend the install chose, from its log line (one of [`SERVED`]).
    pub(super) fn chosen(log: &str) -> String {
        chosen_for(log, TAG)
    }

    /// [`chosen`], for release `tag`.
    pub(super) fn chosen_for(log: &str, tag: &str) -> String {
        let start = format!("llama.cpp {tag} (");
        let at = log
            .find(&start)
            .unwrap_or_else(|| panic!("no {start:?} in:\n{log}"))
            + start.len();
        let backend = log[at..].split(' ').next().unwrap_or_default().to_owned();
        assert!(SERVED.contains(&backend.as_str()), "{backend}");
        backend
    }
    /// How long the background work may take.
    pub(super) const BACKGROUND: Duration = Duration::from_secs(90);

    /// The state folder `<home>/.runvil`, which holds `llama.cpp` (S-2.16).
    pub(super) fn own(home: &TestHome) -> PathBuf {
        home.home().join(".runvil")
    }

    /// The fake llama-server's state folder.
    pub(super) fn state(home: &TestHome) -> PathBuf {
        home.root().join("llama-state")
    }

    /// The fake GitHub's folder.
    pub(super) fn github_root(home: &TestHome) -> PathBuf {
        home.root().join("github")
    }

    /// A test home with the fake GitHub serving release `b12503`, whose
    /// Vulkan and processor build files hold the fake llama-server; `asset`
    /// adjusts each file. Also the build file's bytes.
    pub(super) fn with_github(
        test: &str,
        asset: impl Fn(&mut Asset, u64),
    ) -> (TestHome, FakeServer, Vec<u8>) {
        let home = TestHome::new(test).unwrap();
        fs::create_dir_all(state(&home)).unwrap();
        fs::create_dir_all(github_root(&home)).unwrap();
        let program = fake_exe("fake-llama-server").unwrap();
        let zip = llama::llama_archive(&program, &state(&home)).unwrap();
        let archive = build_file();
        fs::write(github_root(&home).join(archive), &zip).unwrap();
        let files = SERVED
            .iter()
            .map(|backend| {
                let mut file = Asset::new(&asset_name(backend), archive);
                asset(&mut file, u64::try_from(zip.len()).unwrap());
                file
            })
            .collect();
        configure(
            &home,
            &GithubConfig {
                releases: vec![Release {
                    tag_name: TAG.to_owned(),
                    assets: files,
                    ..Release::default()
                }],
                ..GithubConfig::default()
            },
        );
        let server = FakeServer::start(&fake_exe("fake-github").unwrap(), &github_root(&home));
        (home, server.unwrap(), zip)
    }

    pub(super) fn configure(home: &TestHome, config: &GithubConfig) {
        github::write_config(&github_root(home), config).unwrap();
    }

    /// Starts a Gateway that finds GitHub at the fake.
    pub(super) fn launch(home: &TestHome, server: &FakeServer) -> (RunningGateway, Discovery) {
        let command = GatewayCommand::new(home).env("RUNVIL_GITHUB_API_URL", server.url());
        start_live(home, command).unwrap()
    }

    pub(super) fn log(home: &TestHome) -> String {
        fs::read_to_string(log_path(home)).unwrap_or_default()
    }

    /// Waits until the log holds `text`; the log then.
    pub(super) fn wait_for_log(home: &TestHome, text: &str) -> String {
        let started = Instant::now();
        loop {
            let log = log(home);
            if log.contains(text) {
                return log;
            }
            assert!(
                started.elapsed() < BACKGROUND,
                "no {text:?} in the log:\n{log}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The release file downloads the fake GitHub received.
    pub(super) fn downloads(home: &TestHome) -> Vec<RequestRecord> {
        record::requests(&github_root(home))
            .unwrap()
            .into_iter()
            .filter(|request| request.path().starts_with(DOWNLOADS))
            .collect()
    }

    /// The requests the fake GitHub received for `path`.
    pub(super) fn requests_for(home: &TestHome, path: &str) -> Vec<RequestRecord> {
        record::requests(&github_root(home))
            .unwrap()
            .into_iter()
            .filter(|request| request.path() == path)
            .collect()
    }

    /// Checks no working folder is left and the install folder is as
    /// `installed` says.
    fn assert_folders(home: &TestHome, installed: bool) {
        let own = own(home);
        for work in ["download", "staging", "rollback"] {
            let folder = own.join(format!("llama.cpp.{work}"));
            assert!(!folder.exists(), "{} is left", folder.display());
        }
        assert_eq!(own.join("llama.cpp").exists(), installed);
    }

    pub(super) fn finish(home: TestHome, server: FakeServer, gateway: RunningGateway) {
        gateway.kill().unwrap();
        server.stop().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn s13_41_s13_3_s13_8_s13_11_s13_12_s13_13_s13_14_installs_the_latest_build_once_answering() {
        let (home, server, zip) = with_github("s13_41_installs_the_latest_build", |_, _| {});
        let command = GatewayCommand::new(&home)
            .env("RUNVIL_GITHUB_API_URL", server.url())
            .env("GH_TOKEN", "gh-test-token");
        let (gateway, _) = start_live(&home, command).unwrap();
        let log = wait_for_log(&home, "using llama-server at");
        let install = own(&home).join("llama.cpp");
        let program = install.join(llama::program_name());
        let backend = chosen(&log);
        let asset = asset_name(&backend);
        let lines = [
            "no llama-server found (could not find llama-server: set [local] llama_server_path in gateway.toml or the RUNVIL_LLAMA_SERVER environment variable); local models are unavailable".to_owned(),
            "installing llama.cpp automatically: no llama-server found".to_owned(),
            "looking at this computer's graphics hardware...".to_owned(),
            format!("llama.cpp {TAG} ({backend} build, {asset}, "),
            format!("downloading {asset} ("),
            "unpacking".to_owned(),
            "trying the new llama-server".to_owned(),
            "switching to the new build".to_owned(),
            format!("installed llama.cpp {TAG} ({backend})"),
            format!("installed: {}", program.display()),
            format!("using llama-server at {}", program.display()),
        ];
        let mut from = 0;
        for line in &lines {
            let at = log[from..]
                .find(line.as_str())
                .unwrap_or_else(|| panic!("no {line:?} in order in:\n{log}"));
            from += at + line.len();
        }
        assert!(log.contains("serving on http://"), "{log}");
        assert!(
            log.find("serving on").unwrap() < log.find("installing llama.cpp").unwrap(),
            "the install ran before the Gateway was answering:\n{log}"
        );

        // The record (S-13.2) and the folders (S-13.12, S-13.14).
        let record: Value =
            serde_json::from_slice(&fs::read(install.join("runvil-llama.json")).unwrap()).unwrap();
        assert_eq!(record["tag"], TAG);
        assert_eq!(record["backend"], backend.as_str());
        assert_eq!(record["asset"], asset.as_str());
        assert_eq!(record.get("runtime_asset"), None);
        assert_eq!(record["sha256"], sha256_hex(&zip).as_str());
        assert_eq!(record["size_bytes"], zip.len());
        assert_eq!(record["binary"], llama::program_name());
        assert_eq!(record["backend_choice"], "auto");
        let at = record["installed_at"].as_str().unwrap();
        assert!(
            at.len() == 20 && at.ends_with('Z') && at.as_bytes()[10] == b'T',
            "{at}"
        );
        assert!(program.is_file());
        assert_folders(&home, true);

        // GitHub (S-13.3, S-13.8): the release list, then the build file
        // from its own address; the token goes to neither, since the fake
        // is not api.github.com.
        let asked = requests_for(&home, LIST_PATH);
        assert_eq!(asked.len(), 1);
        assert_eq!(
            asked[0].header("accept"),
            Some("application/vnd.github+json")
        );
        let downloads = downloads(&home);
        assert_eq!(downloads.len(), 1);
        assert_eq!(downloads[0].path(), format!("{DOWNLOADS}{TAG}/{asset}"));
        for request in asked.iter().chain(&downloads) {
            assert_eq!(request.header("authorization"), None);
        }
        // The new build was tried with --version (S-13.13).
        let runs = llama::runs(&state(&home)).unwrap();
        assert!(
            runs.iter().any(|run| run.args.argv == ["--version"]),
            "{runs:?}"
        );

        // A restart uses the install and asks GitHub nothing.
        gateway.kill().unwrap();
        let (gateway, _) = launch(&home, &server);
        let second = wait_for_log(&home, "using llama-server at");
        assert!(
            second.contains(&format!("using llama-server at {}", program.display())),
            "{second}"
        );
        assert!(!second.contains("installing llama.cpp"), "{second}");
        assert_eq!(requests_for(&home, LIST_PATH).len(), 1);
        finish(home, server, gateway);
    }

    #[test]
    fn s13_11_a_wrong_digest_is_downloaded_twice_then_refused() {
        let (home, server, zip) = with_github("s13_11_a_wrong_digest", |asset, _| {
            asset.digest = Some("wrong".to_owned());
        });
        let (gateway, found) = launch(&home, &server);
        let log = wait_for_log(&home, "the automatic llama.cpp install failed");
        let expected = sha256_hex(b"not this file");
        let actual = sha256_hex(&zip);
        let asset = asset_name(&chosen(&log));
        assert!(
            log.contains(&format!(
                "the automatic llama.cpp install failed: {asset} checksum mismatch after retry: expected={expected} actual={actual}"
            )),
            "{log}"
        );
        assert_eq!(downloads(&home).len(), 2);
        assert_folders(&home, false);
        // The Gateway keeps serving (S-1.4).
        let answer = gateway_conformance::http::request(found.port, "GET", "/health", &[]).unwrap();
        assert_eq!(answer.status, 200);
        finish(home, server, gateway);
    }

    #[test]
    fn s13_11_a_build_without_a_published_digest_is_never_downloaded() {
        let (home, server, _) = with_github("s13_11_no_digest", |asset, _| {
            asset.digest = Some("none".to_owned());
        });
        let (gateway, _) = launch(&home, &server);
        let log = wait_for_log(&home, "the automatic llama.cpp install failed");
        assert!(
            SERVED.iter().any(|backend| log.contains(&format!(
                "no published SHA-256 for {}; not installing an unchecked build",
                asset_name(backend)
            ))),
            "{log}"
        );
        assert!(downloads(&home).is_empty());
        assert_folders(&home, false);
        finish(home, server, gateway);
    }

    #[test]
    fn s13_13_a_build_that_fails_its_try_is_not_put_in_place() {
        let (home, server, _) = with_github("s13_13_fails_its_try", |_, _| {});
        let control = Control {
            version_exit_code: 4,
            ..Control::default()
        };
        llama::write_control(&state(&home), &control).unwrap();
        let (gateway, _) = launch(&home, &server);
        let log = wait_for_log(&home, "the automatic llama.cpp install failed");
        assert!(
            log.contains(&format!(
                "the new llama-server failed to start ({}): version: 1 (fake)",
                exit_phrase(4)
            )),
            "{log}"
        );
        assert_folders(&home, false);
        finish(home, server, gateway);
    }

    #[test]
    fn s13_4_s13_8_a_missing_release_or_a_refusal_ends_the_install() {
        // A release whose only file is not a build counts as missing, as
        // does no release at all.
        let (home, server, _) = with_github("s13_4_missing_release", |asset, _| {
            asset.name = format!("llama-{TAG}-xcframework.zip");
        });
        for round in 0..2 {
            if round == 1 {
                configure(&home, &GithubConfig::default());
            }
            let (gateway, _) = launch(&home, &server);
            let log = wait_for_log(&home, "the automatic llama.cpp install failed");
            assert!(log.contains("llama.cpp has no published release"), "{log}");
            gateway.kill().unwrap();
        }
        assert!(downloads(&home).is_empty());
        configure(
            &home,
            &GithubConfig {
                rules: vec![Rule::new("/repos/", 429, "slow down")],
                ..GithubConfig::default()
            },
        );
        let (gateway, _) = launch(&home, &server);
        // This run rotated the first run's log away.
        let log = wait_for_log(&home, "the automatic llama.cpp install failed");
        assert!(
            log.contains(
                "GitHub refused the request (429); it may be rate limiting. Set GH_TOKEN to a GitHub token and try again"
            ),
            "{log}"
        );
        assert_folders(&home, false);
        finish(home, server, gateway);
    }

    /// Puts the fake llama-server with an install record in `folder`, as
    /// an install leaves it.
    pub(super) fn installed_in(home: &TestHome, folder: &Path) -> PathBuf {
        fs::create_dir_all(folder).unwrap();
        fs::create_dir_all(state(home)).unwrap();
        let exe = fake_exe("fake-llama-server").unwrap();
        let program = llama::install(&exe, folder, &state(home)).unwrap();
        let record = serde_json::json!({
            "tag": TAG, "backend": "vulkan", "asset": asset_name("vulkan"), "sha256": "0".repeat(64),
            "size_bytes": 1, "binary": llama::program_name(),
            "installed_at": "2026-11-18T08:28:45Z", "backend_choice": "auto",
        });
        fs::write(folder.join("runvil-llama.json"), record.to_string()).unwrap();
        program
    }

    #[test]
    fn s13_15_an_interrupted_install_is_put_back_at_start() {
        let home = TestHome::new("s13_15_put_back_at_start").unwrap();
        let rollback = own(&home).join("llama.cpp.rollback");
        installed_in(&home, &rollback);
        let (gateway, _) = start_live(&home, GatewayCommand::new(&home)).unwrap();
        let log = wait_for_log(&home, "using llama-server at");
        let install = own(&home).join("llama.cpp");
        assert!(
            log.contains(&format!(
                "put the llama.cpp install back from {} after an interrupted install",
                rollback.display()
            )),
            "{log}"
        );
        assert!(log.contains(&format!(
            "using llama-server at {}",
            install.join(llama::program_name()).display()
        )));
        assert!(install.join("runvil-llama.json").is_file());
        assert!(!rollback.exists());
        assert!(!log.contains("installing llama.cpp"), "{log}");
        gateway.kill().unwrap();
        home.remove().unwrap();
    }

    #[test]
    fn s13_41_a_folder_holding_other_files_is_left_alone() {
        let (home, server, _) = with_github("s13_41_other_files", |_, _| {});
        let install = own(&home).join("llama.cpp");
        fs::create_dir_all(&install).unwrap();
        fs::write(install.join("other.txt"), b"not ours").unwrap();
        let (gateway, _) = launch(&home, &server);
        let log = wait_for_log(&home, "not installing llama.cpp automatically");
        assert!(log.contains("no llama-server found ("), "{log}");
        assert!(requests_for(&home, LIST_PATH).is_empty());
        assert_eq!(fs::read(install.join("other.txt")).unwrap(), b"not ours");
        assert_eq!(fs::read_dir(&install).unwrap().count(), 1);
        finish(home, server, gateway);
    }

    /// The owner's answer of 2026-11-21: a record naming a build that is
    /// not an official llama.cpp backend (the existing Gateway's
    /// `cuda-blackwell`) marks the folder as someone else's.
    #[test]
    fn s13_2_s13_21_s13_41_an_old_cuda_blackwell_install_is_left_alone_and_not_used() {
        let (home, server, _) = with_github("s13_41_cuda_blackwell", |_, _| {});
        let install = own(&home).join("llama.cpp");
        fs::create_dir_all(&install).unwrap();
        let record = r#"{"tag":"b1","backend":"cuda-blackwell","asset":"a.zip","sha256":"00","size_bytes":1,"binary":"llama-server.exe","installed_at":"2026-01-01T00:00:00Z"}"#;
        fs::write(install.join("runvil-llama.json"), record).unwrap();
        fs::write(install.join("llama-server.exe"), b"old build").unwrap();
        let (gateway, _) = launch(&home, &server);
        let log = wait_for_log(&home, "not installing llama.cpp automatically");
        assert!(
            log.contains("holds files that are not the Gateway's own llama.cpp install"),
            "{log}"
        );
        assert!(!log.contains("using llama-server at"), "{log}");
        assert!(requests_for(&home, LIST_PATH).is_empty());
        assert_eq!(
            fs::read(install.join("runvil-llama.json")).unwrap(),
            record.as_bytes()
        );
        assert_eq!(
            fs::read(install.join("llama-server.exe")).unwrap(),
            b"old build"
        );
        assert_eq!(fs::read_dir(&install).unwrap().count(), 2);
        finish(home, server, gateway);
    }
}

#[cfg(test)]
#[path = "llama/chat.rs"]
mod chat;
#[cfg(test)]
#[path = "llama/command.rs"]
mod command;
#[cfg(test)]
#[path = "llama/command_settings.rs"]
mod command_settings;
#[cfg(test)]
#[path = "llama/fallback.rs"]
mod fallback;
#[cfg(test)]
#[path = "llama/fallback_more.rs"]
mod fallback_more;
#[cfg(test)]
#[path = "llama/job.rs"]
mod job;
#[cfg(test)]
#[path = "llama/latest.rs"]
mod latest;
#[cfg(test)]
#[path = "llama/more.rs"]
mod more;
#[cfg(test)]
#[path = "llama/notes.rs"]
mod notes;
#[cfg(test)]
#[path = "llama/options_route.rs"]
mod options_route;
#[cfg(test)]
#[path = "llama/routes.rs"]
mod routes;
#[cfg(test)]
#[path = "llama/switch.rs"]
mod switch;
#[cfg(test)]
#[path = "llama/update.rs"]
mod update;
