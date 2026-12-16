use super::is_model_file;
use super::parse_source;
use super::version_files;
use crate::list::RepoFile;
fn listed(paths: &[&str]) -> Vec<RepoFile> {
    paths
        .iter()
        .map(|path| RepoFile {
            path: (*path).to_owned(),
            size: 1,
            sha256: None,
        })
        .collect()
}

fn picked(paths: &[&str], quant: &str) -> Result<Vec<String>, String> {
    version_files(&listed(paths), quant)
        .map(|files| files.into_iter().map(|file| file.path).collect())
        .map_err(|err| err.to_string())
}

#[test]
fn s18_2_a_source_is_org_repo_quant_split_at_the_last_colon() {
    let parsed = parse_source("Qwen/Qwen3-4B-GGUF:Q4_K_M").unwrap();
    assert_eq!(
        (parsed.org(), parsed.repo(), parsed.quant()),
        ("Qwen", "Qwen3-4B-GGUF", "Q4_K_M")
    );
    assert_eq!(
        parse_source("Qwen/Qwen3-4B-GGUF").unwrap_err().to_string(),
        "\"Qwen/Qwen3-4B-GGUF\" should look like org/repo:QUANT (for example ggml-org/gemma-3-1b-it-GGUF:Q4_K_M)"
    );
    for repo in ["Qwen", "a/b/c", "a/..", "/b", "a b/c"] {
        assert_eq!(
            parse_source(&format!("{repo}:Q4_K_M"))
                .unwrap_err()
                .to_string(),
            format!("\"{repo}\" is not a Hugging Face repo name (org/repo)")
        );
    }
    for quant in ["", ".", "Q4 K"] {
        assert_eq!(
            parse_source(&format!("a/b:{quant}"))
                .unwrap_err()
                .to_string(),
            format!("\"{quant}\" is not a quant name (for example Q4_K_M)")
        );
    }
}

#[test]
fn s17_16_model_files_leave_out_projectors_calibration_and_bad_paths() {
    assert!(is_model_file("Qwen3-4B-Q4_K_M.gguf"));
    assert!(is_model_file("sub/X-Q4_K_M.GGUF"));
    for path in [
        "README.md",
        "mmproj-F16.gguf",
        "imatrix.gguf",
        "a//X.gguf",
        "../X.gguf",
        "a\\X.gguf",
        "X.gguf:stream.gguf",
    ] {
        assert!(!is_model_file(path), "{path}");
    }
}

#[test]
fn s17_16_calibration_files_imatrix_at_the_start_or_end_unless_a_quant_comes_before() {
    use super::is_calibration;
    // `imatrix` as a whole part at the start or end of the name without
    // `.gguf`, any letter case.
    for name in [
        "imatrix.gguf",
        "IMatrix.GGUF",
        "imatrix-Qwen3-Q4_K_M.gguf",
        "imatrix_unsloth.gguf",
        "sub/Qwen3-8B-imatrix.gguf",
        "Qwen3.imatrix.gguf",
        "Qwen3_imatrix.gguf",
        // A name ending `.imatrix`.
        "Qwen3-8B.imatrix",
    ] {
        assert!(is_calibration(name), "{name}");
        assert!(!is_model_file(name), "{name}");
    }
    // Not calibration files: a quant before a final `imatrix`, `imatrix`
    // in the middle, or not a whole part.
    for name in [
        "Qwen3-8B-Q4_K_M-imatrix.gguf",
        "Qwen3-8B-UD-Q4_K_XL-imatrix.gguf",
        "Qwen3-imatrix-Q4_K_M.gguf",
        "imatrixed-Qwen3-Q4_K_M.gguf",
        "Qwen3-8B-myimatrix.gguf",
    ] {
        assert!(!is_calibration(name), "{name}");
        assert!(is_model_file(name), "{name}");
    }
}

#[test]
fn s17_16_the_quant_is_a_whole_word_and_the_shortest_path_wins() {
    let repo = [
        "X-UD-Q4_K_M.gguf",
        "X-Q4_K_M.gguf",
        "X-Q4_K_S.gguf",
        "X-q4_k.gguf",
        "mmproj-X-Q4_K_M.gguf",
    ];
    assert_eq!(picked(&repo, "Q4_K_M").unwrap(), ["X-Q4_K_M.gguf"]);
    assert_eq!(picked(&repo, "UD-Q4_K_M").unwrap(), ["X-UD-Q4_K_M.gguf"]);
    assert_eq!(picked(&repo, "Q4_K").unwrap(), ["X-q4_k.gguf"]);
    // `_` may come before the quant but not after it.
    assert_eq!(picked(&["X_Q8_0.gguf"], "Q8_0").unwrap(), ["X_Q8_0.gguf"]);
    assert!(picked(&["X-Q8_0_L.gguf"], "Q8_0").is_err());
    // Ties are broken alphabetically.
    assert_eq!(
        picked(&["b-Q8_0.gguf", "a-Q8_0.gguf"], "q8_0").unwrap(),
        ["a-Q8_0.gguf"]
    );
}

#[test]
fn s17_16_a_split_version_is_every_part_in_its_folder() {
    let repo = [
        "X-Q4_K_M.gguf",
        "Q4_K_M/Big-Q4_K_M-00002-of-00002.gguf",
        "Q4_K_M/Big-Q4_K_M-00001-of-00002.gguf",
    ];
    assert_eq!(
        picked(&repo, "Q4_K_M").unwrap(),
        [
            "Q4_K_M/Big-Q4_K_M-00001-of-00002.gguf",
            "Q4_K_M/Big-Q4_K_M-00002-of-00002.gguf"
        ]
    );
    assert_eq!(
        picked(&["Q4_K_M/Big-Q4_K_M-00001-of-00002.gguf"], "Q4_K_M").unwrap_err(),
        "split model is missing shard Q4_K_M/Big-Q4_K_M-00002-of-00002.gguf"
    );
}

#[test]
fn s17_16_a_quant_with_no_file_names_the_model_files() {
    assert_eq!(
        picked(&["b-Q8_0.gguf", "README.md", "a-Q4_0.gguf"], "Q4_K_M").unwrap_err(),
        "no GGUF file for quant \"Q4_K_M\". Files in the repo: a-Q4_0.gguf, b-Q8_0.gguf"
    );
    assert_eq!(
        picked(&["README.md"], "Q4_K_M").unwrap_err(),
        "no GGUF file for quant \"Q4_K_M\". Files in the repo: none"
    );
}

#[test]
fn s15_29_helper_files_are_never_a_model() {
    for path in [
        "mtp-X-Q8_0.gguf",
        "DSpark-X.gguf",
        "dflash-x.gguf",
        "eagle3-x.gguf",
        "lilicorr-x.gguf",
        "mtp/X-Q8_0.gguf",
        "sub/dspark/X-Q4_K_M.gguf",
        "X-dspark-Q8_0.gguf",
        "X-DSPARK-q4_k_m-00001-of-00002.gguf",
    ] {
        assert!(super::is_helper(path), "{path}");
        assert!(!is_model_file(path), "{path}");
    }
    for path in [
        "X-Q8_0.gguf",
        "mtpx/X-Q8_0.gguf",
        "X-dspark-big.gguf",
        "smtp-X.gguf",
    ] {
        assert!(!super::is_helper(path), "{path}");
    }
    // A repo whose only Q8_0 file is a helper has no Q8_0 version.
    assert!(picked(&["mtp-X-Q8_0.gguf", "X-Q4_K_M.gguf"], "Q8_0").is_err());
}

#[test]
fn s17_16_the_projector_prefers_f16_then_bf16_then_f32() {
    let pick = |paths: &[&str]| super::projector(&listed(paths)).map(|file| file.path.clone());
    assert_eq!(pick(&["X-Q4_K_M.gguf"]), None);
    assert_eq!(
        pick(&[
            "mmproj-X-F32.gguf",
            "mmproj-X-BF16.gguf",
            "MMPROJ-X-F16.gguf"
        ])
        .as_deref(),
        Some("MMPROJ-X-F16.gguf")
    );
    assert_eq!(
        pick(&["mmproj-X-F32.gguf", "mmproj-X-BF16.gguf"]).as_deref(),
        Some("mmproj-X-BF16.gguf")
    );
    assert_eq!(
        pick(&["mmproj-a.gguf", "mmproj-b.gguf", "../mmproj-f16.gguf"]).as_deref(),
        Some("mmproj-a.gguf")
    );
}
