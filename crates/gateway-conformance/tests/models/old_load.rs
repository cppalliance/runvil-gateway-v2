//! An old `[[local_model]]` entry's load settings reaching the model server
//! (C-12.3, S-11.1, S-11.5, S-11.6, S-10.29, S-11.25), checked from outside
//! through the command lines and environment the fake llama-server records.

use gateway_fakes::llama::{Control, RunRecord};

use super::tests::{finish, launch, runs, setup, slots_dir, toml_path, wait_for_list};

/// The options a start was given after the fixed start (S-1.7): what
/// follows `--no-webui`, with `\` written `/`.
fn load_options(run: &RunRecord) -> Vec<String> {
    let argv: Vec<String> = run
        .args
        .argv
        .iter()
        .map(|arg| arg.replace('\\', "/"))
        .collect();
    let fixed = argv.iter().position(|arg| arg == "--no-webui").unwrap();
    argv[fixed + 1..].to_vec()
}

/// The defaults every start ends with, as the fake's help lists them
/// (S-11.11).
fn defaults(setup: &super::tests::Setup) -> Vec<String> {
    let slots = toml_path(&slots_dir(&setup.home));
    [
        "--metrics",
        "--no-context-shift",
        "--slot-save-path",
        &slots,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// `words`, then `defaults`.
fn then(words: &[&str], defaults: &[String]) -> Vec<String> {
    words
        .iter()
        .map(|word| (*word).to_owned())
        .chain(defaults.iter().cloned())
        .collect()
}

#[test]
fn c12_3_s11_25_an_old_entry_starts_the_model_server_with_its_settings() {
    // As the existing Gateway's files write it: 99 layers, flash attention
    // off, two different memory formats and a longest reply.
    let old = "context = 8192\nparallel = 2\ngpu_layers = 99\nflash_attention = false\n\
               cache_type_k = \"q8_0\"\ncache_type_v = \"q4_0\"\nn_predict = 512\n";
    let setup = setup(
        "old_entry_load_settings",
        &Control::default(),
        &[("old", old)],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["old"]);
    let run = runs(&setup).remove(0);
    // In order, with no `--fit on`; a quantized value format is given as
    // `f16` with flash attention off (S-11.8).
    assert_eq!(
        load_options(&run),
        then(
            &[
                "-c",
                "8192",
                "--parallel",
                "2",
                "--n-gpu-layers",
                "99",
                "--fit",
                "off",
                "--flash-attn",
                "off",
                "--cache-type-k",
                "q8_0",
                "--cache-type-v",
                "f16",
                "--n-predict",
                "512",
            ],
            &defaults(&setup)
        )
    );
    assert_eq!(run.args.parallel, Some(2));
    assert_eq!(run.args.n_predict, Some(512));
    // Layers on the card: no card is hidden.
    assert_eq!(run.cuda_visible_devices, None);
    finish(setup, gateway);
}

#[test]
fn s11_6_gpu_layers_zero_runs_on_the_processor_only() {
    let setup = setup(
        "gpu_layers_zero",
        &Control::default(),
        &[("cpu", "gpu_layers = 0\n"), ("card", "gpu_layers = 4\n")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["cpu", "card"]);
    let runs = runs(&setup);
    let defaults = defaults(&setup);
    assert_eq!(
        load_options(&runs[0]),
        then(
            &["--n-gpu-layers", "0", "--fit", "off", "--flash-attn", "on"],
            &defaults
        )
    );
    // No NVIDIA card is used: only this model server's environment hides
    // them.
    assert_eq!(runs[0].cuda_visible_devices.as_deref(), Some("-1"));
    assert_eq!(
        load_options(&runs[1]),
        then(
            &["--n-gpu-layers", "4", "--fit", "off", "--flash-attn", "on"],
            &defaults
        )
    );
    assert_eq!(runs[1].cuda_visible_devices, None);
    finish(setup, gateway);
}

#[test]
fn s10_29_gpu_layers_minus_one_passes_no_layer_count() {
    let setup = setup(
        "gpu_layers_minus_one",
        &Control::default(),
        &[("itself", "gpu_layers = -1\n")],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["itself"]);
    let run = runs(&setup).remove(0);
    // llama.cpp's own fitting.
    assert_eq!(
        load_options(&run),
        then(&["--fit", "on", "--flash-attn", "on"], &defaults(&setup))
    );
    assert_eq!(run.cuda_visible_devices, None);
    finish(setup, gateway);
}

#[test]
fn s11_1_an_entry_without_load_keys_passes_none_of_them() {
    // Left out, and written with the values that mean the same: the model
    // server's own slots, fitting, flash attention on, no longest reply,
    // its own memory format.
    let setup = setup(
        "entry_without_load_keys",
        &Control::default(),
        &[
            ("plain", ""),
            (
                "same",
                "gpu_layers = \"auto\"\nflash_attention = true\nn_predict = -1\n",
            ),
        ],
        "",
    );
    let (gateway, found) = launch(&setup);
    wait_for_list(&found, &["plain", "same"]);
    let expected = then(&["--fit", "on", "--flash-attn", "on"], &defaults(&setup));
    for run in runs(&setup) {
        assert_eq!(load_options(&run), expected);
        assert_eq!(run.cuda_visible_devices, None);
        assert_eq!(run.args.parallel, None);
        assert_eq!(run.args.n_predict, None);
    }
    finish(setup, gateway);
}
