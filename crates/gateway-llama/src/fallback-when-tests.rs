use super::OPTIONS;
use super::Placement;
use super::VARIABLES;
use super::automatic;
use super::automatic_placement;
use super::hard_crash;
use crate::find::Record;
use std::ffi::OsString;
fn nothing(_: &str) -> Option<OsString> {
    None
}

fn placement<'a>(
    extra_args: &'a [String],
    env: &'a dyn Fn(&str) -> Option<OsString>,
) -> Placement<'a> {
    Placement {
        gpu_layers: None,
        gpus: 0,
        tensor_split: false,
        n_cpu_moe: None,
        extra_args,
        model_env: &[],
        env,
    }
}

fn record(choice: Option<&str>, unavailable: bool) -> Record {
    Record::new(crate::find::RecordFields {
        tag: "b1".to_owned(),
        backend: crate::find::Backend::Vulkan,
        asset: "a.zip".to_owned(),
        sha256: "0".repeat(64),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: choice.map(str::to_owned),
        backend_choice_unavailable: unavailable,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

#[test]
fn s13_35_only_own_automatic_vulkan_with_automatic_placement() {
    // The record (S-13.19, S-13.20): `auto`, marked unavailable, or an old
    // record without a choice count as automatic; a build chosen by hand
    // does not.
    assert!(automatic(&record(Some("auto"), false)));
    assert!(automatic(&record(None, false)));
    assert!(automatic(&record(Some("cuda"), true)));
    assert!(!automatic(&record(Some("vulkan"), false)));
    assert!(!automatic(&record(Some("cpu"), false)));

    // No settings, no options, no variables: automatic.
    assert!(automatic_placement(&placement(&[], &nothing)));
    assert!(automatic_placement(&Placement {
        n_cpu_moe: Some(0),
        ..placement(&[], &nothing)
    }));
    for by_hand in [
        Placement {
            gpu_layers: Some(0),
            ..placement(&[], &nothing)
        },
        Placement {
            gpus: 1,
            ..placement(&[], &nothing)
        },
        Placement {
            tensor_split: true,
            ..placement(&[], &nothing)
        },
        Placement {
            n_cpu_moe: Some(2),
            ..placement(&[], &nothing)
        },
    ] {
        assert!(!automatic_placement(&by_hand));
    }

    // Each option in `extra_args`, alone, with `=value`, and with `_`.
    for option in OPTIONS {
        let name = option.trim_start_matches('-');
        let dashes = &option[..option.len() - name.len()];
        for written in [
            option.to_owned(),
            format!("{option}=1"),
            format!("{dashes}{}", name.replace('-', "_")),
        ] {
            let args = vec!["--jinja".to_owned(), written.clone(), "1".to_owned()];
            assert!(
                !automatic_placement(&placement(&args, &nothing)),
                "{written}"
            );
        }
    }
    let underscores = vec!["--n_gpu_layers".to_owned(), "99".to_owned()];
    assert!(!automatic_placement(&placement(&underscores, &nothing)));
    // Other options, and values that look like options, do not count.
    let others = vec![
        "--threads".to_owned(),
        "4".to_owned(),
        "-np".to_owned(),
        "2".to_owned(),
        "--fitness".to_owned(),
        "fit".to_owned(),
    ];
    assert!(automatic_placement(&placement(&others, &nothing)));

    // Each variable, set and not empty; empty does not count.
    for variable in VARIABLES {
        let set = move |name: &str| (name == variable).then(|| OsString::from("1"));
        assert!(!automatic_placement(&placement(&[], &set)), "{variable}");
        let empty = move |name: &str| (name == variable).then(OsString::new);
        assert!(automatic_placement(&placement(&[], &empty)), "{variable}");
    }
    let other = |name: &str| (name == "LLAMA_ARG_THREADS").then(|| OsString::from("4"));
    assert!(automatic_placement(&placement(&[], &other)));
}

#[test]
fn s13_37_hard_crash_codes() {
    let code = |value: u32| Some(i32::from_ne_bytes(value.to_ne_bytes()));
    if cfg!(windows) {
        for crash in [
            0xC000_0005,
            0xC000_001D,
            0xC000_0409,
            0xC000_0000,
            0xFFFF_FFFF,
            3,
        ] {
            assert!(hard_crash(code(crash), None), "{crash:#x}");
        }
        for ordinary in [0, 1, 2, 4, 127, 0xBFFF_FFFF] {
            assert!(!hard_crash(code(ordinary), None), "{ordinary:#x}");
        }
        assert!(!hard_crash(None, None));
    } else {
        for signal in [4, 6, 8, 11] {
            assert!(hard_crash(None, Some(signal)), "{signal}");
        }
        // A kill (SIGKILL, SIGTERM) or an error exit is not.
        assert!(!hard_crash(None, Some(9)));
        assert!(!hard_crash(None, Some(15)));
        assert!(!hard_crash(code(3), None));
    }
}

#[test]
fn s13_35_s11_6_s10_29_an_entrys_gpu_layers_count_as_placement_by_hand() {
    use crate::options::GpuLayers;

    // `"auto"` (or left out) is automatic; -1 and any count are set.
    for (layers, automatic) in [
        (GpuLayers::Auto, true),
        (GpuLayers::LlamaCpp, false),
        (GpuLayers::Layers(0), false),
        (GpuLayers::Layers(99), false),
    ] {
        let set = Placement {
            gpu_layers: layers.setting(),
            ..placement(&[], &nothing)
        };
        assert_eq!(automatic_placement(&set), automatic, "{layers:?}");
    }
}

#[test]
fn s13_35_a_loads_extra_args_and_env_are_read() {
    use crate::options::LoadOptions;
    // The Gateway's own environment, as a test sets it.
    let gateway = |name: &str| (name == "LLAMA_ARG_FIT").then(|| OsString::from("on"));
    let plain = LoadOptions::default();
    assert!(automatic_placement(&Placement::of_load(
        None, &plain, &nothing
    )));
    // The Gateway's environment counts when the model's does not set it.
    assert!(!automatic_placement(&Placement::of_load(
        None, &plain, &gateway
    )));
    // The model server's environment: the model's `env` first, so an empty
    // value there hides the Gateway's.
    let emptied = LoadOptions {
        env: vec![(OsString::from("LLAMA_ARG_FIT"), OsString::new())],
        ..LoadOptions::default()
    };
    assert!(automatic_placement(&Placement::of_load(
        None, &emptied, &gateway
    )));
    let by_env = LoadOptions {
        env: vec![(
            OsString::from("LLAMA_ARG_N_GPU_LAYERS"),
            OsString::from("5"),
        )],
        ..LoadOptions::default()
    };
    assert!(!automatic_placement(&Placement::of_load(
        None, &by_env, &nothing
    )));
    // The model's `extra_args`, not the Gateway's own options.
    let by_args = LoadOptions {
        extra_args: vec!["-ngl".to_owned(), "5".to_owned()],
        ..LoadOptions::default()
    };
    assert!(!automatic_placement(&Placement::of_load(
        None, &by_args, &nothing
    )));
    let own_fit = LoadOptions {
        args: vec![OsString::from("--fit"), OsString::from("on")],
        ..LoadOptions::default()
    };
    assert!(automatic_placement(&Placement::of_load(
        None, &own_fit, &nothing
    )));
    assert!(!automatic_placement(&Placement::of_load(
        Some(3),
        &plain,
        &nothing
    )));
}
