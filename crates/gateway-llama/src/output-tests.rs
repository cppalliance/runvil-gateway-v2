use super::{Output, log_path, safe_name};
use crate::scratch::Scratch;
use gateway_platform::Secrets;
use std::fs;

#[test]
fn s1_12_the_log_file_is_named_from_the_safe_name_and_port() {
    assert_eq!(
        safe_name("Qwen/Qwen3-4B-GGUF:Q4_K_M"),
        "Qwen_Qwen3-4B-GGUF_Q4_K_M"
    );
    assert_eq!(safe_name("a b.c-é"), "a_b.c-_");
    let folder = std::path::Path::new("logs");
    assert_eq!(
        log_path(folder, "m:x", 8123),
        folder.join("llama-m_x-8123.log")
    );
}

#[test]
fn s1_12_the_log_starts_with_the_command_line_and_keeps_the_last_200_lines() {
    let scratch = Scratch::new("output");
    let path = scratch.path().join("logs").join("llama-m-1.log");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "left from an earlier start\n").unwrap();
    let output = Output::create(&path, "C:/llama-server.exe -m m.gguf", &Secrets::default());
    for n in 0..250 {
        output.add(&format!("line {n}\r\n"));
    }
    output.read(&b"bytes \xff here\nlast"[..]);
    let started = std::time::Instant::now();
    while output.count() < 252 {
        assert!(started.elapsed().as_secs() < 10);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# C:/llama-server.exe -m m.gguf\nline 0\nline 1\n"));
    assert!(!text.contains("earlier"));
    assert!(!text.contains('\r'));
    assert!(text.ends_with("bytes \u{fffd} here\nlast\n"), "{text}");
    assert_eq!(output.last(2), ["bytes \u{fffd} here", "last"]);
    assert_eq!(output.last(1000).len(), 200);
    let quoted = output.quoted("it failed.");
    assert!(
        quoted.starts_with("it failed. Last output:\nline 232\n"),
        "{quoted}"
    );
    assert_eq!(quoted.lines().count(), 21);
}

#[test]
fn s3_15_model_server_log_lines_masked_when_written() {
    let scratch = Scratch::new("output-masked");
    let path = scratch.path().join("llama-m-2.log");
    let secrets = Secrets::default();
    secrets.hide("Gw7plainGatewayKey");
    let output = Output::create(
        &path,
        "C:/llama-server.exe --api-key sk-abcdefghijklmnopqrstuvwx",
        &secrets,
    );
    output.add("loaded with key Gw7plainGatewayKey\n");
    output.add("token=abc123 and hf_abcdefghijklmnopqrstuvwxyz\n");
    secrets.hide("LaterSecretValue99");
    output.add("then LaterSecretValue99\n");
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "# C:/llama-server.exe --api-key <redacted>\n\
         loaded with key <redacted>\n\
         token=<redacted> and <redacted>\n\
         then <redacted>\n"
    );
    assert_eq!(
        output.last(3),
        [
            "loaded with key <redacted>",
            "token=<redacted> and <redacted>",
            "then <redacted>"
        ]
    );
    assert_eq!(output.path(), Some(path));
}

fn refusal(text: &str) -> Option<String> {
    let output = Output::default();
    for line in text.lines() {
        output.add(line);
    }
    output.refusal()
}

#[test]
fn s11_17_an_unknown_argument_is_explained() {
    assert_eq!(
        refusal("build: 1\nerror: invalid argument: --frobnicate \r\nusage: ...").as_deref(),
        Some(
            "llama-server does not recognise the argument '--frobnicate'. Check it in this model's extra arguments, or reinstall llama.cpp if you did not set it."
        )
    );
}

#[test]
fn s11_17_a_rejected_value_is_explained_and_a_number_error_said_plainly() {
    assert_eq!(
        refusal("error while handling argument \"--fit\": unknown value for --fit: 'maybe'")
            .as_deref(),
        Some(
            "llama-server rejected the value for '--fit': unknown value for --fit: 'maybe'. Fix it in the extra arguments for this model."
        )
    );
    for why in [
        "stoi",
        "stof",
        "stod",
        "stol",
        "stoul",
        "stoull",
        "invalid_argument",
        "std::invalid_argument: stoi",
    ] {
        assert_eq!(
            refusal(&format!("error while handling argument \"-b\": {why}")).as_deref(),
            Some(
                "llama-server rejected the value for '-b': the value is not a number. Fix it in the extra arguments for this model."
            ),
            "{why}"
        );
    }
    assert_eq!(
        refusal("error while handling argument \"-x\": stoic value").as_deref(),
        Some(
            "llama-server rejected the value for '-x': stoic value. Fix it in the extra arguments for this model."
        )
    );
}

#[test]
fn s11_17_other_output_is_no_refusal_and_the_latest_refusal_counts() {
    assert_eq!(
        refusal("error: failed to open GGUF file 'm.gguf'\nout of memory"),
        None
    );
    assert_eq!(refusal(""), None);
    let both = refusal(
        "error: invalid argument: --first\nerror while handling argument \"--second\": bad",
    )
    .unwrap();
    assert!(both.contains("'--second': bad."), "{both}");
}
