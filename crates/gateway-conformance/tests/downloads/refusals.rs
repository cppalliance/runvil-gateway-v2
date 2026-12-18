//! What `POST /admin/downloads` refuses before anything starts, the jobs
//! that end `failed` (S-18.15, S-18.19, S-18.20), whose token a job
//! carries (S-18.13), and who may call the routes (S-3.2, S-3.3, S-3.4).

use std::fs;

use gateway_conformance::http::{post, request};
use gateway_fakes::hf::HfConfig;
use gateway_fakes::rule::Rule;
use serde_json::{Value, json};

#[cfg(any(windows, target_os = "linux"))]
use super::tests::models_dir;
use super::tests::{
    MODEL, OWNER_TOKEN, PLAIN, REPO, finish, page, refusal, repo_dir, requests_ending, rows, setup,
    start, wait_ended,
};

#[test]
fn s3_2_s3_3_c8_5_the_routes_take_the_key_or_the_page_s_own_cookie() {
    let setup = setup("s3_3_downloads_access", 10, &HfConfig::default(), "");
    let found = &setup.found;
    let [cookie, _] = page(found);
    let body = json!({"source": MODEL}).to_string();
    let refused: [&[&str]; 4] = [
        &[],
        &["Authorization: Bearer wrong"],
        // The cookie only from the page itself: never from another site,
        // and not without the header that says so.
        &[&cookie, "Sec-Fetch-Site: cross-site"],
        &[&cookie],
    ];
    for headers in refused {
        let answer = post(found.port, "/admin/downloads", headers, &body).unwrap();
        assert_eq!(answer.status, 401, "{headers:?}: {}", answer.text());
        let answer = request(found.port, "GET", "/admin/downloads", headers).unwrap();
        assert_eq!(answer.status, 401, "{headers:?}");
        let answer = request(found.port, "DELETE", "/admin/downloads/1", headers).unwrap();
        assert_eq!(answer.status, 401, "{headers:?}");
    }
    // Nothing started.
    assert!(rows(found).is_empty());
    assert!(requests_ending(&setup.home, "/tree/main").is_empty());
    // From the page itself, it works.
    for site in ["Sec-Fetch-Site: same-origin", "Sec-Fetch-Site: none"] {
        let answer = request(found.port, "GET", "/admin/downloads", &[&cookie, site]).unwrap();
        assert_eq!(answer.status, 200, "{site}");
        assert_eq!(answer.json().unwrap(), json!({"downloads": []}));
    }
    // Other methods: 405.
    let answer = request(found.port, "PUT", "/admin/downloads", &[&found.bearer()]).unwrap();
    assert_eq!(answer.status, 405);
    finish(setup);
}

#[test]
fn s18_15_s18_13_bad_requests_are_refused_before_anything_starts() {
    let setup = setup("s18_15_bad_requests", 10, &HfConfig::default(), "");
    let found = &setup.found;
    let key = found.bearer();
    let expected = |detail: &str| format!("expected {{\"source\": \"org/repo:QUANT\"}}: {detail}");
    for (body, message) in [
        ("[1]", expected("the body is not a JSON object")),
        ("{}", expected("`source` is missing")),
        ("{\"source\": 1}", expected("`source` is not a string")),
        (
            "{\"source\": \"Qwen3-4B\"}",
            "\"Qwen3-4B\" should look like org/repo:QUANT (for example ggml-org/gemma-3-1b-it-GGUF:Q4_K_M)".to_owned(),
        ),
        (
            "{\"source\": \"a/b/c:Q4_K_M\"}",
            "\"a/b/c\" is not a Hugging Face repo name (org/repo)".to_owned(),
        ),
        (
            "{\"source\": \"../x:Q4_K_M\"}",
            "\"../x\" is not a Hugging Face repo name (org/repo)".to_owned(),
        ),
        (
            "{\"source\": \"a/b:Q 4\"}",
            "\"Q 4\" is not a quant name (for example Q4_K_M)".to_owned(),
        ),
        (
            "{\"source\": \"a/b:Q4\", \"mmproj\": \"yes\"}",
            "`mmproj` must be true, false or null".to_owned(),
        ),
        (
            "{\"source\": \"a/b:Q4\", \"target_dir\": 7}",
            "`target_dir` must be text".to_owned(),
        ),
    ] {
        let answer = post(found.port, "/admin/downloads", &[&key], body).unwrap();
        assert_eq!(
            refusal(&answer),
            (400, "malformed_request".to_owned(), message),
            "{body}"
        );
    }
    let answer = post(found.port, "/admin/downloads", &[&key], "not json").unwrap();
    assert_eq!(refusal(&answer).1, "malformed_request");
    // A chosen folder is not built: refused, nothing made (S-18.22).
    let folder = setup.home.root().join("chosen");
    let answer = start(
        found,
        &[&key],
        &json!({"source": MODEL, "target_dir": folder.to_string_lossy()}),
    );
    assert_eq!(refusal(&answer).0, 400);
    assert_eq!(refusal(&answer).1, "invalid_folder");
    assert!(!folder.exists());
    // The token header is checked first (S-18.13, S-17.5).
    let long = format!("X-Runvil-HF-Token: {}", "t".repeat(513));
    let answer = post(found.port, "/admin/downloads", &[&key, &long], "not json").unwrap();
    assert_eq!(
        refusal(&answer),
        (
            400,
            "malformed_request".to_owned(),
            "The X-Runvil-HF-Token header must be text of at most 512 characters.".to_owned()
        )
    );
    assert!(rows(found).is_empty());
    assert!(requests_ending(&setup.home, "/tree/main").is_empty());
    // Only spaces in `target_dir`: the models folder.
    let answer = start(
        found,
        &[&key],
        &json!({"source": format!("{PLAIN}:Q4_K_M"), "target_dir": "  "}),
    );
    assert_eq!(answer.status, 202, "{}", answer.text());
    assert_eq!(wait_ended(found, 1)["status"], "done");
    assert!(
        repo_dir(&setup.home, PLAIN)
            .join("Plain-Q4_K_M.gguf")
            .is_file()
    );
    finish(setup);
}

#[test]
fn s18_15_s18_19_s17_3_jobs_that_fail_say_why_and_the_gateway_goes_on() {
    let config = HfConfig {
        rules: vec![Rule::new(
            "/api/models/acme/Broken-GGUF/tree",
            200,
            "<html>not json</html>",
        )],
        ..HfConfig::default()
    };
    let setup = setup("s18_19_jobs_that_fail", 10, &config, "");
    let found = &setup.found;
    let key = found.bearer();
    let fails = |source: &str, mmproj: Value| {
        let answer = start(found, &[&key], &json!({"source": source, "mmproj": mmproj}));
        assert_eq!(answer.status, 202, "{}", answer.text());
        let id = answer.json().unwrap()["id"].as_u64().unwrap();
        let ended = wait_ended(found, id);
        assert_eq!(ended["status"], "failed", "{ended}");
        ended["error"].as_str().unwrap().to_owned()
    };
    assert_eq!(
        fails(&format!("{PLAIN}:Q4_K_M"), json!(true)),
        "mmproj is true but the repo has no mmproj file"
    );
    assert_eq!(
        fails(&format!("{REPO}:Q2_K"), Value::Null),
        "no GGUF file for quant \"Q2_K\". Files in the repo: Qwen3-4B-Q4_K_M.gguf, Qwen3-4B-Q8_0.gguf"
    );
    assert_eq!(
        fails("nobody/Nothing-GGUF:Q4_K_M", Value::Null),
        "Hugging Face refused access to nobody/Nothing-GGUF (401). If it is gated or private, accept its license on huggingface.co and save a Hugging Face token in Settings or set HF_TOKEN."
    );
    let broken = fails("acme/Broken-GGUF:Q4_K_M", Value::Null);
    assert!(
        broken.starts_with(
            "contacting Hugging Face: the file list of acme/Broken-GGUF is not readable ("
        ),
        "{broken}"
    );
    // Nothing fetched; the Gateway goes on.
    assert!(requests_ending(&setup.home, ".gguf").is_empty());
    assert_eq!(
        request(found.port, "GET", "/health", &[]).unwrap().status,
        200
    );
    // `mmproj: false` brings no projector.
    let answer = start(
        found,
        &[&key],
        &json!({"source": format!("{REPO}:Q8_0"), "mmproj": false}),
    );
    let id = answer.json().unwrap()["id"].as_u64().unwrap();
    assert_eq!(wait_ended(found, id)["status"], "done");
    let record: Value = serde_json::from_slice(
        &fs::read(repo_dir(&setup.home, REPO).join(".runvil-Q8_0.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(record["mmproj"], Value::Null);
    assert!(requests_ending(&setup.home, "mmproj-Qwen3-4B-f16.gguf").is_empty());
    finish(setup);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn s18_20_s3_10_too_little_free_space_fails_before_anything_is_fetched() {
    // A listed size far beyond any drive.
    let huge = 900_000_000_000_000_000_u64;
    let listing = json!([{
        "type": "file", "oid": "x", "size": 10, "path": "Huge-Q4_K_M.gguf",
        "lfs": {"oid": "ab".repeat(32), "size": huge, "pointerSize": 10},
    }]);
    let config = HfConfig {
        rules: vec![Rule::new(
            "/api/models/acme/Huge-GGUF/tree",
            200,
            &listing.to_string(),
        )],
        ..HfConfig::default()
    };
    let setup = setup("s18_20_too_little_free_space", 10, &config, "");
    let found = &setup.found;
    let [cookie, site] = page(found);
    let answer = start(
        found,
        &[&cookie, &site],
        &json!({"source": "acme/Huge-GGUF:Q4_K_M"}),
    );
    assert_eq!(answer.status, 202, "{}", answer.text());
    let ask = |headers: &[&str]| {
        let answer = request(found.port, "GET", "/admin/downloads", headers).unwrap();
        answer.json().unwrap()["downloads"][0].clone()
    };
    let start_time = std::time::Instant::now();
    let mut failed = ask(&[&cookie, &site]);
    while failed["status"] == "running" {
        assert!(start_time.elapsed().as_secs() < 60, "{failed}");
        std::thread::sleep(std::time::Duration::from_millis(50));
        failed = ask(&[&cookie, &site]);
    }
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["bytes_total"], huge);
    let folder = std::path::absolute(models_dir(&setup.home)).unwrap();
    let error = failed["error"].as_str().unwrap();
    assert!(
        error.starts_with(&format!(
            "Not enough disk space to download acme/Huge-GGUF: need about 900000000.0 GB free in {}, but only ",
            folder.display()
        )),
        "{error}"
    );
    assert!(
        error.ends_with(" GB is available. Free up space and try again."),
        "{error}"
    );
    // A program holding the key sees no path (S-3.10).
    let hidden = ask(&[&found.bearer()]);
    let hidden = hidden["error"].as_str().unwrap();
    assert!(!hidden.contains(&*folder.to_string_lossy()), "{hidden}");
    assert!(hidden.contains("<path>"), "{hidden}");
    assert!(requests_ending(&setup.home, ".gguf").is_empty());
    finish(setup);
}

#[test]
fn s18_13_s3_8_a_job_uses_the_caller_s_token_else_the_owner_s_for_the_page_only() {
    let setup = setup("s18_13_download_tokens", 10, &HfConfig::default(), "");
    let found = &setup.found;
    let key = found.bearer();
    let [cookie, site] = page(found);
    let own = "X-Runvil-HF-Token:  caller-token ";
    let sources = [
        "acme/Plain-GGUF:Q4_K_M",
        "Qwen/Qwen3-4B-GGUF:Q8_0",
        "Qwen/Qwen3-4B-GGUF:Q4_K_M",
    ];
    let callers: [&[&str]; 3] = [&[&key], &[&cookie, &site], &[&key, own]];
    for (id, (source, headers)) in (1..).zip(sources.iter().zip(callers)) {
        let answer = start(found, headers, &json!({"source": source, "mmproj": false}));
        assert_eq!(answer.status, 202, "{}", answer.text());
        assert_eq!(wait_ended(found, id)["status"], "done");
    }
    let bearer = format!("Bearer {OWNER_TOKEN}");
    let tokens = |end: &str| -> Vec<Option<String>> {
        requests_ending(&setup.home, end)
            .iter()
            .map(|sent| sent.header("authorization").map(str::to_owned))
            .collect()
    };
    assert_eq!(tokens("Plain-GGUF/tree/main"), [None]);
    assert_eq!(tokens("Plain-Q4_K_M.gguf"), [None]);
    assert_eq!(tokens("Qwen3-4B-Q8_0.gguf"), [Some(bearer)]);
    assert_eq!(
        tokens("Qwen3-4B-Q4_K_M.gguf"),
        [Some("Bearer caller-token".to_owned())]
    );
    finish(setup);
}
