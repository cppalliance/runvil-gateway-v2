use super::Choice;
use super::Platform;
use super::choose;
use crate::system::hardware::Hardware;
const WINDOWS: Platform = Platform {
    os: "windows",
    arch: "x86_64",
};
const LINUX: Platform = Platform {
    os: "linux",
    arch: "x86_64",
};
const APPLE: Platform = Platform {
    os: "macos",
    arch: "aarch64",
};
const INTEL_MAC: Platform = Platform {
    os: "macos",
    arch: "x86_64",
};

fn nvidia() -> Hardware {
    Hardware {
        nvidia_generations: vec!["8.6".to_owned()],
        cuda_version: Some((12, 6)),
        ..Hardware::default()
    }
}

fn amd(targets: &[&str]) -> Hardware {
    Hardware {
        amd: true,
        amd_targets: targets.iter().map(|t| (*t).to_owned()).collect(),
        ..Hardware::default()
    }
}

fn intel() -> Hardware {
    Hardware {
        intel: true,
        ..Hardware::default()
    }
}

fn auto(hardware: &Hardware, platform: Platform) -> &'static str {
    let choice = choose(None, None, hardware, platform).unwrap();
    assert!(choice.automatic);
    choice.backend
}

#[test]
fn s13_6_the_automatic_choice_for_each_hardware() {
    // The owner's laptop: Intel Arc 140V.
    assert_eq!(auto(&intel(), WINDOWS), "vulkan");
    assert_eq!(auto(&nvidia(), WINDOWS), "cuda");
    let mut both = nvidia();
    both.intel = true;
    assert_eq!(auto(&both, LINUX), "cuda");
    assert_eq!(auto(&amd(&["gfx1100"]), WINDOWS), "rocm");
    assert_eq!(auto(&amd(&[]), WINDOWS), "vulkan");
    assert_eq!(auto(&Hardware::default(), WINDOWS), "cpu");
    assert_eq!(auto(&Hardware::default(), LINUX), "cpu");
    assert_eq!(auto(&nvidia(), APPLE), "metal");
    assert_eq!(auto(&Hardware::default(), INTEL_MAC), "metal");
    // `auto` asked for, or remembered, is the automatic choice.
    for (asked, remembered) in [(Some("auto"), Some("cpu")), (None, Some("auto"))] {
        assert_eq!(
            choose(asked, remembered, &intel(), WINDOWS),
            Ok(Choice {
                backend: "vulkan",
                automatic: true
            })
        );
    }
}

#[test]
fn s13_6_asked_then_remembered_then_automatic() {
    let named = |backend| {
        Ok(Choice {
            backend,
            automatic: false,
        })
    };
    assert_eq!(
        choose(Some("cpu"), Some("vulkan"), &intel(), WINDOWS),
        named("cpu")
    );
    assert_eq!(
        choose(None, Some("vulkan"), &Hardware::default(), WINDOWS),
        named("vulkan")
    );
    assert_eq!(
        choose(Some("cuda"), None, &nvidia(), WINDOWS),
        named("cuda")
    );
    assert_eq!(
        choose(Some("rocm"), None, &amd(&["gfx90a"]), LINUX),
        named("rocm")
    );
    // On Apple Silicon `cpu` means `metal`; not on an Intel Mac.
    assert_eq!(
        choose(Some("cpu"), None, &Hardware::default(), APPLE),
        named("metal")
    );
    assert_eq!(
        choose(Some("cpu"), None, &Hardware::default(), INTEL_MAC),
        named("cpu")
    );
    assert_eq!(
        choose(Some("metal"), None, &Hardware::default(), APPLE),
        named("metal")
    );
}

#[test]
fn s13_6_unknown_backend_and_missing_card_texts() {
    assert_eq!(
        choose(Some("cuda-blackwell"), None, &nvidia(), WINDOWS),
        Err("unknown llama.cpp backend \"cuda-blackwell\"; choose one of auto, cpu, cuda, rocm, vulkan, metal".to_owned())
    );
    assert_eq!(
        choose(Some("cuda"), None, &intel(), WINDOWS),
        Err("a CUDA build needs an NVIDIA card that nvidia-smi can see".to_owned())
    );
    assert_eq!(
        choose(Some("rocm"), None, &amd(&[]), LINUX),
        Err(
            "a ROCm build needs an AMD card that ROCm's tools (rocminfo or hipinfo) can see"
                .to_owned()
        )
    );
    assert_eq!(
        choose(None, Some("sycl"), &intel(), WINDOWS),
        Err("this install records an unsupported llama.cpp backend choice (\"sycl\"); install with --backend to replace it".to_owned())
    );
}

/// OVERNIGHT-DECISIONS.md 179: a CUDA build asked for when nvidia-smi sees
/// a card but gives no CUDA version says so, instead of S-13.7's "no cuda
/// build is published".
#[test]
fn s13_6_cuda_asked_without_a_driver_cuda_version_says_so() {
    let mut card = nvidia();
    card.cuda_version = None;
    let refusal = "a CUDA build needs the CUDA version of the NVIDIA driver, and nvidia-smi did not report one".to_owned();
    assert_eq!(
        choose(Some("cuda"), None, &card, WINDOWS),
        Err(refusal.clone())
    );
    assert_eq!(choose(None, Some("cuda"), &card, WINDOWS), Err(refusal));
    // The automatic choice still picks cuda; the build pick steps down.
    assert_eq!(auto(&card, WINDOWS), "cuda");
}

#[test]
fn s1_6_s13_6_backend_names_are_checked_as_typed() {
    for name in ["auto", "cpu", "cuda", "rocm", "vulkan", "metal"] {
        assert_eq!(super::check_name(name), Ok(name.to_owned()));
    }
    for name in ["", "CPU", "cuda-blackwell", " cpu"] {
        assert_eq!(
            super::check_name(name),
            Err(format!(
                "unknown llama.cpp backend \"{name}\"; choose one of auto, cpu, cuda, rocm, vulkan, metal"
            ))
        );
    }
}
