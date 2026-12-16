//! The fake llama-server's command line: the options of the real program
//! that the Gateway passes are read; any other option is
//! accepted and recorded.

use serde::{Deserialize, Serialize};

/// Options that take a value.
const WITH_VALUE: &[&str] = &[
    "-m",
    "--model",
    "-a",
    "--alias",
    "-c",
    "--ctx-size",
    "-np",
    "--parallel",
    "--host",
    "--port",
    "--mmproj",
    "--slot-save-path",
    "-ngl",
    "--gpu-layers",
    "--n-gpu-layers",
    "-t",
    "--threads",
    "-b",
    "--batch-size",
    "-ub",
    "--ubatch-size",
    "-ctk",
    "--cache-type-k",
    "-ctv",
    "--cache-type-v",
    "--fit",
    "-dev",
    "--device",
    "--cache-ram",
    "--ctx-checkpoints",
    "-n",
    "--predict",
    "--n-predict",
    "--chat-template-file",
];

/// Options whose value may be left out, as in older builds whose help shows
/// a bare `--flash-attn`: the next word is their value only when it
/// is one of [`OPTIONAL_VALUES`].
const OPTIONAL_VALUE: &[&str] = &["-fa", "--flash-attn"];

/// The values [`OPTIONAL_VALUE`]'s options take.
const OPTIONAL_VALUES: &[&str] = &["on", "off", "auto"];

/// Options that take no value.
const WITHOUT_VALUE: &[&str] = &[
    "--jinja",
    "--no-webui",
    "--metrics",
    "--no-metrics",
    "--no-context-shift",
    "--context-shift",
    "--mlock",
    "--no-mmap",
];

/// What `--help` prints unless the control file says otherwise: one line per
/// option the fake reads, in llama-server's layout (an option column starting
/// with `-`, S-11.13).
pub const HELP: &str = "\
----- common params -----

-h,    --help, --usage                  print usage and exit
--version                               show version and build info
-t,    --threads N                      number of CPU threads to use during generation
-c,    --ctx-size N                     size of the prompt context (default: 0, 0 = loaded from model)
-b,    --batch-size N                   logical maximum batch size (default: 2048)
-ub,   --ubatch-size N                  physical maximum batch size (default: 512)
-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default: 'auto')
--mlock                                 force system to keep model in RAM rather than swapping or compressing
--no-mmap                               do not memory-map model
-ctk,  --cache-type-k TYPE              KV cache data type for K
-ctv,  --cache-type-v TYPE              KV cache data type for V
-ngl,  --gpu-layers, --n-gpu-layers N   max. number of layers to store in VRAM
--fit [on|off]                          fit unset arguments to the device memory
-dev,  --device <dev1,dev2,..>          comma-separated list of devices to use for offloading (none = don't offload)
-m,    --model FNAME                    model path to load
--mmproj FILE                           path to a multimodal projector file
--context-shift, --no-context-shift     whether to use context shift on infinite text generation
--cache-ram N                           set the maximum cache size in MiB
--ctx-checkpoints N                     max number of context checkpoints to create per slot
-n,    --predict, --n-predict N         number of tokens to predict (default: -1, -1 = infinity)
--chat-template-file JINJA_TEMPLATE_FILE  set custom jinja chat template file

----- example-specific params -----

-np,   --parallel N                     number of server slots (default: -1, -1 = auto)
-a,    --alias STRING                   set alias for model name (to be used by REST API)
--host HOST                             ip address to listen (default: 127.0.0.1)
--port PORT                             port to listen (default: 8080)
--jinja                                 use jinja template for chat (default: enabled)
--no-webui                              disable the Web UI (default: enabled)
--metrics, --no-metrics                 enable prometheus compatible metrics endpoint (default: disabled)
--slot-save-path PATH                   path to save slot kv cache (default: disabled)
";

/// What the program was asked to do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Serve a model.
    #[default]
    Serve,
    /// Print the option list (`-h`, `--help`, `--usage`) and exit.
    Help,
    /// Print the version (`--version`) and exit.
    Version,
    /// Print the device list (`--list-devices`) and exit.
    ListDevices,
}

/// The command line, as read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Args {
    /// Every argument, in order.
    pub argv: Vec<String>,
    /// What it was asked to do.
    pub mode: Mode,
    /// `-m` / `--model`.
    pub model: Option<String>,
    /// `--host`.
    pub host: Option<String>,
    /// `--port`.
    pub port: Option<u16>,
    /// `-a` / `--alias`.
    pub alias: Option<String>,
    /// `-c` / `--ctx-size`.
    pub ctx_size: Option<u32>,
    /// `-np` / `--parallel`.
    pub parallel: Option<u32>,
    /// `-dev` / `--device`.
    #[serde(default)]
    pub device: Option<String>,
    /// `-n` / `--predict` / `--n-predict`.
    #[serde(default)]
    pub n_predict: Option<i64>,
    /// `--chat-template-file`.
    #[serde(default)]
    pub chat_template_file: Option<String>,
    /// Options the fake does not know, in order (their values, if any, are
    /// in `argv`).
    pub unknown_flags: Vec<String>,
}

impl Args {
    /// Reads `argv` (without the program's name). As in llama-server, a
    /// later option wins over the same option earlier.
    #[must_use]
    pub fn parse(argv: Vec<String>) -> Self {
        let mut parsed = Self::default();
        let mut words = argv.iter().peekable();
        while let Some(word) = words.next() {
            let word = word.as_str();
            match word {
                "-h" | "--help" | "--usage" => {
                    if parsed.mode == Mode::Serve {
                        parsed.mode = Mode::Help;
                    }
                }
                "--version" => {
                    if parsed.mode == Mode::Serve {
                        parsed.mode = Mode::Version;
                    }
                }
                "--list-devices" => {
                    if parsed.mode == Mode::Serve {
                        parsed.mode = Mode::ListDevices;
                    }
                }
                _ if WITHOUT_VALUE.contains(&word) => {}
                _ if OPTIONAL_VALUE.contains(&word) => {
                    words.next_if(|next| OPTIONAL_VALUES.contains(&next.as_str()));
                }
                _ if WITH_VALUE.contains(&word) => {
                    let value = words.next().cloned();
                    parsed.set(word, value);
                }
                _ if word.starts_with('-') => parsed.unknown_flags.push(word.to_owned()),
                _ => {}
            }
        }
        parsed.argv = argv;
        parsed
    }

    fn set(&mut self, option: &str, value: Option<String>) {
        match option {
            "-m" | "--model" => self.model = value,
            "-a" | "--alias" => self.alias = value,
            "--host" => self.host = value,
            "--port" => self.port = value.and_then(|v| v.parse().ok()),
            "-c" | "--ctx-size" => self.ctx_size = value.and_then(|v| v.parse().ok()),
            "-np" | "--parallel" => self.parallel = value.and_then(|v| v.parse().ok()),
            "-dev" | "--device" => self.device = value,
            "-n" | "--predict" | "--n-predict" => {
                self.n_predict = value.and_then(|v| v.parse().ok());
            }
            "--chat-template-file" => self.chat_template_file = value,
            _ => {}
        }
    }

    /// The model's name in answers: the alias, else the model path, else
    /// `fake`.
    #[must_use]
    pub fn model_name(&self) -> String {
        self.alias
            .clone()
            .or_else(|| self.model.clone())
            .unwrap_or_else(|| "fake".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{Args, HELP, Mode, OPTIONAL_VALUE, WITH_VALUE, WITHOUT_VALUE};

    fn parse(line: &str) -> Args {
        Args::parse(line.split_whitespace().map(str::to_owned).collect())
    }

    #[test]
    fn the_gateways_options_are_read() {
        let args = parse(
            "-m C:/m.gguf --host 127.0.0.1 --port 4321 --alias qwen --jinja --no-webui -c 16384 -np 2 --metrics",
        );
        assert_eq!(args.mode, Mode::Serve);
        assert_eq!(args.model.as_deref(), Some("C:/m.gguf"));
        assert_eq!(args.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(args.port, Some(4321));
        assert_eq!(args.alias.as_deref(), Some("qwen"));
        assert_eq!(args.ctx_size, Some(16384));
        assert_eq!(args.parallel, Some(2));
        assert!(args.unknown_flags.is_empty());
        assert_eq!(args.argv.len(), 15);
    }

    #[test]
    fn unknown_options_are_kept_and_later_options_win() {
        let args = parse("--port 1 --frobnicate 3 --port 2 --other");
        assert_eq!(args.port, Some(2));
        assert_eq!(args.unknown_flags, vec!["--frobnicate", "--other"]);
    }

    #[test]
    fn the_device_option_is_read_and_the_last_wins() {
        let args = parse("--device Vulkan0 --gpu-layers 0 --fit off -dev none");
        assert_eq!(args.device.as_deref(), Some("none"));
        assert!(args.unknown_flags.is_empty(), "{:?}", args.unknown_flags);
    }

    #[test]
    fn flash_attention_may_come_with_or_without_its_value() {
        let args = parse("--flash-attn --metrics -fa on --port 3 --flash-attn");
        assert_eq!(args.port, Some(3));
        assert!(args.unknown_flags.is_empty(), "{:?}", args.unknown_flags);
    }

    #[test]
    fn the_longest_reply_and_a_template_file_take_their_values() {
        // `-1` is a value, not an option.
        let args = parse("-n -1 --chat-template-file t.jinja --port 3");
        assert_eq!(args.n_predict, Some(-1));
        assert_eq!(args.chat_template_file.as_deref(), Some("t.jinja"));
        assert_eq!(args.port, Some(3));
        assert!(args.unknown_flags.is_empty(), "{:?}", args.unknown_flags);
        assert_eq!(parse("--predict 9 --n-predict 512").n_predict, Some(512));
    }

    #[test]
    fn help_and_version_are_modes() {
        assert_eq!(parse("--help").mode, Mode::Help);
        assert_eq!(parse("-m x --version").mode, Mode::Version);
        assert_eq!(parse("--version --help").mode, Mode::Version);
        assert_eq!(parse("--list-devices").mode, Mode::ListDevices);
    }

    #[test]
    fn the_help_lists_every_option_read() {
        for option in WITH_VALUE.iter().chain(WITHOUT_VALUE).chain(OPTIONAL_VALUE) {
            let listed = HELP.lines().any(|line| {
                line.starts_with('-')
                    && line
                        .get(..40)
                        .unwrap_or(line)
                        .split([',', ' '])
                        .any(|name| name == *option)
            });
            assert!(listed, "{option} is not in the help");
        }
    }
}
