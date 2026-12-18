use super::Choice;
use super::Platform;
use super::pick;
use super::system_part;
use crate::github::Release;
use gateway_platform::{GitHubAsset as Asset, Hardware};
const WINDOWS: Platform = Platform {
    os: "windows",
    arch: "x86_64",
};
const LINUX: Platform = Platform {
    os: "linux",
    arch: "x86_64",
};

fn release(tag: &str, names: &[&str]) -> Release {
    Release {
        tag_name: tag.to_owned(),
        draft: false,
        published_at: None,
        assets: names
            .iter()
            .map(|name| Asset {
                name: (*name).to_owned(),
                size: 1,
                digest: None,
                browser_download_url: format!("https://example.invalid/{name}"),
            })
            .collect(),
    }
}

fn nvidia(cuda: (u32, u32)) -> Hardware {
    Hardware {
        nvidia_generations: vec!["8.9".to_owned()],
        cuda_version: Some(cuda),
        ..Hardware::default()
    }
}

fn asked(backend: &str) -> Choice {
    Choice {
        backend: super::Backend::parse(backend).unwrap(),
        automatic: false,
    }
}

fn automatic(backend: &str) -> Choice {
    Choice {
        backend: super::Backend::parse(backend).unwrap(),
        automatic: true,
    }
}

/// The names picked: the build and the libraries file.
fn picked(
    release: &Release,
    choice: Choice,
    hardware: &Hardware,
    platform: Platform,
) -> Result<(&'static str, String, Option<String>), String> {
    pick(release, choice, hardware, platform).map(|picked| {
        (
            picked.backend.as_str(),
            picked.build.name.clone(),
            picked.runtime.map(|runtime| runtime.name.clone()),
        )
    })
}

#[test]
fn s13_7_system_part_for_each_computer_and_backend() {
    let table: [(&str, &str, [Option<&str>; 5]); 6] = [
        (
            "windows",
            "x86_64",
            [
                Some("win-cpu-x64"),
                Some("win-vulkan-x64"),
                Some("win-cuda-{v}-x64"),
                Some("win-rocm-{v}-x64"),
                None,
            ],
        ),
        (
            "windows",
            "aarch64",
            [
                Some("win-cpu-arm64"),
                Some("win-vulkan-arm64"),
                Some("win-cuda-{v}-arm64"),
                None,
                None,
            ],
        ),
        (
            "linux",
            "x86_64",
            [
                Some("ubuntu-x64"),
                Some("ubuntu-vulkan-x64"),
                Some("ubuntu-cuda-{v}-x64"),
                Some("ubuntu-rocm-{v}-x64"),
                None,
            ],
        ),
        (
            "linux",
            "aarch64",
            [
                Some("ubuntu-arm64"),
                Some("ubuntu-vulkan-arm64"),
                Some("ubuntu-cuda-{v}-arm64"),
                None,
                None,
            ],
        ),
        (
            "macos",
            "aarch64",
            [Some("macos-arm64"), None, None, None, Some("macos-arm64")],
        ),
        (
            "macos",
            "x86_64",
            [Some("macos-x64"), None, None, None, Some("macos-x64")],
        ),
    ];
    for (os, arch, row) in table {
        let platform = Platform { os, arch };
        for (backend, expected) in ["cpu", "vulkan", "cuda", "rocm", "metal"].iter().zip(row) {
            let parsed = super::Backend::parse(backend).unwrap();
            assert_eq!(
                system_part(platform, parsed),
                expected,
                "{os} {arch} {backend}"
            );
        }
    }
    let other = Platform {
        os: "freebsd",
        arch: "x86_64",
    };
    assert_eq!(system_part(other, super::Backend::Cpu), None);
}

#[test]
fn s13_7_the_build_file_is_named_from_the_tag_and_system() {
    let release = release(
        "b12503",
        &[
            "llama-b12503-bin-win-cpu-x64.zip",
            "llama-b12503-bin-win-vulkan-x64.zip.sig",
            "llama-b12503-bin-win-vulkan-x64.zip",
            "llama-b12503-bin-ubuntu-vulkan-x64.tar.gz",
        ],
    );
    let hardware = Hardware::default();
    assert_eq!(
        picked(&release, asked("vulkan"), &hardware, WINDOWS),
        Ok((
            "vulkan",
            "llama-b12503-bin-win-vulkan-x64.zip".to_owned(),
            None
        ))
    );
    assert_eq!(
        picked(&release, asked("vulkan"), &hardware, LINUX),
        Ok((
            "vulkan",
            "llama-b12503-bin-ubuntu-vulkan-x64.tar.gz".to_owned(),
            None
        ))
    );
}

#[test]
fn s13_7_a_tgz_build_file_is_picked_and_its_stem_read() {
    let release = release(
        "b12503",
        &[
            "llama-b12503-bin-macos-arm64.tgz",
            "llama-b12503-bin-macos-x64.TGZ",
        ],
    );
    let hardware = Hardware::default();
    assert_eq!(
        super::archive_stem("llama-b12503-bin-macos-arm64.tgz"),
        Some("llama-b12503-bin-macos-arm64")
    );
    assert_eq!(
        super::archive_stem("llama-b12503-bin-macos-x64.TGZ"),
        Some("llama-b12503-bin-macos-x64")
    );
    assert_eq!(
        super::archive_stem("llama-b12503-bin-ubuntu-x64.tar.gz"),
        Some("llama-b12503-bin-ubuntu-x64")
    );
    assert_eq!(
        super::archive_stem("llama-b12503-bin-win-cpu-x64.zip"),
        Some("llama-b12503-bin-win-cpu-x64")
    );
    assert_eq!(
        super::archive_stem("llama-b12503-bin-win-cpu-x64.zip.sig"),
        None
    );
    assert_eq!(
        picked(
            &release,
            asked("cpu"),
            &hardware,
            Platform {
                os: "macos",
                arch: "aarch64",
            }
        ),
        Ok(("cpu", "llama-b12503-bin-macos-arm64.tgz".to_owned(), None))
    );
    assert_eq!(
        picked(
            &release,
            asked("cpu"),
            &hardware,
            Platform {
                os: "macos",
                arch: "x86_64",
            }
        ),
        Ok(("cpu", "llama-b12503-bin-macos-x64.TGZ".to_owned(), None))
    );
}

const CUDA_RELEASE: &[&str] = &[
    "llama-b2-bin-win-cuda-11.7-x64.zip",
    "cudart-llama-bin-win-cuda-11.7-x64.zip",
    "llama-b2-bin-win-cuda-12.4-x64.zip",
    "cudart-llama-bin-win-cuda-12.4-x64.zip",
    "llama-b2-bin-win-cuda-12.10-x64.zip",
    "cudart-llama-bin-win-cuda-12.10-x64.zip",
    "llama-b2-bin-win-cuda-13.1-x64.zip",
    "cudart-llama-bin-win-cuda-13.1-x64.zip",
    "llama-b2-bin-win-cuda-latest-x64.zip",
    "llama-b2-bin-win-vulkan-x64.zip",
    "llama-b2-bin-win-cpu-x64.zip",
    "llama-b2-bin-ubuntu-cuda-12.4-x64.tar.gz",
    "cudart-llama-b2-bin-ubuntu-cuda-12.4-x64.tar.gz",
];

#[test]
fn s13_7_cuda_highest_version_not_above_driver_major() {
    let release = release("b2", CUDA_RELEASE);
    let cuda = |driver, platform| picked(&release, asked("cuda"), &nvidia(driver), platform);
    // 12.10 is above 12.4: the versions are numbers, not text.
    assert_eq!(
        cuda((12, 6), WINDOWS),
        Ok((
            "cuda",
            "llama-b2-bin-win-cuda-12.10-x64.zip".to_owned(),
            Some("cudart-llama-bin-win-cuda-12.10-x64.zip".to_owned())
        ))
    );
    assert_eq!(
        cuda((13, 0), WINDOWS).unwrap().1,
        "llama-b2-bin-win-cuda-13.1-x64.zip"
    );
    assert_eq!(
        cuda((11, 8), WINDOWS).unwrap().1,
        "llama-b2-bin-win-cuda-11.7-x64.zip"
    );
    assert!(cuda((10, 2), WINDOWS).is_err());
    assert_eq!(
        cuda((12, 6), LINUX),
        Ok((
            "cuda",
            "llama-b2-bin-ubuntu-cuda-12.4-x64.tar.gz".to_owned(),
            Some("cudart-llama-b2-bin-ubuntu-cuda-12.4-x64.tar.gz".to_owned())
        ))
    );
    // Without a CUDA version from the driver, no CUDA build fits.
    let mut unknown = nvidia((12, 6));
    unknown.cuda_version = None;
    assert!(pick(&release, asked("cuda"), &unknown, WINDOWS).is_err());
}

#[test]
fn s13_17_cuda_build_without_libraries_counts_as_not_published() {
    let names: Vec<&str> = CUDA_RELEASE
        .iter()
        .copied()
        .filter(|name| *name != "cudart-llama-bin-win-cuda-12.10-x64.zip")
        .collect();
    let release = release("b2", &names);
    assert_eq!(
        picked(&release, asked("cuda"), &nvidia((12, 6)), WINDOWS),
        Ok((
            "cuda",
            "llama-b2-bin-win-cuda-12.4-x64.zip".to_owned(),
            Some("cudart-llama-bin-win-cuda-12.4-x64.zip".to_owned())
        ))
    );
    let only = release_without_libraries();
    assert_eq!(
        picked(&only, asked("cuda"), &nvidia((12, 6)), WINDOWS),
        Err("no cuda build of llama.cpp is published for this computer (windows x86_64) in release b3".to_owned())
    );
}

fn release_without_libraries() -> Release {
    release(
        "b3",
        &[
            "llama-b3-bin-win-cuda-12.4-x64.zip",
            "cudart-llama-bin-win-cuda-13.1-x64.zip",
        ],
    )
}

#[test]
fn s13_7_rocm_highest_version() {
    let release = release(
        "b4",
        &[
            "llama-b4-bin-win-rocm-5.7-x64.zip",
            "llama-b4-bin-win-rocm-6.4.2-x64.zip",
            "llama-b4-bin-win-rocm-6.4-x64.zip",
            "llama-b4-bin-win-rocm-x64.zip",
        ],
    );
    assert_eq!(
        picked(&release, asked("rocm"), &Hardware::default(), WINDOWS),
        Ok((
            "rocm",
            "llama-b4-bin-win-rocm-6.4.2-x64.zip".to_owned(),
            None
        ))
    );
}

#[test]
fn s13_7_automatic_steps_down_to_vulkan_then_cpu() {
    let hardware = nvidia((12, 6));
    let with_vulkan = release_with(&["win-vulkan-x64", "win-cpu-x64"]);
    assert_eq!(
        picked(&with_vulkan, automatic("cuda"), &hardware, WINDOWS)
            .unwrap()
            .0,
        "vulkan"
    );
    let cpu_only = release_with(&["win-cpu-x64"]);
    for backend in ["cuda", "rocm", "vulkan"] {
        assert_eq!(
            picked(&cpu_only, automatic(backend), &hardware, WINDOWS),
            Ok(("cpu", "llama-b5-bin-win-cpu-x64.zip".to_owned(), None)),
            "{backend}"
        );
    }
    // A backend that was asked for never steps down.
    assert!(pick(&cpu_only, asked("vulkan"), &hardware, WINDOWS).is_err());
    // An automatic choice only ever steps down: a processor choice never
    // falls to Vulkan.
    let vulkan_only = release_with(&["win-vulkan-x64"]);
    assert_eq!(
        picked(&vulkan_only, automatic("cpu"), &hardware, WINDOWS),
        Err("no cpu build of llama.cpp is published for this computer (windows x86_64) in release b5".to_owned())
    );
    assert_eq!(
        picked(&with_vulkan, automatic("cpu"), &hardware, WINDOWS)
            .unwrap()
            .0,
        "cpu"
    );
    // Nothing at all for this computer.
    let linux_only = release_with(&["ubuntu-x64"]);
    assert_eq!(
        picked(&linux_only, automatic("vulkan"), &hardware, WINDOWS),
        Err("no vulkan build of llama.cpp is published for this computer (windows x86_64) in release b5".to_owned())
    );
}

#[test]
fn s13_7_a_step_down_says_why() {
    let hardware = nvidia((12, 6));
    let with_vulkan = release_with(&["win-vulkan-x64", "win-cpu-x64"]);
    let cpu_only = release_with(&["win-cpu-x64"]);
    let why = |release: &Release, choice: Choice| {
        pick(release, choice, &hardware, WINDOWS)
            .unwrap()
            .step_down
            .clone()
    };
    assert_eq!(
        why(&with_vulkan, automatic("cuda")).as_deref(),
        Some(
            "no cuda build of llama.cpp is published for this computer (windows x86_64) in release b5; using the vulkan build instead"
        )
    );
    assert_eq!(
        why(&cpu_only, automatic("cuda")).as_deref(),
        Some(
            "no cuda or vulkan build of llama.cpp is published for this computer (windows x86_64) in release b5; using the cpu build instead"
        )
    );
    // No step down, nothing to say.
    assert_eq!(why(&with_vulkan, automatic("vulkan")), None);
    assert_eq!(why(&with_vulkan, asked("cpu")), None);
}

fn release_with(systems: &[&str]) -> Release {
    let names: Vec<String> = systems
        .iter()
        .map(|system| format!("llama-b5-bin-{system}.zip"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    release("b5", &names)
}

#[test]
fn s13_7_chosen_backend_without_build_text() {
    let release = release_with(&["win-vulkan-x64"]);
    assert_eq!(
        picked(&release, asked("metal"), &Hardware::default(), WINDOWS),
        Err("no metal build of llama.cpp is published for this computer (windows x86_64) in release b5".to_owned())
    );
    assert_eq!(
        picked(&release, asked("rocm"), &Hardware::default(), LINUX),
        Err("no rocm build of llama.cpp is published for this computer (linux x86_64) in release b5".to_owned())
    );
}
