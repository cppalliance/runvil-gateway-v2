use super::folder;
use super::job_id;
use super::parse;
use crate::http::error::ApiError;
use crate::llama::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
fn refusal(error: &ApiError) -> (u16, String, String) {
    let object = error.object();
    (
        error.status().as_u16(),
        object["code"].as_str().unwrap().to_owned(),
        object["message"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn s18_15_a_download_body_is_a_json_object_with_source_as_text() {
    let sent = parse(br#"{"source": "a/b:Q4_K_M", "mmproj": false, "other": 1}"#).unwrap();
    assert_eq!(sent.source, "a/b:Q4_K_M");
    assert_eq!(sent.mmproj, Some(false));
    assert_eq!(sent.target_dir, None);
    let sent = parse(br#"{"source": "x", "mmproj": null, "target_dir": 5}"#).unwrap();
    assert_eq!(sent.mmproj, None);
    assert_eq!(sent.target_dir, Some(json!(5)));
    for (body, detail) in [
        (
            "",
            "expected {\"source\": \"org/repo:QUANT\"}: EOF while parsing a value at line 1 column 0",
        ),
        (
            "[1]",
            "expected {\"source\": \"org/repo:QUANT\"}: the body is not a JSON object",
        ),
        (
            "{}",
            "expected {\"source\": \"org/repo:QUANT\"}: `source` is missing",
        ),
        (
            "{\"source\": 3}",
            "expected {\"source\": \"org/repo:QUANT\"}: `source` is not a string",
        ),
        (
            "{\"source\": \"a/b:Q\", \"mmproj\": \"yes\"}",
            "`mmproj` must be true, false or null",
        ),
    ] {
        let error = parse(body.as_bytes()).unwrap_err();
        assert_eq!(
            refusal(&error),
            (400, "malformed_request".to_owned(), detail.to_owned()),
            "{body}"
        );
    }
}

#[test]
fn s18_15_a_chosen_folder_is_refused_until_it_is_built() {
    let dir = Scratch::new("downloads-target-dir");
    let models = dir.join("models");
    let check = |value: &Value| folder(Some(value), &models);
    assert!(folder(None, &models).is_ok());
    assert!(check(&Value::Null).is_ok());
    assert!(check(&json!("   ")).is_ok());
    // The models folder itself, however it is written: an ordinary
    // download (S-18.22 step 8).
    let written = models.to_string_lossy().into_owned();
    for same in [
        written.clone(),
        format!("  {written}  "),
        format!("{written}{}", std::path::MAIN_SEPARATOR),
        format!("{written}{0}.{0}", std::path::MAIN_SEPARATOR),
        format!("{written}{0}x{0}..", std::path::MAIN_SEPARATOR),
    ] {
        assert!(check(&json!(same)).is_ok(), "{same}");
    }
    if cfg!(windows) {
        assert!(check(&json!(written.to_uppercase())).is_ok());
    }
    // Not absolute: S-18.22 step 3's refusal.
    assert_eq!(
        refusal(&check(&json!("models")).unwrap_err()),
        (
            400,
            "invalid_folder".to_owned(),
            "The download folder must be an absolute path.".to_owned()
        )
    );
    // Any other folder: not built yet.
    let other = dir.join("other").to_string_lossy().into_owned();
    let (status, code, _) = refusal(&check(&json!(other)).unwrap_err());
    assert_eq!((status, code.as_str()), (400, "invalid_folder"));
    assert_eq!(
        refusal(&check(&json!(["x"])).unwrap_err()),
        (
            400,
            "malformed_request".to_owned(),
            "`target_dir` must be text".to_owned()
        )
    );
}

#[test]
fn s18_17_a_job_is_named_by_its_number_in_digits() {
    assert_eq!(job_id("1"), Some(1));
    assert_eq!(job_id("0042"), Some(42));
    for bad in [
        "",
        "-1",
        "+1",
        "1.0",
        "abc",
        "%31",
        "99999999999999999999999",
    ] {
        assert_eq!(job_id(bad), None, "{bad}");
    }
}

#[test]
fn e2_2_the_reader_accepts_the_documented_download_example() {
    let example = include_str!("examples/start_download-request.json");
    let typed: super::DownloadRequest = serde_json::from_str(example).unwrap();
    let sent = parse(example.as_bytes()).unwrap();
    assert_eq!(sent.source, typed.source);
    assert_eq!(sent.mmproj, typed.mmproj);
    assert_eq!(sent.target_dir.is_some(), typed.target_dir.is_some());
}

/// The typed answers send the bytes the `json!` answers before them sent.
#[test]
fn typed_answers_send_the_bytes_the_json_answers_sent() {
    let cancelled = super::Cancelled {
        cancelled: true,
        id: 3,
    };
    assert_eq!(
        serde_json::to_vec(&cancelled).unwrap(),
        serde_json::to_vec(&json!({"cancelled": true, "id": 3})).unwrap()
    );
    let listed = super::DownloadList {
        downloads: Vec::new(),
    };
    assert_eq!(
        serde_json::to_vec(&listed).unwrap(),
        serde_json::to_vec(&json!({"downloads": []})).unwrap()
    );
}
