use super::Help;
use std::collections::BTreeMap;
/// A help in llama-server's layout, with the cases S-11.14 names.
const LAYOUT: &str = "\
----- common params -----

-h,    --help, --usage                  print usage and exit
-c,    --ctx-size N                     size of the prompt context (default: 4096, 0 = loaded
                                        from model)
                                        (env: LLAMA_ARG_CTX_SIZE)
-fa,   --flash-attn [on|off|auto]       set Flash Attention use ('on', 'off', or 'auto', default:
                                        'auto')
-dev,  --device <dev1,dev2,..>          comma-separated list of devices
--context-shift, --no-context-shift     whether to use context shift
--chat-template-file JINJA_TEMPLATE_FILE  set custom jinja chat template file
--defrag-thold N                        KV cache defragmentation threshold
                                        (DEPRECATED: Argument has been removed)
--metrics                               enable prometheus compatible metrics endpoint
not indented: this line ends the block
--lonely
                                        described on the next line only
--last N                                the last block
----- sampling params -----
                                        an indented line after a section line
";

fn flags(text: &str) -> BTreeMap<String, String> {
    Help::parse(text).flags().clone()
}

#[test]
fn s11_14_each_name_of_a_block_gets_the_block_description() {
    let flags = flags(LAYOUT);
    let expected: BTreeMap<String, String> = [
        ("-h", "print usage and exit"),
        ("--help", "print usage and exit"),
        ("--usage", "print usage and exit"),
        (
            "-c",
            "size of the prompt context (default: 4096, 0 = loaded from model) (env: LLAMA_ARG_CTX_SIZE)",
        ),
        (
            "--ctx-size",
            "size of the prompt context (default: 4096, 0 = loaded from model) (env: LLAMA_ARG_CTX_SIZE)",
        ),
        (
            "-fa",
            "set Flash Attention use ('on', 'off', or 'auto', default: 'auto')",
        ),
        (
            "--flash-attn",
            "set Flash Attention use ('on', 'off', or 'auto', default: 'auto')",
        ),
        ("-dev", "comma-separated list of devices"),
        ("--device", "comma-separated list of devices"),
        ("--context-shift", "whether to use context shift"),
        ("--no-context-shift", "whether to use context shift"),
        ("--chat-template-file", "set custom jinja chat template file"),
        ("--metrics", "enable prometheus compatible metrics endpoint"),
        ("--lonely", "described on the next line only"),
        ("--last", "the last block"),
    ]
    .into_iter()
    .map(|(name, description)| (name.to_owned(), description.to_owned()))
    .collect();
    assert_eq!(flags, expected);
}

#[test]
fn s11_14_removed_blocks_and_section_lines_name_nothing() {
    let flags = flags(LAYOUT);
    // "argument has been removed", in any letter case, leaves the block out.
    assert!(!flags.contains_key("--defrag-thold"));
    for name in ["-----", "--common", "not", "N", "JINJA_TEMPLATE_FILE"] {
        assert!(!flags.contains_key(name), "{name}");
    }
    // A blank line ends a block.
    let flags = self::flags("--a N   first\n\n          not part of it\n");
    assert_eq!(flags["--a"], "first");
}

#[test]
fn s11_14_switch_flags_are_the_names_that_take_no_value() {
    let help = Help::parse(LAYOUT);
    assert_eq!(
        help.switch_flags(),
        [
            "--context-shift",
            "--help",
            "--lonely",
            "--metrics",
            "--no-context-shift",
            "--usage",
            "-h",
        ]
    );
}

#[test]
fn s11_14_an_unread_help_lists_no_flags() {
    assert!(Help::unread().flags().is_empty());
    assert!(Help::unread().switch_flags().is_empty());
    assert!(!Help::unread().was_read());
    assert!(Help::parse(LAYOUT).was_read());
}
