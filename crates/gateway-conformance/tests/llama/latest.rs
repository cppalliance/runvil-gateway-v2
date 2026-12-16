//! The latest release and the right build (S-13.3 to S-13.8, S-13.17,
//! S-13.41), checked from outside: the fake GitHub lists several releases,
//! and the fake graphics tool stands in for `nvidia-smi`.

use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::start_live;
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe};
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::gpu_tool::{self, Answer, ToolConfig};
use gateway_fakes::{FakeServer, llama, sha256_hex};
use serde_json::Value;

use super::tests::{
    DOWNLOADS, LIST_PATH, SERVED, chosen_for, configure, downloads, finish, github_root, launch,
    own, requests_for, state, wait_for_log, with_github,
};

/// A release `tag`, published at `published`, whose files are `names`,
/// each served from `build.zip` (the fake llama-server).
fn release(tag: &str, published: &str, names: &[String]) -> Release {
    Release {
        tag_name: tag.to_owned(),
        published_at: published.to_owned(),
        assets: names
            .iter()
            .map(|name| Asset::new(name, "build.zip"))
            .collect(),
        ..Release::default()
    }
}

/// The Vulkan and processor build files of `tag` for this platform.
fn served(tag: &str) -> Vec<String> {
    SERVED
        .iter()
        .map(|backend| llama::asset_name(tag, backend))
        .collect()
}

/// The install record.
fn record(home: &TestHome) -> Value {
    let path = own(home).join("llama.cpp").join("runvil-llama.json");
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn s13_41_s13_4_s13_6_automatic_install_takes_newest_build_release_and_records_auto() {
    let (home, server, _) = with_github("s13_41_newest_build_release", |_, _| {});
    let mut draft = release("b12800", "2026-11-20T00:00:00Z", &served("b12800"));
    draft.draft = true;
    let other_tag = release(
        "v1.0.0",
        "2026-11-21T00:00:00Z",
        &["llama-v1.0.0-bin-ubuntu-x64.tar.gz".to_owned()],
    );
    let no_builds = release(
        "b12700",
        "2026-11-19T00:00:00Z",
        &["llama-b12700-xcframework.zip".to_owned()],
    );
    let mut not_prerelease = release("b12610", "2026-11-05T00:00:00Z", &served("b12610"));
    not_prerelease.prerelease = false;
    let newest = release("b12600", "2026-11-10T00:00:00Z", &served("b12600"));
    configure(
        &home,
        &GithubConfig {
            releases: vec![draft, other_tag, no_builds, not_prerelease, newest],
            ..GithubConfig::default()
        },
    );
    let (gateway, _) = launch(&home, &server);
    let log = wait_for_log(&home, "using llama-server at");
    assert!(log.contains("installed llama.cpp b12600 ("), "{log}");
    let backend = chosen_for(&log, "b12600");
    let record = record(&home);
    assert_eq!(record["tag"], "b12600");
    assert_eq!(record["backend"], backend.as_str());
    assert_eq!(record["backend_choice"], "auto");
    assert_eq!(record["asset"], llama::asset_name("b12600", &backend));
    let fetched: Vec<String> = downloads(&home)
        .iter()
        .map(|request| request.path().to_owned())
        .collect();
    assert_eq!(
        fetched,
        [format!(
            "{DOWNLOADS}b12600/{}",
            llama::asset_name("b12600", &backend)
        )]
    );
    finish(home, server, gateway);
}

#[test]
fn s13_3_s13_8_release_list_is_read_page_by_page() {
    let (home, server, _) = with_github("s13_3_page_by_page", |_, _| {});
    // A first page of drafts, then the release on the second page.
    let mut releases: Vec<Release> = (0..100)
        .map(|n| {
            let tag = format!("b{}", 13_000 - n);
            let mut draft = release(&tag, "2026-11-20T00:00:00Z", &served(&tag));
            draft.draft = true;
            draft
        })
        .collect();
    releases.push(release("b12600", "2026-11-10T00:00:00Z", &served("b12600")));
    releases.push(release("b12500", "2026-11-01T00:00:00Z", &served("b12500")));
    configure(
        &home,
        &GithubConfig {
            releases,
            ..GithubConfig::default()
        },
    );
    let (gateway, _) = launch(&home, &server);
    let log = wait_for_log(&home, "using llama-server at");
    assert!(log.contains("installed llama.cpp b12600 ("), "{log}");
    let asked = requests_for(&home, LIST_PATH);
    let targets: Vec<&str> = asked
        .iter()
        .map(|request| request.target.as_str())
        .collect();
    assert_eq!(
        targets,
        [
            format!("{LIST_PATH}?per_page=100&page=1"),
            format!("{LIST_PATH}?per_page=100&page=2"),
        ]
    );
    for request in &asked {
        assert_eq!(
            request.header("accept"),
            Some("application/vnd.github+json")
        );
        assert_eq!(request.header("authorization"), None);
    }
    finish(home, server, gateway);
}

/// The question for each card's generation (S-13.5).
const GENERATIONS: [&str; 2] = ["--query-gpu=compute_cap", "--format=csv,noheader"];

/// The fake `nvidia-smi` answering as `answers` say, in the test home.
fn fake_nvidia_smi(home: &TestHome, answers: Vec<Answer>) -> PathBuf {
    let tools = home.root().join("tools");
    fs::create_dir_all(&tools).unwrap();
    gpu_tool::install(
        &fake_exe("fake-gpu-tool").unwrap(),
        &tools,
        "nvidia-smi",
        &ToolConfig { answers },
    )
    .unwrap()
}

/// A fake `nvidia-smi` that sees one card of generation 8.6 and a driver
/// allowing CUDA 12.6; the cards' answer waits `delay_ms` first.
fn cuda_card(home: &TestHome, delay_ms: u64) -> PathBuf {
    let plain = "| NVIDIA-SMI 560.94   Driver Version: 560.94   CUDA Version: 12.6 |\n";
    let mut cards = Answer::for_args(&GENERATIONS, "8.6\n");
    cards.delay_ms = delay_ms;
    fake_nvidia_smi(home, vec![cards, Answer::for_args(&[], plain)])
}

/// Release `b12600` with the Vulkan, processor and CUDA 12.4 and 13.1
/// builds, the CUDA ones served from `cuda_zip` in the fake's folder, and
/// their NVIDIA libraries files; the libraries file's bytes.
fn cuda_release(home: &TestHome, cuda_zip: &str) -> Vec<u8> {
    let entries = [
        (CUDA_LIBRARY, b"cuda runtime".as_slice()),
        (BLAS_LIBRARY, b"cublas".as_slice()),
    ];
    let libraries = if cfg!(windows) {
        llama::zip_of(&entries)
    } else {
        llama::tar_gz_of(&entries)
    }
    .unwrap();
    fs::write(github_root(home).join("cudart.zip"), &libraries).unwrap();
    let mut newest = release("b12600", "2026-11-10T00:00:00Z", &served("b12600"));
    for version in ["12.4", "13.1"] {
        newest.assets.push(Asset::new(
            &llama::asset_name("b12600", &format!("cuda-{version}")),
            cuda_zip,
        ));
        newest
            .assets
            .push(Asset::new(&cuda_runtime(version), "cudart.zip"));
    }
    configure(
        home,
        &GithubConfig {
            releases: vec![newest],
            ..GithubConfig::default()
        },
    );
    libraries
}

/// Starts a Gateway that finds GitHub at the fake and `nvidia_smi`.
fn launch_with(home: &TestHome, server: &FakeServer, nvidia_smi: &Path) -> RunningGateway {
    let command = GatewayCommand::new(home)
        .env("RUNVIL_GITHUB_API_URL", server.url())
        .env("RUNVIL_NVIDIA_SMI", nvidia_smi);
    start_live(home, command).unwrap().0
}

/// Where `text` first is in `log`.
fn at(log: &str, text: &str) -> usize {
    log.find(text)
        .unwrap_or_else(|| panic!("no {text:?} in:\n{log}"))
}

const CUDA_LIBRARY: &str = if cfg!(windows) {
    "cudart64_12.dll"
} else {
    "libcudart.so.12"
};
const BLAS_LIBRARY: &str = if cfg!(windows) {
    "cublas64_12.dll"
} else {
    "libcublas.so.12"
};

fn cuda_runtime(version: &str) -> String {
    let build = llama::asset_name("b12600", &format!("cuda-{version}"));
    if cfg!(windows) {
        build.replacen("llama-b12600-", "cudart-llama-", 1)
    } else {
        format!("cudart-{}tar.gz", build.trim_end_matches("zip"))
    }
}

#[test]
fn s13_5_a_failing_nvidia_smi_or_exit_code_6_means_no_nvidia_card() {
    for (test, exit_code) in [("s13_5_nvidia_smi_fails", 1), ("s13_5_nvidia_smi_6", 6)] {
        let (home, server, _) = with_github(test, |_, _| {});
        cuda_release(&home, "build.zip");
        let mut cards = Answer::for_args(&GENERATIONS, "8.6\n");
        cards.exit_code = exit_code;
        let nvidia_smi = fake_nvidia_smi(&home, vec![cards]);
        let gateway = launch_with(&home, &server, &nvidia_smi);
        let log = wait_for_log(&home, "using llama-server at");
        let backend = chosen_for(&log, "b12600");
        let fetched: Vec<String> = downloads(&home)
            .iter()
            .map(|request| request.path().to_owned())
            .collect();
        assert_eq!(
            fetched,
            [format!(
                "{DOWNLOADS}b12600/{}",
                llama::asset_name("b12600", &backend)
            )],
            "exit code {exit_code}"
        );
        // No card, so the CUDA version is not asked for.
        assert_eq!(gpu_tool::runs(&nvidia_smi).unwrap().len(), 1);
        finish(home, server, gateway);
    }
}

#[test]
fn s13_5_an_nvidia_smi_that_runs_past_10_s_is_stopped() {
    // The cards' answer would come after 12 s: past S-12.2's 10 s,
    // so no NVIDIA card is seen and no CUDA
    // build is installed.
    let (home, server, _) = with_github("s13_5_nvidia_smi_slow", |_, _| {});
    cuda_release(&home, "build.zip");
    let nvidia_smi = cuda_card(&home, 12_000);
    let gateway = launch_with(&home, &server, &nvidia_smi);
    let log = wait_for_log(&home, "using llama-server at");
    let backend = chosen_for(&log, "b12600");
    assert!(!log.contains(&cuda_runtime("12.4")), "{log}");
    assert_eq!(record(&home)["backend"], backend.as_str());
    assert_eq!(gpu_tool::runs(&nvidia_smi).unwrap().len(), 1);
    finish(home, server, gateway);
}

#[test]
fn s13_17_cuda_libraries_come_before_unpacking_and_sit_beside_a_packed_program() {
    let (home, server, _) = with_github("s13_17_packed_cuda", |_, _| {});
    // A build with the program in a folder of its own.
    let program = fs::read(fake_exe("fake-llama-server").unwrap()).unwrap();
    let pointer = serde_json::to_vec(&llama::Pointer {
        state_dir: state(&home),
    })
    .unwrap();
    let inner = format!("build/bin/{}", llama::program_name());
    let pointer_name = format!("build/bin/{}", llama::POINTER_FILE);
    let packed = llama::zip_of(&[
        (inner.as_str(), program.as_slice()),
        (pointer_name.as_str(), pointer.as_slice()),
    ])
    .unwrap();
    fs::write(github_root(&home).join("packed.zip"), &packed).unwrap();
    cuda_release(&home, "packed.zip");
    let nvidia_smi = cuda_card(&home, 0);
    let gateway = launch_with(&home, &server, &nvidia_smi);
    let log = wait_for_log(&home, "using llama-server at");
    assert!(log.contains("installed llama.cpp b12600 (cuda)"), "{log}");
    // S-13.16's order: both files downloaded and checked, then unpacking,
    // then trying.
    let build = at(
        &log,
        &format!("downloading {} (", llama::asset_name("b12600", "cuda-12.4")),
    );
    let runtime = at(&log, &format!("downloading {} (", cuda_runtime("12.4")));
    let unpacking = at(&log, "unpacking");
    let trying = at(&log, "trying the new llama-server");
    assert!(
        build < runtime && runtime < unpacking && unpacking < trying,
        "{log}"
    );
    // NVIDIA's libraries sit beside the program, in its own folder
    // (S-13.17).
    let folder = own(&home).join("llama.cpp").join("build").join("bin");
    assert!(folder.join(llama::program_name()).is_file());
    assert_eq!(
        fs::read(folder.join(CUDA_LIBRARY)).unwrap(),
        b"cuda runtime"
    );
    assert!(folder.join(BLAS_LIBRARY).is_file());
    assert!(!own(&home).join("llama.cpp").join(CUDA_LIBRARY).exists());
    finish(home, server, gateway);
}

#[test]
fn s13_17_s13_5_cuda_install_puts_nvidia_libraries_beside_program() {
    let (home, server, _) = with_github("s13_17_cuda_libraries", |_, _| {});
    let nvidia_smi = cuda_card(&home, 0);
    let libraries = cuda_release(&home, "build.zip");
    let gateway = launch_with(&home, &server, &nvidia_smi);
    let log = wait_for_log(&home, "using llama-server at");
    let (build, runtime) = (
        llama::asset_name("b12600", "cuda-12.4"),
        cuda_runtime("12.4"),
    );
    assert!(
        log.contains(&format!("llama.cpp b12600 (cuda build, {build}, ")),
        "{log}"
    );
    assert!(log.contains(&format!("downloading {runtime} (")), "{log}");
    assert!(log.contains("installed llama.cpp b12600 (cuda)"), "{log}");
    // NVIDIA's libraries sit beside the program (S-13.17).
    let install = own(&home).join("llama.cpp");
    assert!(install.join(llama::program_name()).is_file());
    assert_eq!(
        fs::read(install.join(CUDA_LIBRARY)).unwrap(),
        b"cuda runtime"
    );
    assert!(install.join(BLAS_LIBRARY).is_file());
    let record = record(&home);
    assert_eq!(record["backend"], "cuda");
    assert_eq!(record["backend_choice"], "auto");
    assert_eq!(record["asset"], build);
    assert_eq!(record["runtime_asset"], runtime);
    assert_eq!(record["runtime_sha256"], sha256_hex(&libraries).as_str());
    let fetched: Vec<String> = downloads(&home)
        .iter()
        .map(|request| request.path().to_owned())
        .collect();
    assert_eq!(
        fetched,
        [
            format!("{DOWNLOADS}b12600/{build}"),
            format!("{DOWNLOADS}b12600/{runtime}"),
        ]
    );
    // nvidia-smi was asked for the cards' generations, then for the
    // driver's CUDA version (S-13.5).
    let runs = gpu_tool::runs(&nvidia_smi).unwrap();
    assert_eq!(
        runs,
        [
            vec![
                "--query-gpu=compute_cap".to_owned(),
                "--format=csv,noheader".to_owned()
            ],
            Vec::new(),
        ]
    );
    finish(home, server, gateway);
}
