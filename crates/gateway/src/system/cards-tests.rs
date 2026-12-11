use super::Card;
use super::backend_of;
use super::parse;
use super::vendor;
#[test]
fn s12_6_s12_8_device_list_lines_are_cards_and_other_lines_are_ignored() {
    let output = "\
ggml_vulkan: Found 2 Vulkan devices:
ggml_vulkan: 0 = Intel(R) Arc(TM) 140V GPU (8GB) (Intel Corporation) | uma: 1 | fp16: 1
Available devices:
  Vulkan0: Intel(R) Arc(TM) 140V GPU (8GB) (9074 MiB, 8364 MiB free)
  Vulkan12: NVIDIA GeForce RTX 4090 (24564 MiB, 30000 MiB free)
  CUDA: no digits (10 MiB, 5 MiB free)
  ROCm1: AMD Radeon (1 MiB, 1 MiB free)
  HIP2: Instinct (1 MiB, 1 MiB free)
  SYCL0: Some card (1 MiB, 0 MiB free)
  Other device: spaced name (1 MiB, 1 MiB free)
  CPU: x (1 MiB, 1 MiB free)
  Vulkan3: missing numbers (MiB, 1 MiB free)
  Vulkan4: negative (-1 MiB, 1 MiB free)
";
    let cards = parse(output);
    let first = &cards[0];
    assert_eq!(
        first,
        &Card {
            index: 0,
            device: "Vulkan0".to_owned(),
            vendor: "intel",
            backend: "vulkan",
            name: "Intel(R) Arc(TM) 140V GPU (8GB)".to_owned(),
            total_bytes: 9074 * 1024 * 1024,
            free_bytes: 8364 * 1024 * 1024,
            integrated: None,
        }
    );
    let second = &cards[1];
    assert_eq!((second.index, second.vendor), (12, "nvidia"));
    assert_eq!(
        second.free_bytes, second.total_bytes,
        "free memory is capped at the total"
    );
    let shown: Vec<(&str, u32, &str, &str)> = cards
        .iter()
        .map(|card| (card.device.as_str(), card.index, card.backend, card.vendor))
        .collect();
    assert_eq!(
        shown,
        [
            ("Vulkan0", 0, "vulkan", "intel"),
            ("Vulkan12", 12, "vulkan", "nvidia"),
            ("CUDA", 0, "cuda", "other"),
            ("ROCm1", 1, "rocm", "amd"),
            ("HIP2", 2, "rocm", "amd"),
            ("SYCL0", 0, "sycl", "other"),
            ("CPU", 0, "unknown", "other"),
        ]
    );
}

#[test]
fn s12_6_metal_devices_are_apples_one_shared_card() {
    let cards =
        parse("MTL0: Apple M3 Max (49152 MiB, 49152 MiB free)\nMetal: x (1 MiB, 1 MiB free)");
    assert_eq!(cards.len(), 2);
    for card in &cards {
        assert_eq!(
            (card.index, card.vendor, card.backend, card.integrated),
            (0, "apple", "metal", Some(true))
        );
    }
}

#[test]
fn s12_8_the_maker_is_read_from_the_name_in_order() {
    for (name, expected) in [
        ("NVIDIA L4", "nvidia"),
        ("Quadro P1000", "nvidia"),
        ("Tesla T4", "nvidia"),
        ("Something RTX", "nvidia"),
        ("AMD Radeon RTX", "nvidia"),
        ("Radeon 780M", "amd"),
        ("AMD Instinct MI300", "amd"),
        ("Intel(R) Iris(R) Xe", "intel"),
        ("Arc(TM) A770", "intel"),
        ("Mesa UHD Graphics 620", "intel"),
        ("Apple M2", "apple"),
        ("llvmpipe", "other"),
    ] {
        assert_eq!(vendor(name), expected, "{name}");
    }
}

#[test]
fn s12_1_the_build_is_told_by_the_library_names_first_match_wins() {
    let build = |names: &[&str]| backend_of(names.iter().copied(), false);
    assert_eq!(
        build(&["ggml-base.dll", "ggml-vulkan.dll", "ggml-cuda.dll"]),
        "cuda"
    );
    assert_eq!(build(&["libggml-hip.so.1"]), "rocm");
    assert_eq!(build(&["ggml-rocm.dll"]), "rocm");
    assert_eq!(build(&["ggml-base.dll", "ggml-vulkan.dll"]), "vulkan");
    assert_eq!(build(&["libggml-metal.dylib"]), "metal");
    assert_eq!(build(&["ggml-sycl.dll"]), "sycl");
    assert_eq!(build(&["ggml-cpu-haswell.dll", "llama.dll"]), "cpu");
    assert_eq!(build(&["ggml-vulkan.txt", "llama-server.exe"]), "unknown");
    assert_eq!(build(&[]), "unknown");
    assert_eq!(backend_of(["ggml-cpu.dll"].into_iter(), true), "metal");
    assert_eq!(backend_of(["ggml-cuda.dll"].into_iter(), true), "cuda");
}
