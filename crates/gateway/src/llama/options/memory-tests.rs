//! How a model file is held in memory in a load's options (S-11.10,
//! S-11.13): a split of `options-tests.rs`, which would pass 500 lines.

use super::common_tests::HELP;
use super::common_tests::LEFT_OUT;
use super::common_tests::OLDER_HELP;
use super::common_tests::options;
use super::common_tests::own;
use super::common_tests::texts;
use crate::settings::Hold;
/// Both on.
const PINNED: Hold = Hold {
    pin_in_memory: true,
    reserve_ram: true,
};

/// `reserve_ram = false`.
const FREE: Hold = Hold {
    pin_in_memory: false,
    reserve_ram: false,
};

/// The memory variables S-11.10 names.
const VARIABLES: [&str; 6] = [
    "LLAMA_ARG_MLOCK",
    "LLAMA_ARG_MMAP",
    "LLAMA_ARG_NO_MMAP",
    "LLAMA_ARG_LOAD_MODE",
    "LLAMA_ARG_DIO",
    "LLAMA_ARG_DIRECT_IO",
];

fn mapped(value: &str, help: Option<&str>, hold: Hold) -> Vec<String> {
    own(&format!("memory_mapping = \"{value}\"\n"), help, hold)
}

#[test]
fn s11_10_memory_mapping_with_and_without_load_mode() {
    assert!(mapped("auto", Some(HELP), LEFT_OUT).is_empty());
    assert!(own("", Some(HELP), LEFT_OUT).is_empty());
    assert_eq!(
        mapped(" Mmap-Mlock ", Some(HELP), LEFT_OUT),
        ["--load-mode", "mmap+mlock"]
    );
    assert_eq!(
        mapped("direct-io", Some(HELP), LEFT_OUT),
        ["--load-mode", "dio"]
    );
    assert_eq!(
        mapped("mmap", Some(HELP), LEFT_OUT),
        ["--load-mode", "mmap"]
    );
    assert_eq!(
        mapped("mlock", Some(HELP), LEFT_OUT),
        ["--load-mode", "mlock"]
    );
    // A help that could not be read counts as listing `--load-mode`
    // (S-11.13).
    assert_eq!(mapped("none", None, LEFT_OUT), ["--load-mode", "none"]);
    // A build without it.
    assert_eq!(mapped("none", Some(OLDER_HELP), LEFT_OUT), ["--no-mmap"]);
    assert_eq!(
        mapped("mlock", Some(OLDER_HELP), LEFT_OUT),
        ["--no-mmap", "--mlock"]
    );
    assert_eq!(
        mapped("mmap-mlock", Some(OLDER_HELP), LEFT_OUT),
        ["--mlock"]
    );
    assert!(mapped("mmap", Some(OLDER_HELP), LEFT_OUT).is_empty());
    assert!(mapped("direct-io", Some(OLDER_HELP), LEFT_OUT).is_empty());
    // Neither setting removes a variable or takes anything out.
    let plain = options(
        "memory_mapping = \"mlock\"\nextra_args = [\"--threads\", \"2\"]\n",
        Some(HELP),
        LEFT_OUT,
    );
    assert!(plain.removed_env.is_empty());
    assert_eq!(plain.extra_args, ["--threads", "2"]);
}

#[test]
fn s11_10_s11_3_a_memory_option_in_extra_args_leaves_out_the_gateways() {
    for extra in [
        vec!["-lm", "mmap"],
        vec!["--no-mmap"],
        vec!["--mlock"],
        vec!["--load_mode=mmap"],
        vec!["-dio"],
    ] {
        let written: Vec<String> = extra.iter().map(|item| format!("\"{item}\"")).collect();
        let lines = format!(
            "memory_mapping = \"none\"\nextra_args = [{}]\n",
            written.join(", ")
        );
        let options = options(&lines, Some(HELP), LEFT_OUT);
        let args = texts(&options.args);
        // Theirs kept as written, last; none of the Gateway's.
        assert_eq!(options.extra_args, extra);
        assert_eq!(args[..1], ["--metrics"], "{args:?}");
    }
}

#[test]
fn s11_10_s11_13_pinned_models_are_locked_and_memory_options_taken_out() {
    let lines = "memory_mapping = \"none\"\n\
                 extra_args = [\"--mlock\", \"--no-mmap\", \"--mmap\", \"--direct-io\", \"-dio\", \
                 \"--no-direct-io\", \"--load-mode\", \"none\", \"-lm=dio\", \"--load_mode\", \"mmap\", \
                 \"-lm\", \"mlock\", \"-t\", \"2\"]\n";
    let pinned = options(lines, Some(HELP), PINNED);
    assert_eq!(pinned.extra_args, ["-t", "2"]);
    let args = texts(&pinned.args);
    assert_eq!(args, ["--load-mode", "mmap+mlock", "--metrics", "-t", "2"]);
    // `memory_mapping` is not used; `--mlock` on a build without
    // `--load-mode`; nothing when the help could not be read (S-11.13).
    assert_eq!(own(lines, Some(OLDER_HELP), PINNED), ["--mlock"]);
    assert!(own(lines, None, PINNED).is_empty());
    assert_eq!(options(lines, None, PINNED).extra_args, ["-t", "2"]);
    assert_eq!(texts(&pinned.removed_env), VARIABLES);
}

#[test]
fn s11_10_without_reserve_ram_locking_is_taken_out_whatever_pin_in_memory_says() {
    let lines = "extra_args = [\"--mlock\", \"--no-mmap\", \"--no-direct-io\", \"-lm\", \"mlock\", \
                 \"--load-mode=mmap+mlock\", \"--load-mode\", \"none\", \"--mmap\", \"-dio\", \
                 \"--load-mode\", \"dio\", \"-lm\", \"mmap\"]\n";
    for hold in [
        FREE,
        Hold {
            pin_in_memory: true,
            reserve_ram: false,
        },
    ] {
        let free = options(lines, Some(HELP), hold);
        assert_eq!(
            free.extra_args,
            ["--mmap", "-dio", "--load-mode", "dio", "-lm", "mmap"]
        );
        assert_eq!(texts(&free.removed_env), VARIABLES);
    }
    // A locking `memory_mapping` is not used; another applies.
    for value in ["none", "mlock", "mmap-mlock"] {
        assert!(mapped(value, Some(HELP), FREE).is_empty(), "{value}");
        assert!(mapped(value, Some(OLDER_HELP), FREE).is_empty(), "{value}");
    }
    assert_eq!(mapped("mmap", Some(HELP), FREE), ["--load-mode", "mmap"]);
    assert_eq!(mapped("direct-io", None, FREE), ["--load-mode", "dio"]);
}
