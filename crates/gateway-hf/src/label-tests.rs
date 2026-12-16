use super::file_label;
use super::is_quant;
use super::looks_like_quant;
use super::preferred;
use super::valid_version;
#[test]
fn s9_14_a_file_s_label_is_the_first_quant_in_its_name() {
    for (path, label) in [
        ("Qwen3-4B-Q4_K_M.gguf", "Q4_K_M"),
        ("qwen3-4b-q4_k_m.gguf", "q4_k_m"),
        ("Model.Q8_0.gguf", "Q8_0"),
        ("X-UD-Q4_K_XL.gguf", "UD-Q4_K_XL"),
        ("X-IQ4_XS.gguf", "IQ4_XS"),
        ("X-IQ3_XXS.gguf", "IQ3_XXS"),
        ("X-TQ1_0.gguf", "TQ1_0"),
        ("X-Q4_K.gguf", "Q4_K"),
        ("X-Q5_1.gguf", "Q5_1"),
        ("X-Q4_K_M-3.53bpw.gguf", "Q4_K_M-3.53bpw"),
        ("X-Q2_K-2bpw.gguf", "Q2_K-2bpw"),
        ("gpt-oss-20b-MXFP4.gguf", "MXFP4"),
        ("X-NVFP4_MOE.gguf", "NVFP4_MOE"),
        // A float only when nothing else is there.
        ("X-F16.gguf", "F16"),
        ("X-BF16-Q4_K_M.gguf", "Q4_K_M"),
        ("X-f32.gguf", "f32"),
        // Without a `-NNNNN-of-NNNNN` part.
        ("Big-Q6_K-00001-of-00003.gguf", "Q6_K"),
        // From its folders, nearest first.
        ("Q4_K_M/Big-00001-of-00002.gguf", "Q4_K_M"),
        ("Q8_0/BF16/Big.gguf", "BF16"),
        ("Q8_0/weights/Big.gguf", "Q8_0"),
        // Else the last `-` part of its name.
        ("my-model.gguf", "model"),
        ("Big-Q6_K-00002-of-00003.gguf", "Q6_K"),
    ] {
        assert_eq!(file_label(path), label, "{path}");
    }
}

#[test]
fn s9_14_a_quant_starts_and_ends_at_a_separator() {
    // MXFP and NVFP only at the end of the name.
    assert_eq!(file_label("X-MXFP4-big.gguf"), "big");
    // Not in the middle of a word.
    assert_eq!(file_label("XQ4_K_M.gguf"), "XQ4_K_M");
    assert_eq!(file_label("X-Q4_Kx.gguf"), "Q4_Kx");
    assert_eq!(file_label("X-F16x.gguf"), "F16x");
    // A cut-off or odd name never fails.
    for path in [
        "",
        "/",
        "a/",
        ".gguf",
        "Q",
        "-Q4_",
        "ü-Q4_K_M.gguf",
        "x-00001-of-0000a.gguf",
    ] {
        let _ = file_label(path);
    }
    assert_eq!(file_label("ü-Q4_K_M.gguf"), "Q4_K_M");
    assert!(is_quant("UD-Q4_K_XL"));
    assert!(is_quant("q8_0"));
    assert!(!is_quant("Q8_0x"));
    assert!(!is_quant("model"));
}

#[test]
fn s9_14_the_preferred_label() {
    assert_eq!(preferred::<&str>(&[]), None);
    assert_eq!(preferred(&["Q8_0", "Q4_K_M", "UD-Q4_K_XL"]), Some(2));
    assert_eq!(preferred(&["q8_0", "Q6_K"]), Some(1));
    assert_eq!(preferred(&["odd", "other"]), Some(0));
    // A float is passed over for a label that holds another quant.
    assert_eq!(preferred(&["F16", "Q4_K_M-3.53bpw", "BF16"]), Some(1));
    assert_eq!(preferred(&["BF16", "F16"]), Some(1));
}

#[test]
fn s9_14_s9_13_what_looks_like_a_quant() {
    for quant in [
        "Q6_K",
        "q4_k_m",
        "UD-Q4_K_XL",
        "IQ4_XS",
        "F16",
        "MXFP4",
        "Q4_K_M-3.53bpw",
        "Q2_K-2BPW",
        "Q4_K_M/sub",
        "odd\\folder",
        "x/y-3bpw",
    ] {
        assert!(looks_like_quant(quant), "{quant}");
    }
    for tag in [
        "latest",
        "",
        "Q8_0x",
        "model-3bpw",
        "-3bpw",
        "v2",
        "Q4_K_M ",
    ] {
        assert!(!looks_like_quant(tag), "{tag}");
    }
}

#[test]
fn s17_16_a_version_name_is_checked() {
    for good in ["Q4_K_M", "UD-Q4_K_XL", "Q4_K_M/sub"] {
        assert!(valid_version(good), "{good}");
    }
    let long = "Q".repeat(513);
    for bad in [
        "",
        " Q4",
        "Q4 ",
        "Q4\u{7}",
        "a//b",
        "./a",
        "a\\..",
        long.as_str(),
    ] {
        assert!(!valid_version(bad), "{bad:?}");
    }
}
