//! S-11.15's checks on an `extra_args` list, and S-11.16's step 6 alone for
//! a list written by hand.

use super::MANAGED;
use super::check;
use super::check_files;
use super::check_on;
use super::command_line_length;
use super::max_bytes;
use super::quoted;
/// `items` as a list.
fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// The first problem of `items`, on this system.
fn problem(items: &[&str]) -> String {
    check(&list(items)).unwrap_err().to_string()
}

#[test]
fn s11_15_more_than_256_items() {
    let many = vec!["-v".to_owned(); 257];
    assert_eq!(
        check(&many).unwrap_err().to_string(),
        "too many extra llama-server args (limit 256 tokens)"
    );
    assert_eq!(check(&many[..256]), Ok(()));
}

#[test]
fn s11_15_more_than_max_bytes() {
    let limit = max_bytes();
    assert_eq!(limit, if cfg!(windows) { 24_576 } else { 32_768 });
    // The items' UTF-8 bytes, added together (OVERNIGHT-DECISIONS.md:
    // 13.3, decision 1); "é" is two bytes.
    let at_limit = vec!["--x".to_owned(), "é".repeat((limit - 3) / 2)];
    let total: usize = at_limit.iter().map(String::len).sum();
    assert!(total <= limit);
    assert_eq!(check_on(&at_limit, false), Ok(()));
    let over = vec!["--x".to_owned(), "é".repeat((limit - 3) / 2 + 1)];
    assert_eq!(
        check_on(&over, false).unwrap_err(),
        format!("extra llama-server args are too large (limit {limit} bytes)")
    );
}

#[test]
fn s11_15_control_characters() {
    for bad in ["a\0b", "a\rb", "a\u{1b}b", "a\u{7f}b"] {
        assert_eq!(
            problem(&["--prompt", bad]),
            "extra llama-server args cannot contain control characters",
            "{bad:?}"
        );
    }
    // Tab and line feed are allowed.
    assert_eq!(check(&list(&["--prompt", "a\tb\nc"])), Ok(()));
    // Before a managed option later in the list, and in an option itself.
    assert_eq!(
        problem(&["--x\u{1}", "--port", "1"]),
        "extra llama-server args cannot contain control characters"
    );
}

#[test]
fn s11_15_each_managed_option_is_refused() {
    for option in MANAGED {
        let expected = if matches!(*option, "-np" | "--parallel" | "--n-parallel") {
            format!(
                "llama-server flag '{option}' is managed by the Gateway and cannot be passed as an extra arg; set parallel instead"
            )
        } else {
            format!(
                "llama-server flag '{option}' is managed by the Gateway and cannot be passed as an extra arg"
            )
        };
        assert_eq!(problem(&["--temp", "1", option]), expected, "{option}");
    }
    // `_` is read as `-` in `--` names.
    assert_eq!(
        problem(&["--api_key", "x"]),
        "llama-server flag '--api-key' is managed by the Gateway and cannot be passed as an extra arg"
    );
    // An option the Gateway does not manage is not refused here (S-11.17).
    assert_eq!(check(&list(&["--no-such-option", "1"])), Ok(()));
}

#[test]
fn s11_15_np_with_digits_is_np_with_the_parallel_hint() {
    assert_eq!(
        problem(&["-np4"]),
        "llama-server flag '-np' is managed by the Gateway and cannot be passed as an extra arg; set parallel instead"
    );
    // Not digits after `-np`: another option, not managed.
    assert_eq!(check(&list(&["-npx"])), Ok(()));
}

#[test]
fn s11_15_a_bare_value() {
    assert_eq!(
        problem(&["value"]),
        "extra llama-server args cannot contain a bare value ('value'); every value must follow its flag"
    );
    // A second value after an option's one.
    assert_eq!(
        problem(&["--temp", "1", "2"]),
        "extra llama-server args cannot contain a bare value ('2'); every value must follow its flag"
    );
    // Its first 64 characters.
    let long = "v".repeat(70);
    assert_eq!(
        problem(&[&long]),
        format!(
            "extra llama-server args cannot contain a bare value ('{}'); every value must follow its flag",
            "v".repeat(64)
        )
    );
    // `-` and `--` alone are values.
    assert!(problem(&["-"]).contains("bare value ('-')"));
    assert!(problem(&["--"]).contains("bare value ('--')"));
}

#[test]
fn s11_15_spaces_around_an_option() {
    for item in [" --temp", "--temp ", "\t--temp"] {
        assert_eq!(
            problem(&[item, "1"]),
            format!(
                "llama-server does not accept the spaces around '{item}': write it as '--temp'"
            ),
            "{item:?}"
        );
    }
    // A managed option with spaces is said to be managed (that check
    // comes first).
    assert!(problem(&[" --port", "1"]).contains("is managed by the Gateway"));
}

#[test]
fn s11_15_an_attached_value() {
    assert_eq!(
        problem(&["--temp=0.5"]),
        "llama-server does not read an attached value: write '--temp' and '0.5' as two separate arguments, not '--temp=0.5'"
    );
    let value = "x".repeat(40);
    let item = format!("--ctx_size={value}");
    assert_eq!(
        problem(&[&item]),
        format!(
            "llama-server does not read an attached value: write '--ctx-size' and '{}' as two separate arguments, not '{}'",
            "x".repeat(32),
            item.chars().take(64).collect::<String>()
        )
    );
}

#[test]
fn s11_15_control_vector_layer_range_takes_two() {
    let expected = "llama-server flag '--control-vector-layer-range' takes two values";
    assert_eq!(
        check(&list(&["--control-vector-layer-range", "1", "4"])),
        Ok(())
    );
    assert_eq!(problem(&["--control-vector-layer-range", "1"]), expected);
    assert_eq!(problem(&["--control-vector-layer-range"]), expected);
    assert_eq!(
        problem(&["--control_vector_layer_range", "1", "--temp", "1"]),
        expected
    );
    // A third value is bare (step 2 comes before step 3).
    assert!(problem(&["--control-vector-layer-range", "1", "2", "3"]).contains("bare value ('3')"));
}

#[test]
fn s11_15_negative_numbers_are_values() {
    for value in ["-1", "-0.5", "-.5", "-5e3"] {
        assert_eq!(check(&list(&["--temp", value])), Ok(()), "{value}");
        assert!(
            problem(&[value]).contains("bare value"),
            "{value} counts as a value"
        );
    }
}

#[test]
fn s11_15_the_windows_command_line_after_quoting() {
    assert_eq!(quoted("plain"), "plain");
    assert_eq!(quoted(""), "\"\"");
    assert_eq!(quoted("a b"), "\"a b\"");
    assert_eq!(quoted("a\tb"), "\"a\tb\"");
    assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
    assert_eq!(quoted(r#"a\"b"#), r#"a\\\"b"#);
    assert_eq!(quoted(r"C:\a b\"), r#""C:\a b\\""#);
    assert_eq!(quoted(r"C:\ab\"), r"C:\ab\");
    // Items joined by one space; counted in characters.
    let items = list(&["-x", "a b", "é"]);
    assert_eq!(command_line_length(&items), 2 + 1 + 5 + 1 + 1);
    // On Windows a list within the byte limit can pass 24,575 once quoted.
    let mut long = vec!["--prompt".to_owned(), "\"".repeat(12_300)];
    let length = command_line_length(&long);
    assert!(length > 24_575, "{length}");
    assert_eq!(
        check_on(&long, true).unwrap_err(),
        format!(
            "extra llama-server args are too long for a Windows command line ({length} characters after quoting, limit 24575)"
        )
    );
    // Not on other systems.
    assert_eq!(check_on(&long, false), Ok(()));
    long[1] = "a".repeat(12_300);
    assert_eq!(check_on(&long, true), Ok(()));
}

#[test]
fn s11_15_values_read_at_their_last_use() {
    // The last use decides: an earlier bad one is not read.
    assert_eq!(check(&list(&["-c", "x", "--ctx-size", "4096"])), Ok(()));
    let cases: [(&[&str], &str); 16] = [
        (
            &["-c", "4096", "-c", "x"],
            "llama-server flag '-c' requires an integer value",
        ),
        (&["-c"], "llama-server flag '-c' requires an integer value"),
        (
            &["--ctx-size", "--temp", "1"],
            "llama-server flag '--ctx-size' requires an integer value",
        ),
        (
            &["--ctx-size", "-1"],
            "llama-server flag '--ctx-size' requires a non-negative integer value",
        ),
        (
            &["-ngl", "some"],
            "llama-server GPU layers flag requires an integer value, auto, or all",
        ),
        (
            &["--n-gpu-layers"],
            "llama-server GPU layers flag requires an integer value, auto, or all",
        ),
        (
            &["--gpu-layers", "-2"],
            "llama-server GPU layers flag requires an integer value of at least -1",
        ),
        (&["-ts", "1,x"], "`tensor_split` must be a list of numbers"),
        (
            &["-ts", "1/-1"],
            "tensor_split entries must be finite and non-negative",
        ),
        (
            &["--tensor-split", "inf,1"],
            "tensor_split entries must be finite and non-negative",
        ),
        (&["-ts", "0,0"], "tensor_split must have a positive total"),
        (&["-ts"], "`tensor_split` must be a list of numbers"),
        (
            &["--reasoning-budget", "x"],
            "llama-server --reasoning-budget requires an integer value",
        ),
        (
            &["--reasoning-budget", "-2"],
            "llama-server --reasoning-budget requires a value of at least -1",
        ),
        (
            &["--reasoning-budget", "2147483648"],
            "llama-server --reasoning-budget requires a value of at most 2147483647",
        ),
        (
            &["--reasoning_budget"],
            "llama-server --reasoning-budget requires an integer value",
        ),
    ];
    for (items, expected) in cases {
        assert_eq!(problem(items), expected, "{items:?}");
    }
    for items in [
        &["-c", "0"][..],
        &["-ngl", "auto"],
        &["-ngl", "all"],
        &["-ngl", "-1"],
        &["-ts", "3,1/0"],
        &["--reasoning-budget", "-1"],
        &["--reasoning-budget", "2147483647"],
    ] {
        assert_eq!(check(&list(items)), Ok(()), "{items:?}");
    }
    // In order: the context before the layers.
    assert_eq!(
        problem(&["-ngl", "x", "-c", "x"]),
        "llama-server flag '-c' requires an integer value"
    );
}

#[test]
fn s11_15_network_and_private_paths_in_file_options() {
    let private = "C:/x/.unsloth/a.gguf";
    assert_eq!(
        problem(&["--lora", private]),
        "llama-server flag '--lora' names a file inside another app's private folder, which the Gateway never reads or writes"
    );
    // Any `,`-separated part.
    assert!(
        problem(&["--lora", &format!("C:/ok.gguf,{private}")])
            .starts_with("llama-server flag '--lora' names a file inside")
    );
    // `_` read as `-`.
    assert!(
        problem(&["--chat_template_file", private])
            .starts_with("llama-server flag '--chat-template-file' names a file inside")
    );
    if cfg!(windows) {
        let network = r"\\server\share\a.gguf";
        assert_eq!(
            problem(&["-mm", network]),
            format!(
                "llama-server flag '-mm' names a network or device path ('{network}'); only files on this computer's drives may be given (Windows would contact the computer it names)"
            )
        );
        let long = format!("//server/{}", "d".repeat(80));
        assert!(problem(&["--grammar-file", &long]).contains(&format!(
            "('{}')",
            long.chars().take(64).collect::<String>()
        )));
        assert!(problem(&["--lora", &format!("C:/a.gguf, {network}")]).contains("network"));
    }
    // A file on this computer, and an option that names no file.
    assert_eq!(check(&list(&["--lora", "C:/a.gguf"])), Ok(()));
    assert_eq!(check(&list(&["--rpc", "host:50052"])), Ok(()));
    assert_eq!(check(&list(&["--prompt", private])), Ok(()));
}

#[test]
fn s11_16_step_6_alone_for_a_hand_written_list() {
    // Managed options, bare values and attached values stay.
    for items in [
        &["--embeddings", "--port", "1", "bare"][..],
        &["--temp=1", " --x "],
        &["--lora", "C:/a.gguf"],
    ] {
        assert_eq!(check_files(&list(items)), Ok(()), "{items:?}");
    }
    let private = "C:/x/.unsloth/a.gguf";
    let expected = "llama-server flag '--mmproj' names a file inside another app's private folder, which the Gateway never reads or writes";
    assert_eq!(
        check_files(&list(&["--mmproj", private]))
            .unwrap_err()
            .to_string(),
        expected
    );
    // Also in the `--option=value` form.
    assert_eq!(
        check_files(&list(&[&format!("--mmproj={private}")]))
            .unwrap_err()
            .to_string(),
        expected
    );
    if cfg!(windows) {
        assert!(
            check_files(&list(&["--lora-scaled=//server/a.gguf"]))
                .unwrap_err()
                .to_string()
                .starts_with("llama-server flag '--lora-scaled' names a network or device path")
        );
    }
}

#[test]
fn s11_15_the_item_after_a_file_option_is_its_value() {
    // As llama.cpp reads it: even when it starts with `-` (the conductor's
    // decision, 13.3 review). Only step 6 reads it so.
    let private = "-a.gguf,C:/x/.unsloth/b.gguf";
    let expected = "llama-server flag '--lora' names a file inside another app's private folder, which the Gateway never reads or writes";
    assert_eq!(problem(&["--lora", private]), expected);
    assert_eq!(
        check_files(&list(&["--lora", private]))
            .unwrap_err()
            .to_string(),
        expected
    );
    // The value taken is not read as an option of its own.
    assert_eq!(
        check_files(&list(&["--lora", "--mmproj", "C:/x/.unsloth/p.gguf"])),
        Ok(())
    );
    if cfg!(windows) {
        let network = r"-a.gguf,\\server\share\b.gguf";
        assert!(
            problem(&["--lora", network])
                .starts_with("llama-server flag '--lora' names a network or device path"),
        );
        assert!(
            check_files(&list(&["-mm", network]))
                .unwrap_err()
                .to_string()
                .starts_with("llama-server flag '-mm' names a network or device path"),
        );
    }
}

#[test]
#[cfg(windows)]
fn s11_15_s2_18_every_network_and_device_form() {
    use gateway_platform::test_support::FakeDrives;

    for path in [
        r"\\?\C:\models\a.gguf",
        r"\\.\PhysicalDrive0",
        r"\??\C:\models\a.gguf",
        r"/\server\share\a.gguf",
        r"\/server/share/a.gguf",
        "//server/share/a.gguf",
        r"\\server\share\a.gguf",
    ] {
        let expected = format!(
            "llama-server flag '--lora' names a network or device path ('{path}'); only files on this computer's drives may be given (Windows would contact the computer it names)"
        );
        assert_eq!(
            check(&list(&["--lora", path])).map_err(|error| error.to_string()),
            Err(expected.clone()),
            "{path}"
        );
        assert_eq!(
            check_files(&list(&["--lora", path])).map_err(|error| error.to_string()),
            Err(expected),
            "{path}"
        );
    }
    // A mapped network drive, written without a `\` after its letter: the
    // stand-in table says `Z:` is another computer's; nothing is asked of
    // Windows and nothing is touched.
    let mut fake = FakeDrives::here();
    fake.push_remote(
        'Z',
        r"\Device\LanmanRedirector\;Z:0001\server\share",
        r"Z:\",
    );
    let _stand_in = fake.install();
    for path in ["Z:foo.gguf", r"Z:\models\a.gguf", "C:/a.gguf,Z:b.gguf"] {
        let found = check(&list(&["--lora", path])).map_err(|error| error.to_string());
        assert!(
            found.as_ref().is_err_and(|problem| problem
                .starts_with("llama-server flag '--lora' names a network or device path")),
            "{path}: {found:?}"
        );
    }
}
