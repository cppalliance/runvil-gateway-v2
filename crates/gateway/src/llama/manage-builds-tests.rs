use super::BuildOption;
use super::applied;
use super::options;
use super::remembered;
use crate::llama::find::Platform;
use crate::llama::find::Record;
use crate::llama::github::Release;
use gateway_platform::{GitHubAsset as Asset, Hardware};
const WINDOWS: Platform = Platform {
    os: "windows",
    arch: "x86_64",
};

fn release(tag: &str, names: &[(&str, u64)]) -> Release {
    Release {
        tag_name: tag.to_owned(),
        draft: false,
        published_at: None,
        assets: names
            .iter()
            .map(|(name, size)| Asset {
                name: (*name).to_owned(),
                size: *size,
                digest: None,
                browser_download_url: format!("https://example.invalid/{name}"),
            })
            .collect(),
    }
}

fn record(backend: &str, choice: Option<&str>) -> Record {
    Record::new(gateway_llama::test_support::RecordFields {
        tag: "b1".to_owned(),
        backend: gateway_llama::Backend::parse(backend).unwrap(),
        asset: "a.zip".to_owned(),
        sha256: "00".to_owned(),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: choice.map(str::to_owned),
        backend_choice_unavailable: false,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

#[test]
fn s13_31_s13_7_one_option_per_backend_in_order() {
    let release = release(
        "b7",
        &[
            ("llama-b7-bin-win-cpu-x64.zip", 10),
            ("llama-b7-bin-win-vulkan-x64.zip", 20),
            ("llama-b7-bin-win-cuda-12.4-x64.zip", 300),
            ("cudart-llama-bin-win-cuda-12.4-x64.zip", 40),
        ],
    );
    let intel = Hardware {
        intel: true,
        ..Hardware::default()
    };
    let found = options(&release, &intel, WINDOWS);
    let backends: Vec<_> = found.iter().map(|option| option.backend).collect();
    assert_eq!(backends, ["cpu", "cuda", "rocm", "vulkan", "metal"]);
    assert_eq!(
        found[0],
        BuildOption {
            backend: "cpu",
            available: true,
            unavailable_reason: None,
            release_tag: "b7".to_owned(),
            asset: Some("llama-b7-bin-win-cpu-x64.zip".to_owned()),
            download_size_bytes: Some(10),
        }
    );
    assert_eq!(
        found[1].unavailable_reason.as_deref(),
        Some("a CUDA build needs an NVIDIA card that nvidia-smi can see")
    );
    assert!(!found[1].available);
    assert_eq!(found[1].asset, None);
    assert_eq!(found[1].download_size_bytes, None);
    assert_eq!(
        found[2].unavailable_reason.as_deref(),
        Some("a ROCm build needs an AMD card that ROCm's tools (rocminfo or hipinfo) can see")
    );
    assert!(found[3].available);
    assert_eq!(found[3].download_size_bytes, Some(20));
    assert_eq!(
        found[4].unavailable_reason.as_deref(),
        Some(
            "no metal build of llama.cpp is published for this computer (windows x86_64) in release b7"
        )
    );
    // With an NVIDIA card, the CUDA build with its libraries (S-13.17).
    let nvidia = Hardware {
        nvidia_generations: vec!["8.9".to_owned()],
        cuda_version: Some((12, 6)),
        ..Hardware::default()
    };
    let cuda = &options(&release, &nvidia, WINDOWS)[1];
    assert!(cuda.available, "{cuda:?}");
    assert_eq!(
        cuda.asset.as_deref(),
        Some("llama-b7-bin-win-cuda-12.4-x64.zip")
    );
    assert_eq!(cuda.download_size_bytes, Some(340));
}

#[test]
fn s13_31_s13_19_s13_20_backend_choice_applied_rules() {
    // Without a record: `auto`, applied.
    assert_eq!(remembered(None), "auto");
    assert!(applied(None, None));
    // A backend: applied when it is the installed one.
    let vulkan = record("vulkan", Some("vulkan"));
    assert!(applied(Some(&vulkan), None));
    let cpu_asked = record("vulkan", Some("cpu"));
    assert_eq!(remembered(Some(&cpu_asked)), "cpu");
    assert!(!applied(Some(&cpu_asked), Some("vulkan")));
    // `auto`: when the automatic choice against the latest release is the
    // installed one; not known without that release.
    let auto = record("vulkan", Some("auto"));
    assert!(applied(Some(&auto), Some("vulkan")));
    assert!(!applied(Some(&auto), Some("cpu")));
    assert!(!applied(Some(&auto), None));
    // An old record without a choice remembers its backend (S-13.20).
    let old = record("cpu", None);
    assert_eq!(remembered(Some(&old)), "cpu");
    assert!(applied(Some(&old), None));
}
