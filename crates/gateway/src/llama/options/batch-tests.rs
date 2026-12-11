//! Batch sizes, checkpoints and the prompt cache in a load's options
//! (S-11.9, S-11.13): a split of `options-tests.rs`, which would pass 500
//! lines.

use super::common_tests::HELP;
use super::common_tests::LEFT_OUT;
use super::common_tests::OLDER_HELP;
use super::common_tests::own;
/// A help with neither checkpoint option nor `--cache-ram`.
const BARE_HELP: &str = "-b,    --batch-size N                   logical maximum batch size\n";

fn batch(lines: &str, help: Option<&str>) -> Vec<String> {
    own(lines, help, LEFT_OUT)
}

#[test]
fn s11_9_the_batch_is_the_largest_of_n_batch_2_and_the_request_slots() {
    assert_eq!(
        batch("n_batch = 512\n", Some(HELP)),
        ["--batch-size", "512"]
    );
    // `parallel` left out: the model server's own slots, 4 when the help
    // lists `--kv-unified` or could not be read, else 1 (ruling 4 of
    // PLAN-12.md, S-11.14), and never below 2.
    assert_eq!(batch("n_batch = 1\n", Some(HELP)), ["--batch-size", "4"]);
    assert_eq!(batch("n_batch = 1\n", None), ["--batch-size", "4"]);
    assert_eq!(
        batch("n_batch = 1\n", Some(OLDER_HELP)),
        ["--batch-size", "2"]
    );
    assert_eq!(
        batch("n_batch = 3\n", Some(OLDER_HELP)),
        ["--batch-size", "3"]
    );
    // `parallel`'s slots.
    assert_eq!(
        batch("n_batch = 8\nparallel = 16\n", Some(HELP)),
        ["--parallel", "16", "--batch-size", "16"]
    );
    assert_eq!(
        batch("n_batch = 64\nparallel = 16\n", Some(HELP)),
        ["--parallel", "16", "--batch-size", "64"]
    );
    // Slots `extra_args` set are the ones the model server takes, as the
    // last use counts (S-11.3)...
    assert_eq!(
        batch("n_batch = 8\nextra_args = [\"-np\", \"12\"]\n", Some(HELP)),
        ["--batch-size", "12"]
    );
    assert_eq!(
        batch(
            "n_batch = 4\nparallel = 2\nextra_args = [\"--n-parallel\", \"6\"]\n",
            Some(HELP)
        ),
        ["--parallel", "2", "--batch-size", "6"]
    );
    // ...and its own number when their value is not a whole number from 1.
    assert_eq!(
        batch(
            "n_batch = 1\nextra_args = [\"--parallel\", \"-1\"]\n",
            Some(HELP)
        ),
        ["--batch-size", "4"]
    );
}

#[test]
fn s11_9_s11_3_left_out_or_set_by_extra_args_gives_none_of_the_gateways() {
    assert!(batch("", Some(HELP)).is_empty());
    assert!(batch("", None).is_empty());
    let set = "n_batch = 64\nn_ubatch = 256\nctx_checkpoints = 2\ncache_ram = 64\n";
    for extra in [
        r#"["--batch-size", "32", "-ub", "8", "--ctx-checkpoints", "1", "--cache-ram", "0"]"#,
        r#"["--batch_size=32", "--ubatch-size", "8", "--swa-checkpoints", "1", "--cache_ram", "0"]"#,
    ] {
        let lines = format!("{set}extra_args = {extra}\n");
        assert!(batch(&lines, Some(HELP)).is_empty(), "{extra}");
    }
}

#[test]
fn s11_9_s11_13_the_micro_batch_checkpoints_and_prompt_cache_as_the_build_has_them() {
    let lines = "n_ubatch = 256\nctx_checkpoints = 0\ncache_ram = -1\n";
    assert_eq!(
        batch(lines, Some(HELP)),
        [
            "--ubatch-size",
            "256",
            "--ctx-checkpoints",
            "0",
            "--cache-ram",
            "-1"
        ]
    );
    // The older checkpoints name only, and no `--cache-ram`: that one is
    // left out (with an information line in the log).
    assert_eq!(
        batch(lines, Some(OLDER_HELP)),
        ["--ubatch-size", "256", "--swa-checkpoints", "0"]
    );
    // Neither checkpoints name: left out too.
    assert_eq!(batch(lines, Some(BARE_HELP)), ["--ubatch-size", "256"]);
    // A help that could not be read counts as having them (S-11.13).
    assert_eq!(
        batch(lines, None),
        [
            "--ubatch-size",
            "256",
            "--ctx-checkpoints",
            "0",
            "--cache-ram",
            "-1"
        ]
    );
    let both = "--ctx-checkpoints N  new name\n--swa-checkpoints N  old name\n";
    assert_eq!(
        batch("ctx_checkpoints = 5\n", Some(both)),
        ["--ctx-checkpoints", "5"]
    );
}
