//! What the tests of S-11.9's and S-11.10's options share.

use super::LoadOptions;
use super::build as of;
use crate::help::Help;
use crate::options::Hold;
use crate::scratch::TestModel as LocalModel;
use std::ffi::OsString;
use std::path::Path;
/// A help listing S-11.9's options, the memory options, `--load-mode` and
/// `--kv-unified`.
pub(super) const HELP: &str = "\
-b,    --batch-size N                   logical maximum batch size
-ub,   --ubatch-size N                  physical maximum batch size
--ctx-checkpoints N                     max number of context checkpoints per slot
--cache-ram N                           set the maximum cache size in MiB
--mlock                                 force system to keep model in RAM
--no-mmap                               do not memory-map model
-lm,   --load-mode MODE                 how the model file is loaded
-kvu,  --kv-unified                     use a single unified KV buffer
";

/// An older build's help: only `--swa-checkpoints`, no `--cache-ram`, no
/// `--load-mode` and no `--kv-unified`.
pub(super) const OLDER_HELP: &str = "\
-b,    --batch-size N                   logical maximum batch size
-ub,   --ubatch-size N                  physical maximum batch size
--swa-checkpoints N                     max number of SWA checkpoints per slot
--mlock                                 force system to keep model in RAM
--no-mmap                               do not memory-map model
";

/// `pin_in_memory` and `reserve_ram` as left out.
pub(super) const LEFT_OUT: Hold = Hold {
    pin_in_memory: false,
    reserve_ram: true,
};

/// The `[[local_model]]` entry written `lines` after its name and source.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

/// The load options of the entry `lines` with `help` (`None`: a help that
/// could not be read) and `hold`.
pub(super) fn options(lines: &str, help: Option<&str>, hold: Hold) -> LoadOptions {
    let help = help.map_or_else(Help::unread, Help::parse);
    of(
        &entry(lines).spec(),
        hold,
        &help,
        None,
        (
            Path::new("C:/home"),
            Path::new("C:/home/.runvil/runtime/chat-templates"),
        ),
    )
}

/// The Gateway's own options before S-11.11's `--metrics`, without flash
/// attention and `--fit` (none of these helps list them, so only an
/// unread help gives them).
pub(super) fn own(lines: &str, help: Option<&str>, hold: Hold) -> Vec<String> {
    let args = texts(&options(lines, help, hold).args);
    let metrics = args.iter().position(|arg| arg == "--metrics").unwrap();
    let mut own = args[..metrics].to_vec();
    for pair in [["--fit", "on"], ["--flash-attn", "on"]] {
        if let Some(at) = own.windows(2).position(|two| two == pair) {
            own.drain(at..at + 2);
        }
    }
    own
}

/// `args` as text.
pub(super) fn texts(args: &[OsString]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}
