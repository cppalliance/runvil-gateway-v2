use super::Codes;
use super::hide_paths;
use super::is_location;
use super::public_name;
#[test]
fn s3_10_the_specs_example() {
    assert_eq!(
        hide_paths("M.gguf in C:\\x\\chosen is another version of this file; try again"),
        "M.gguf in <path>; try again"
    );
}

#[test]
fn s3_10_drives_shares_and_slash_paths() {
    assert_eq!(hide_paths("at C:/Users/a b/m.gguf."), "at <path>");
    assert_eq!(hide_paths("at C:\\"), "at <path>");
    assert_eq!(
        hide_paths("share \\\\pc\\models\\m.gguf, then"),
        "share <path>, then"
    );
    assert_eq!(hide_paths("unix /home/a/m.gguf\nnext"), "unix <path>\nnext");
    assert_eq!(hide_paths("\"C:\\x\\y\" failed"), "\"<path>\" failed");
}

#[test]
fn s3_10_file_addresses() {
    assert_eq!(hide_paths("open file:///C:/x/m.gguf now"), "open <path>");
    assert_eq!(hide_paths("open file://localhost/x/y"), "open <path>");
    assert_eq!(hide_paths("see filesystem:C:\\x"), "see <path>");
    assert_eq!(
        hide_paths("myfile:///x"),
        "myfile:///x",
        "directly after a letter"
    );
}

#[test]
fn s3_10_web_addresses_ratios_and_words_are_left_alone() {
    for text in [
        "https://huggingface.co/org/repo failed",
        "3/4 done",
        "and/or",
        "a / b",
        "model \"org/repo:Q4_K_M\" failed",
        "no path here",
        "",
    ] {
        assert_eq!(hide_paths(text), text);
    }
}

#[test]
fn s3_10_paths_listed_after_a_path_join_it() {
    assert_eq!(hide_paths("PATH=C:\\a;b\\c, end"), "PATH=<path>, end");
    assert_eq!(hide_paths("C:\\a;C:\\b"), "<path>;<path>");
    assert_eq!(hide_paths("C:\\a: x/y"), "<path>");
    assert_eq!(hide_paths("C:\\a; plain words"), "<path>; plain words");
}

#[test]
fn s3_10_never_panics_on_any_text() {
    for text in [
        "\\\\",
        "\\\\x",
        "C:",
        "Z:/",
        "/",
        "//",
        "file:",
        "é:\\x",
        "\u{0}/\u{0}",
    ] {
        let _ = hide_paths(text);
    }
}

#[test]
fn s3_11_codes_are_loc_and_32_hex_digits_stable_within_a_run() {
    let codes = Codes::for_tests(1);
    let code = codes.code("C:\\models\\m.gguf").unwrap();
    assert!(code.starts_with("loc:"));
    assert_eq!(code.len(), 4 + 32);
    assert!(
        code[4..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(codes.code("C:\\models\\m.gguf").unwrap(), code);
    assert_ne!(codes.code("C:\\models\\n.gguf").unwrap(), code);
    assert_ne!(
        Codes::for_tests(2).code("C:\\models\\m.gguf").unwrap(),
        code
    );
    assert_eq!(codes.code(""), None);
}

#[test]
fn s9_8_locations_are_paths_not_names_or_codes() {
    for name in ["C:\\m.gguf", "c:/m.gguf", "/home/m.gguf", "\\\\pc\\m.gguf"] {
        assert!(is_location(name), "{name}");
    }
    for name in [
        "Qwen/Qwen3-4B-GGUF:Q4_K_M",
        "loc:0123",
        "my-model",
        "C:",
        "1:\\x",
    ] {
        assert!(!is_location(name), "{name}");
    }
}

#[test]
fn s9_9_public_names_of_locations() {
    assert_eq!(public_name("C:\\models\\Big-Q4_K_M.GGUF"), "Big-Q4_K_M");
    assert_eq!(public_name("/m/x-00001-of-00003.gguf"), "x-00001-of-00003");
    assert_eq!(
        public_name("D:\\scan\\models--org--repo\\snapshots\\abc\\m.gguf"),
        "org/repo"
    );
    assert_eq!(public_name("C:\\models\\folder\\"), "folder");
    assert_eq!(
        public_name("C:\\.gguf"),
        "C:\\.gguf",
        "nothing left: the whole name"
    );
    assert_eq!(public_name("org/repo:Q8_0"), "org/repo:Q8_0");
}
