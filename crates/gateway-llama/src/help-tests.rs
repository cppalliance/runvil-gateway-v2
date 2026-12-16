use super::Cache;
use super::Help;
use super::Listed;
use super::flash_attention;
use super::memory_formats;
use super::option_column;
use super::probe as read;
#[cfg(windows)]
use super::read_from;
use super::slots_folder;
use super::start_up_defaults;
use crate::scratch::Scratch;
use std::cell::Cell;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;
/// A piece of llama-server's own help (build b12503's layout).
const REAL_LAYOUT: &str = "\
----- common params -----

-h,    --help, --usage                  print usage and exit
--version                               show version and build info
-c,    --ctx-size N                     size of the prompt context (default: 4096, 0 = loaded
                                        from model)
                                        (env: LLAMA_ARG_CTX_SIZE)
-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default:
                                        'auto')
--context-shift, --no-context-shift     whether to use context shift on infinite text generation
-ngl,  --gpu-layers, --n-gpu-layers N   max. number of layers to store in VRAM
--metrics                               enable prometheus compatible metrics endpoint
--slot-save-path PATH                   path to save slot kv cache (default: disabled)
  -x  an indented line names nothing
";

fn texts(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn s11_13_options_are_named_in_the_option_column_of_lines_beginning_with_a_dash() {
    let help = Help::parse(REAL_LAYOUT);
    assert_ne!(help, Help::unread());
    for name in [
        "-h",
        "--help",
        "--usage",
        "--version",
        "-c",
        "--ctx-size",
        "-fa",
        "--flash-attn",
        "--context-shift",
        "--no-context-shift",
        "-ngl",
        "--gpu-layers",
        "--n-gpu-layers",
        "--metrics",
        "--slot-save-path",
    ] {
        assert!(help.lists(name), "{name}");
    }
    // Section lines, descriptions and indented lines name nothing.
    for name in ["-----", "--common", "-x", "print", "N", "--env"] {
        assert!(!help.lists(name), "{name}");
    }
    assert_eq!(
        help.option("--flash-attn"),
        Listed::Yes { takes_value: true }
    );
    assert_eq!(
        help.option("--no-context-shift"),
        Listed::Yes { takes_value: false }
    );
    assert_eq!(help.option("--help"), Listed::Yes { takes_value: false });
    assert_eq!(help.option("-ngl"), Listed::Yes { takes_value: true });
    assert_eq!(help.option("--mlock"), Listed::No);
    assert_eq!(Help::unread().option("--metrics"), Listed::Unknown);
    assert!(!Help::unread().lists("--metrics"));
}

#[test]
fn s11_13_a_value_placeholder_is_one_space_after_the_last_name() {
    assert_eq!(
        option_column("--fit [on|off]   fit unset arguments"),
        (vec!["--fit"], true)
    );
    assert_eq!(
        option_column("-fa,   --flash-attn                     enable Flash Attention"),
        (vec!["-fa", "--flash-attn"], false)
    );
    assert_eq!(option_column("--jinja"), (vec!["--jinja"], false));
    assert_eq!(option_column(" --jinja  use jinja"), (vec![], false));
    assert_eq!(option_column("-1 a number"), (vec![], false));
}

#[test]
fn s11_8_flash_attention_follows_the_help() {
    assert_eq!(
        texts(&flash_attention(&Help::parse(REAL_LAYOUT), true)),
        ["--flash-attn", "on"]
    );
    let bare = Help::parse("-fa,   --flash-attn                     enable Flash Attention\n");
    assert_eq!(texts(&flash_attention(&bare, true)), ["--flash-attn"]);
    let without = Help::parse("--metrics                               metrics\n");
    assert!(flash_attention(&without, true).is_empty());
    assert!(flash_attention(&without, false).is_empty());
    // A help that could not be read: as if the build had it (S-11.13).
    assert_eq!(
        texts(&flash_attention(&Help::unread(), true)),
        ["--flash-attn", "on"]
    );
}

#[test]
fn s11_11_the_start_up_defaults_follow_the_help() {
    let slots = Path::new("C:/home/.runvil/gateway-v2/runtime/llama-slots");
    assert_eq!(
        texts(&start_up_defaults(&Help::parse(REAL_LAYOUT), Some(slots))),
        [
            "--metrics",
            "--no-context-shift",
            "--slot-save-path",
            "C:/home/.runvil/gateway-v2/runtime/llama-slots",
        ]
    );
    // `--metrics` is given whatever the help says; the others only when it
    // was read and lists them (S-11.13).
    assert_eq!(
        texts(&start_up_defaults(&Help::unread(), None)),
        ["--metrics"]
    );
    let without = Help::parse("--jinja                                 jinja\n");
    assert_eq!(texts(&start_up_defaults(&without, None)), ["--metrics"]);
}

#[test]
fn s11_11_the_slots_folder_is_created_only_when_the_help_lists_the_option() {
    let scratch = Scratch::new("slots");
    let folder = scratch.join("runtime").join("llama-slots");
    assert_eq!(slots_folder(&Help::unread(), &folder), None);
    assert_eq!(
        slots_folder(&Help::parse("--jinja   jinja\n"), &folder),
        None
    );
    assert!(!folder.exists());
    let found = slots_folder(&Help::parse(REAL_LAYOUT), &folder).unwrap();
    assert_eq!(found, folder);
    assert!(found.is_absolute());
    assert!(folder.is_dir());
}

#[cfg(windows)]
#[test]
fn s11_11_a_slots_folder_that_is_not_plain_ascii_is_left_out_on_windows() {
    let scratch = Scratch::new("slots-ascii");
    let folder = scratch.join("Bjørn").join("llama-slots");
    assert_eq!(slots_folder(&Help::parse(REAL_LAYOUT), &folder), None);
    assert!(!folder.exists());
}

#[test]
fn s11_13_the_help_is_read_once_per_program_file() {
    let scratch = Scratch::new("help-cache");
    let program = scratch.join("llama-server.exe");
    std::fs::write(&program, b"one").unwrap();
    let cache = Cache::default();
    let reads = Cell::new(0);
    let reader = |_: &Path| {
        reads.set(reads.get() + 1);
        Help::parse(REAL_LAYOUT)
    };
    assert!(cache.get(&program, reader).lists("--metrics"));
    assert!(cache.get(&program, reader).lists("--metrics"));
    assert_eq!(reads.get(), 1);
    // A changed file (here its size) is read again.
    std::fs::write(&program, b"longer").unwrap();
    cache.get(&program, reader);
    assert_eq!(reads.get(), 2);
    // Another path is another file.
    let other = scratch.join("other.exe");
    std::fs::write(&other, b"longer").unwrap();
    cache.get(&other, reader);
    assert_eq!(reads.get(), 3);
    // A file whose details cannot be read is read every time.
    let missing = scratch.join("missing.exe");
    cache.get(&missing, reader);
    cache.get(&missing, reader);
    assert_eq!(reads.get(), 5);
}

#[test]
fn s11_13_a_help_that_cannot_be_read_counts_as_unread() {
    let scratch = Scratch::new("help-unread");
    let missing = scratch.join("no-such-program.exe");
    assert_eq!(read(&missing, Duration::from_secs(1)), Help::unread());
}

#[cfg(windows)]
#[test]
fn s11_13_a_help_that_does_not_answer_in_time_counts_as_unread() {
    // A program that is still running when the limit passes (a ping of
    // 30 seconds, as in the `--version` limit's test) is stopped. Its packet
    // size, made from this process's id, marks it among other pings.
    let root = std::env::var_os("SystemRoot").unwrap();
    let ping = Path::new(&root).join("System32").join("PING.EXE");
    let marker = format!("-l {}", 1000 + std::process::id() % 60_000);
    let mut command = std::process::Command::new(&ping);
    command.args(["-n", "30"]);
    command.args(marker.split(' '));
    command.arg("127.0.0.1");
    let started = std::time::Instant::now();
    assert_eq!(
        read_from(command, &ping, Duration::from_secs(1)),
        Help::unread()
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    // It was stopped: no ping with its marker is left running.
    let script = format!(
        "@(Get-CimInstance Win32_Process -Filter \"Name='PING.EXE'\" | Where-Object {{ $_.CommandLine -like '*{marker} *' }}).Count"
    );
    let left = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .unwrap();
    assert!(left.status.success(), "{left:?}");
    assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "0");
}

#[cfg(windows)]
#[test]
fn s11_13_a_help_that_prints_nothing_counts_as_unread() {
    let root = std::env::var_os("SystemRoot").unwrap();
    let cmd = Path::new(&root).join("System32").join("cmd.exe");
    let mut command = std::process::Command::new(&cmd);
    command.args(["/c", "rem"]);
    assert_eq!(
        read_from(command, &cmd, Duration::from_secs(5)),
        Help::unread()
    );
}

#[test]
fn s11_8_memory_formats_and_values_without_flash_attention() {
    let both = |flash, key, value| texts(&memory_formats(&Help::unread(), flash, key, value));
    assert_eq!(
        both(true, Some("q8_0"), Some("q8_0")),
        ["--cache-type-k", "q8_0", "--cache-type-v", "q8_0"]
    );
    assert!(both(true, None, None).is_empty());
    assert_eq!(both(true, None, Some("q4_0")), ["--cache-type-v", "q4_0"]);
    // Without flash attention only a quantized value format changes.
    assert_eq!(
        both(false, Some("q8_0"), Some("q8_0")),
        ["--cache-type-k", "q8_0", "--cache-type-v", "f16"]
    );
    for kept in ["f16", "bf16", "f32"] {
        assert_eq!(both(false, None, Some(kept)), ["--cache-type-v", kept]);
    }
    for quantized in ["q4_0", "q4_1", "q5_0", "q5_1", "iq4_nl"] {
        assert_eq!(
            both(false, None, Some(quantized)),
            ["--cache-type-v", "f16"]
        );
    }
}

#[test]
fn s11_3_s11_13_memory_formats_are_given_only_when_the_help_lists_them() {
    let formats = |help: &str| {
        texts(&memory_formats(
            &Help::parse(help),
            true,
            Some("q8_0"),
            Some("q8_0"),
        ))
    };
    let listed = "\
-ctk,  --cache-type-k TYPE              KV cache data type for K
-ctv,  --cache-type-v TYPE              KV cache data type for V
";
    assert_eq!(
        formats(listed),
        ["--cache-type-k", "q8_0", "--cache-type-v", "q8_0"]
    );
    // This piece of the real help has flash attention but no memory format.
    assert!(formats(REAL_LAYOUT).is_empty());
    assert_eq!(
        formats("-ctk TYPE                               K type\n"),
        ["-ctk", "q8_0"]
    );
    assert_eq!(
        formats("-ctv,  --cache-type-v TYPE              V type\n"),
        ["--cache-type-v", "q8_0"]
    );
}
