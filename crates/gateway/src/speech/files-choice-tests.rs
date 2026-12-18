use super::CXX_RUNTIMES;
use super::FEATURES;
use super::Look;
use super::choose;
use super::chosen;
use super::gcc12_in;
use super::gcc12_runtime;
use crate::llama::scratch::Scratch;
use crate::settings::Backend;
use gateway_platform::{HardwareTools, NvidiaCard as Card, NvidiaMigSlice};
use std::fs;
use std::path::Path;
fn card(uuid: &str, driver: u32, kind: &str) -> Card {
    Card {
        uuid: uuid.to_owned(),
        driver: Some(driver),
        kind: kind.to_owned(),
    }
}

/// A Windows card the CUDA build suits, and one it does not.
fn good(uuid: &str) -> Card {
    card(uuid, 580, "8.6")
}
fn bad(uuid: &str) -> Card {
    card(uuid, 580, "7.5")
}

/// The build `auto` takes on `os` x86-64 with `look`, every feature there.
fn auto(os: &str, look: Look) -> &'static str {
    choose(os, "x86_64", Backend::Auto, || look, |_| true)
        .unwrap()
        .name
}

/// The build `auto` takes on Windows with `cards` and `CUDA_VISIBLE_DEVICES`
/// `visible`, the card list `slices` holding the MIG slices.
fn visible(cards: Vec<Card>, slices: &[(&str, &str)], visible: &str) -> &'static str {
    auto(
        "windows",
        Look {
            cards,
            slices: slices
                .iter()
                .map(|(slice, card)| NvidiaMigSlice {
                    slice_uuid: (*slice).to_owned(),
                    card_uuid: (*card).to_owned(),
                })
                .collect(),
            visible: Some(visible.to_owned()),
            gcc12: false,
        },
    )
}

fn never() -> Look {
    panic!("the computer was looked at")
}

#[test]
fn s23_4_cpu_is_taken_as_asked() {
    for (os, build) in [("windows", "windows-x86_64"), ("linux", "linux-x86_64")] {
        let got = choose(os, "x86_64", Backend::Cpu, never, |_| true).unwrap();
        assert_eq!(got.name, build);
    }
}

#[test]
fn s23_4_cuda_is_taken_as_asked_without_checking_anything() {
    for (os, build) in [
        ("windows", "windows-x86_64-cuda"),
        ("linux", "linux-x86_64-cuda"),
    ] {
        let got = choose(os, "x86_64", Backend::Cuda, never, |_| true).unwrap();
        assert_eq!(got.name, build);
    }
}

// The old bug runvil-gateway#21:
// https://github.com/cppalliance/runvil-gateway/issues/21
#[test]
fn s23_4_a_computer_without_an_nvidia_card_gets_the_cpu_build() {
    assert_eq!(auto("windows", Look::default()), "windows-x86_64");
    let linux = Look {
        gcc12: true,
        ..Look::default()
    };
    assert_eq!(auto("linux", linux), "linux-x86_64");
}

#[test]
fn s23_4_auto_without_nvidia_smi_takes_a_cpu_build_on_this_computer() {
    // RUNVIL_NVIDIA_SMI names a missing file, so no real tool runs.
    let dir = Scratch::new("speech-choice-no-tool");
    let tools = HardwareTools::default().with_nvidia_smi(dir.join("missing-nvidia-smi"));
    let build = chosen(Backend::Auto, &tools).unwrap();
    assert!(!build.name.ends_with("-cuda"), "{}", build.name);
}

#[test]
fn s23_4_auto_on_windows_needs_driver_580() {
    let look = |driver: Option<u32>| Look {
        cards: vec![Card {
            driver,
            ..good("GPU-1")
        }],
        ..Look::default()
    };
    assert_eq!(auto("windows", look(Some(579))), "windows-x86_64");
    assert_eq!(auto("windows", look(Some(580))), "windows-x86_64-cuda");
    assert_eq!(auto("windows", look(Some(591))), "windows-x86_64-cuda");
    assert_eq!(auto("windows", look(None)), "windows-x86_64");
}

#[test]
fn s23_4_auto_on_linux_needs_driver_570() {
    let look = |driver: u32| Look {
        cards: vec![card("GPU-1", driver, "7.5")],
        gcc12: true,
        ..Look::default()
    };
    assert_eq!(auto("linux", look(569)), "linux-x86_64");
    assert_eq!(auto("linux", look(570)), "linux-x86_64-cuda");
}

#[test]
fn s23_4_auto_on_windows_takes_only_the_listed_card_kinds() {
    for (kind, build) in [
        ("8.6", "windows-x86_64-cuda"),
        ("8.9", "windows-x86_64-cuda"),
        ("12.0", "windows-x86_64-cuda"),
        ("12.1", "windows-x86_64-cuda"),
        ("7.5", "windows-x86_64"),
        ("8.0", "windows-x86_64"),
        ("9.0", "windows-x86_64"),
        ("12.2", "windows-x86_64"),
    ] {
        let look = Look {
            cards: vec![card("GPU-1", 580, kind)],
            ..Look::default()
        };
        assert_eq!(auto("windows", look), build, "card kind {kind}");
    }
}

#[test]
fn s23_4_auto_on_linux_takes_any_card_kind_with_gcc_12() {
    let look = |gcc12: bool| Look {
        cards: vec![card("GPU-1", 570, "7.5")],
        gcc12,
        ..Look::default()
    };
    assert_eq!(auto("linux", look(true)), "linux-x86_64-cuda");
    assert_eq!(auto("linux", look(false)), "linux-x86_64");
}

#[test]
fn s23_4_gcc_12s_runtime_is_known_by_its_symbol_version() {
    assert!(gcc12_runtime(b"..GLIBCXX_3.4.29\0GLIBCXX_3.4.30\0.."));
    assert!(!gcc12_runtime(b"..GLIBCXX_3.4.29\0GLIBCXX_3.4.3\0.."));
    assert!(!gcc12_runtime(b""));
}

#[test]
fn s23_4_gcc_12s_runtime_is_found_in_the_system_paths() {
    let dir = Scratch::new("speech-gcc12-paths");
    let newer = dir.join("newer-libstdc++.so.6");
    let older = dir.join("older-libstdc++.so.6");
    let missing = dir.join("missing-libstdc++.so.6");
    fs::write(&newer, b"..GLIBCXX_3.4.29\0GLIBCXX_3.4.30\0..").unwrap();
    fs::write(&older, b"..GLIBCXX_3.4.29\0..").unwrap();
    // The first readable runtime counts, skipping paths that are missing.
    assert!(gcc12_in(&[missing.as_path(), newer.as_path()]));
    assert!(gcc12_in(&[newer.as_path(), older.as_path()]));
    assert!(!gcc12_in(&[older.as_path(), newer.as_path()]));
    assert!(!gcc12_in(&[missing.as_path(), older.as_path()]));
    assert!(!gcc12_in(&[missing.as_path()]));
    let none: &[&Path] = &[];
    assert!(!gcc12_in(none));
}

#[test]
fn s23_4_linux_cpp_runtime_paths_cover_the_common_distributions() {
    for path in [
        "/usr/lib64/libstdc++.so.6",
        "/lib64/libstdc++.so.6",
        "/usr/lib/libstdc++.so.6",
        "/lib/libstdc++.so.6",
    ] {
        assert!(CXX_RUNTIMES.contains(&path), "{path}");
    }
    #[cfg(target_arch = "x86_64")]
    {
        for path in [
            "/usr/lib/x86_64-linux-gnu/libstdc++.so.6",
            "/lib/x86_64-linux-gnu/libstdc++.so.6",
        ] {
            assert!(CXX_RUNTIMES.contains(&path), "{path}");
        }
        for path in [
            "/usr/lib/aarch64-linux-gnu/libstdc++.so.6",
            "/lib/aarch64-linux-gnu/libstdc++.so.6",
        ] {
            assert!(!CXX_RUNTIMES.contains(&path), "{path}");
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        for path in [
            "/usr/lib/aarch64-linux-gnu/libstdc++.so.6",
            "/lib/aarch64-linux-gnu/libstdc++.so.6",
        ] {
            assert!(CXX_RUNTIMES.contains(&path), "{path}");
        }
        for path in [
            "/usr/lib/x86_64-linux-gnu/libstdc++.so.6",
            "/lib/x86_64-linux-gnu/libstdc++.so.6",
        ] {
            assert!(!CXX_RUNTIMES.contains(&path), "{path}");
        }
    }
}

#[test]
fn s23_4_with_several_cards_every_visible_one_must_suit() {
    let look = |cards: Vec<Card>| Look {
        cards,
        ..Look::default()
    };
    assert_eq!(
        auto("windows", look(vec![good("GPU-1"), good("GPU-2")])),
        "windows-x86_64-cuda"
    );
    assert_eq!(
        auto("windows", look(vec![good("GPU-1"), bad("GPU-2")])),
        "windows-x86_64"
    );
}

#[test]
fn s23_4_cuda_visible_devices_by_number() {
    let cards = || vec![bad("GPU-1"), good("GPU-2")];
    assert_eq!(visible(cards(), &[], "1"), "windows-x86_64-cuda");
    assert_eq!(visible(cards(), &[], "0"), "windows-x86_64");
    assert_eq!(visible(cards(), &[], "0,1"), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_by_gpu_identifier() {
    let cards = || vec![bad("GPU-aaaa-1111"), good("GPU-bbbb-2222")];
    assert_eq!(
        visible(cards(), &[], "GPU-bbbb-2222"),
        "windows-x86_64-cuda"
    );
    assert_eq!(visible(cards(), &[], "GPU-aaaa-1111"), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_by_the_unique_start_of_an_identifier() {
    let cards = || vec![bad("GPU-aaaa-1111"), good("GPU-abbb-2222")];
    assert_eq!(visible(cards(), &[], "GPU-ab"), "windows-x86_64-cuda");
    // A start two cards share names neither, so every card is hidden.
    let both_good = vec![good("GPU-aaaa-1111"), good("GPU-abbb-2222")];
    assert_eq!(visible(both_good, &[], "GPU-a"), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_by_mig_slice_counts_its_card() {
    let cards = || vec![bad("GPU-aaaa"), good("GPU-bbbb")];
    let slices = [("MIG-1111", "GPU-aaaa"), ("MIG-2222", "GPU-bbbb")];
    assert_eq!(visible(cards(), &slices, "MIG-2222"), "windows-x86_64-cuda");
    assert_eq!(visible(cards(), &slices, "MIG-1111"), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_empty_hides_every_card() {
    assert_eq!(visible(vec![good("GPU-1")], &[], ""), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_minus_one_hides_every_card() {
    assert_eq!(visible(vec![good("GPU-1")], &[], "-1"), "windows-x86_64");
}

#[test]
fn s23_4_cuda_visible_devices_naming_no_card_hides_every_card() {
    for value in ["GPU-zzzz", "MIG-zzzz", "1", "nothing"] {
        assert_eq!(
            visible(vec![good("GPU-1")], &[], value),
            "windows-x86_64",
            "{value}"
        );
    }
}

#[test]
fn s23_4_cuda_visible_devices_stops_at_the_first_entry_naming_no_card() {
    // As CUDA itself reads the list (the conductor's ruling).
    let cards = || vec![good("GPU-1"), bad("GPU-2")];
    assert_eq!(visible(cards(), &[], "-1,0"), "windows-x86_64");
    assert_eq!(visible(cards(), &[], "GPU-unknown,0"), "windows-x86_64");
    assert_eq!(
        visible(cards(), &[], "0,GPU-unknown"),
        "windows-x86_64-cuda"
    );
    // Card 1, after the entry naming no card, is not counted.
    assert_eq!(
        visible(cards(), &[], "0,GPU-unknown,1"),
        "windows-x86_64-cuda"
    );
}

#[test]
fn s23_4_other_systems_have_one_build_and_ignore_the_setting() {
    for (os, arch, build) in [
        ("macos", "aarch64", "macos-aarch64-metal"),
        ("macos", "x86_64", "macos-x86_64"),
        ("linux", "aarch64", "linux-aarch64"),
    ] {
        for backend in [Backend::Auto, Backend::Cpu, Backend::Cuda] {
            let got = choose(os, arch, backend, never, |_| true).unwrap();
            assert_eq!(got.name, build, "{os} {arch} {backend:?}");
        }
    }
}

#[test]
fn s23_4_only_the_listed_64_bit_systems_are_served() {
    for (os, arch) in [
        ("windows", "aarch64"),
        ("windows", "x86"),
        ("linux", "x86"),
        ("freebsd", "x86_64"),
    ] {
        let refusal = choose(os, arch, Backend::Auto, never, |_| true).unwrap_err();
        assert!(refusal.contains(&format!("{os} {arch}")), "{refusal}");
    }
}

#[test]
fn s23_4_a_missing_processor_feature_is_named_with_the_build() {
    for missing in FEATURES {
        let refusal =
            choose("windows", "x86_64", Backend::Cpu, never, |f| f != missing).unwrap_err();
        assert_eq!(
            refusal,
            format!(
                "The speech runtime build windows-x86_64 needs processor features this computer does not have: {missing}."
            )
        );
    }
    let refusal = choose("macos", "x86_64", Backend::Auto, never, |f| {
        f != "AVX2" && f != "FMA"
    })
    .unwrap_err();
    assert!(refusal.ends_with(
        "macos-x86_64 needs processor features this computer does not have: AVX2, FMA."
    ));
    // ARM builds need none of them.
    assert!(choose("macos", "aarch64", Backend::Auto, never, |_| false).is_ok());
}
