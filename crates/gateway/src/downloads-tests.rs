use super::Asked;
use super::Downloads;
use super::Jobs;
use super::run::Work;
use super::run::chosen_projector;
use super::run::guarded;
use super::run::part_length;
use super::run::space_refusal;
use crate::download::list::Advice;
use crate::download::list::RepoFile;
use crate::download::pick::parse_source;
use crate::library::Library;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
fn file(path: &str) -> RepoFile {
    RepoFile {
        path: path.to_owned(),
        size: 1,
        sha256: None,
    }
}

#[test]
fn s18_20_the_free_space_refusal_names_what_is_needed_and_what_is_free() {
    let folder = Path::new("C:\\Users\\me\\.runvil\\gateway-v2\\models");
    assert_eq!(
        space_refusal("Qwen/Qwen3-4B-GGUF", 2_540_000_000, folder, 1_000_000_000),
        Some(format!(
            "Not enough disk space to download Qwen/Qwen3-4B-GGUF: need about 2.5 GB free in {}, but only 1.0 GB is available. Free up space and try again.",
            folder.display()
        ))
    );
    assert_eq!(space_refusal("a/b", 10, folder, 10), None);
    assert_eq!(space_refusal("a/b", 0, folder, 0), None);
}

#[test]
fn s18_19_the_projector_comes_unless_mmproj_is_false() {
    let files = [
        file("X-Q4_K_M.gguf"),
        file("mmproj-X-bf16.gguf"),
        file("mmproj-X-f16.gguf"),
    ];
    let chosen = Some(file("mmproj-X-f16.gguf"));
    assert_eq!(chosen_projector(&files, None), Ok(chosen.clone()));
    assert_eq!(chosen_projector(&files, Some(true)), Ok(chosen));
    assert_eq!(chosen_projector(&files, Some(false)), Ok(None));
    let plain = [file("X-Q4_K_M.gguf")];
    assert_eq!(chosen_projector(&plain, None), Ok(None));
    assert_eq!(
        chosen_projector(&plain, Some(true)),
        Err("mmproj is true but the repo has no mmproj file".to_owned())
    );
}

/// A manager of `models` whose Hugging Face takes connections and never
/// answers, downloading into `dir`, with `local` entries.
fn manager(
    dir: &Scratch,
    models: &Models,
    local: Vec<LocalModel>,
    silent: &TcpListener,
) -> Downloads {
    let library =
        Arc::new(Library::new(dir.path().to_path_buf(), local.clone(), models.clone()).unwrap());
    let work = Work {
        models_dir: dir.path().to_path_buf(),
        base_url: format!("http://{}", silent.local_addr().unwrap()),
        token: None,
        advice: Advice::Settings,
        mmproj: None,
        local_models: Arc::new(local),
        library: None,
    };
    Downloads::new(
        Jobs::default(),
        work,
        models.clone(),
        library,
        crate::progress::Queue::default(),
    )
}

fn asked(source: &str) -> Asked {
    Asked {
        source: source.to_owned(),
        parsed: parse_source(source).unwrap(),
        mmproj: None,
        target_dir: Ok(()),
        token: None,
        advice: Advice::Settings,
    }
}

fn local(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

#[tokio::test]
async fn s18_15_s18_17_a_running_job_is_joined_and_cancelled_once() {
    let dir = Scratch::new("downloads-join");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let models = Models::new([], 0);
    let downloads = manager(&dir, &models, Vec::new(), &silent);
    let (job, new) = downloads.start(asked("Qwen/Qwen3-4B-GGUF:Q4_K_M")).unwrap();
    assert!(new);
    assert_eq!(job.id, 1);
    // The same source in another letter case joins it, whatever else is sent.
    let mut again = asked("qwen/qwen3-4b-gguf:q4_k_m");
    again.mmproj = Some(false);
    let (joined, new) = downloads.start(again).unwrap();
    assert!(!new);
    assert_eq!(joined.id, 1);
    let rows = serde_json::to_value(downloads.rows(true)).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["status"], "running");
    assert_eq!(rows[0]["started_by"], "download");
    // A cancel ends it and writes its mark; a second changes nothing.
    assert_eq!(downloads.cancel(1).await, Some(()));
    assert_eq!(downloads.cancel(1).await, Some(()));
    assert_eq!(downloads.cancel(2).await, None);
    let rows = serde_json::to_value(downloads.rows(true)).unwrap();
    assert_eq!(rows[0]["status"], "cancelled");
    assert_eq!(rows[0]["bytes_per_second"], 0);
    let mark = dir
        .join("Qwen")
        .join("Qwen3-4B-GGUF")
        .join(".runvil-Q4_K_M.cancelled");
    assert!(mark.is_file());
    // A new job of the same source is a new job.
    let (job, new) = downloads.start(asked("Qwen/Qwen3-4B-GGUF:Q4_K_M")).unwrap();
    assert!(new);
    assert_eq!(job.id, 2);
    downloads.stop_all().await;
    assert!(!job.is_running());
}

#[tokio::test]
async fn s18_21_s18_16_a_download_is_refused_while_a_model_of_its_repo_loads() {
    let dir = Scratch::new("downloads-refused");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let models = Models::new(["mine".to_owned()], 0);
    let entries = vec![local("mine", "Qwen/Qwen3-4B-GGUF:Q8_0")];
    let downloads = manager(&dir, &models, entries, &silent);
    models.try_begin("mine", State::Downloading);
    models.download_progress("mine", 3, 12);
    let mut sent = asked("QWEN/qwen3-4b-gguf:Q4_K_M");
    // S-18.21 comes before the folder's check.
    sent.target_dir = Err(crate::http::error::ApiError::malformed("never seen"));
    let error = downloads.start(sent).unwrap_err().object();
    assert_eq!(error["code"], "model_load_in_progress");
    assert_eq!(
        error["message"],
        "A model load for 'QWEN/qwen3-4b-gguf' is in progress and may be downloading it. Wait for the load to finish (or cancel it), then start the download."
    );
    // The load's own row, after the jobs.
    let rows = serde_json::to_value(downloads.rows(true)).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], serde_json::Value::Null);
    assert_eq!(rows[0]["source"], "Qwen/Qwen3-4B-GGUF:Q8_0");
    assert_eq!(rows[0]["model"], "mine");
    assert_eq!(rows[0]["started_by"], "load");
    assert_eq!(
        (
            rows[0]["bytes_done"].clone(),
            rows[0]["bytes_total"].clone()
        ),
        (3.into(), 12.into())
    );
    // Another repo downloads; once the load is over, this one does too.
    let (other, _) = downloads.start(asked("Qwen/Qwen3-8B-GGUF:Q4_K_M")).unwrap();
    models.cancelled("mine", false);
    let (job, new) = downloads.start(asked("Qwen/Qwen3-4B-GGUF:Q4_K_M")).unwrap();
    assert!(new);
    // A chosen folder is refused only after that.
    let mut sent = asked("Qwen/Qwen3-1B-GGUF:Q4_K_M");
    sent.target_dir = Err(crate::http::error::ApiError::malformed("chosen"));
    assert_eq!(
        downloads.start(sent).unwrap_err().object()["message"],
        "chosen"
    );
    downloads.stop_all().await;
    assert!(!job.is_running() && !other.is_running());
}

#[tokio::test]
async fn s1_24_s1_25_no_download_starts_once_the_gateway_is_stopping() {
    let dir = Scratch::new("downloads-stopping");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let models = Models::new([], 0);
    let downloads = manager(&dir, &models, Vec::new(), &silent);
    let (job, _) = downloads.start(asked("a/b:Q4_K_M")).unwrap();
    downloads.refuse_new();
    let refused = downloads.start(asked("a/c:Q4_K_M")).unwrap_err();
    assert_eq!(refused.status().as_u16(), 503);
    let error = refused.object();
    assert_eq!(error["code"], "gateway_stopping");
    assert_eq!(error["type"], "server_error");
    assert_eq!(error["message"], "the Gateway is shutting down");
    // Running ones are still cancelled and marked.
    downloads.stop_all().await;
    assert!(!job.is_running());
    assert!(
        dir.join("a")
            .join("b")
            .join(".runvil-Q4_K_M.cancelled")
            .is_file()
    );
}

#[test]
fn s18_4_s18_20_a_part_file_longer_than_listed_counts_as_nothing() {
    let dir = Scratch::new("downloads-long-part");
    let target = dir.join("X-Q4_K_M.gguf");
    assert_eq!(part_length(&target, 10), 0);
    std::fs::write(dir.join("X-Q4_K_M.gguf.part"), [0; 4]).unwrap();
    assert_eq!(part_length(&target, 10), 4);
    assert_eq!(part_length(&target, 4), 4);
    // Longer than listed: it is deleted and fetched again from the start.
    assert_eq!(part_length(&target, 3), 0);
}

#[test]
fn s18_15_a_job_whose_thread_panics_ends_failed_and_lets_go_of_its_files() {
    let jobs = Jobs::default();
    let job = jobs
        .table()
        .add("a/b:Q".to_owned(), parse_source("a/b:Q").unwrap());
    let path = Path::new("C:/models/a/b/X.gguf");
    guarded(&job, || {
        let _writing = jobs.claim(path).unwrap();
        panic!("a bug");
    });
    let row = serde_json::to_value(job.row()).unwrap();
    assert_eq!(row["status"], "failed");
    assert_eq!(row["error"], "the download stopped unexpectedly: a bug");
    assert!(jobs.active().is_empty());
    assert!(jobs.claim(path).is_some());
}

#[test]
fn s3_15_the_token_never_shows_in_debug_output() {
    let dir = Scratch::new("downloads-debug");
    let work = Work {
        models_dir: dir.path().to_path_buf(),
        base_url: "http://127.0.0.1:9".to_owned(),
        token: Some("hf_secret_token".to_owned()),
        advice: Advice::Header,
        mmproj: None,
        local_models: Arc::new(Vec::new()),
        library: None,
    };
    let mut sent = asked("a/b:Q");
    sent.token = Some("hf_secret_token".to_owned());
    for shown in [format!("{work:?}"), format!("{sent:?}")] {
        assert!(!shown.contains("hf_secret_token"), "{shown}");
        assert!(shown.contains("<hidden>"), "{shown}");
    }
}

#[tokio::test]
async fn s19_24_a_repo_being_written_is_not_removed_and_one_being_removed_is_not_downloaded() {
    let dir = Scratch::new("downloads-removal");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let models = Models::new(["mine".to_owned(), "other".to_owned()], 0);
    let entries = vec![
        local("mine", "acme/Eyes-GGUF:Q8_0"),
        local("other", "acme/Eyes-GGUF:Q4_K_M"),
    ];
    let downloads = manager(&dir, &models, entries, &silent);
    // The model being removed may itself be loading: its unload cancels it.
    models.try_begin("mine", State::Loading);
    downloads
        .check_removal("acme/Eyes-GGUF", "mine", "mine")
        .unwrap();
    // Another version of the repo loading may be fetching the projector.
    models.try_begin("other", State::Downloading);
    let error = downloads
        .check_removal("ACME/eyes-gguf", "mine", "mine")
        .unwrap_err()
        .object();
    assert_eq!(error["code"], "download_in_progress");
    assert_eq!(
        error["message"],
        "'mine' was not removed: a download or load of 'ACME/eyes-gguf' is in progress; wait for it to finish (or cancel it), then try again"
    );
    models.cancelled("other", false);
    models.cancelled("mine", false);
    // While it is removed, no download of it starts; another repo does.
    let held = downloads
        .hold_removal("acme/Eyes-GGUF", "mine", "mine")
        .unwrap();
    let error = downloads
        .start(asked("ACME/Eyes-GGUF:Q2_K"))
        .unwrap_err()
        .object();
    assert_eq!(error["code"], "remove_in_progress");
    let (other, _) = downloads.start(asked("acme/Ears-GGUF:Q4_K_M")).unwrap();
    drop(held);
    // Once it is done, it downloads, and while it downloads it is not removed.
    let (job, new) = downloads.start(asked("acme/Eyes-GGUF:Q2_K")).unwrap();
    assert!(new);
    let error = downloads
        .hold_removal("acme/eyes-GGUF", "mine", "mine")
        .unwrap_err();
    assert_eq!(error.object()["code"], "download_in_progress");
    assert!(
        downloads
            .check_removal("acme/Eyes-GGUF", "mine", "mine")
            .is_err()
    );
    downloads.stop_all().await;
    assert!(!job.is_running() && !other.is_running());
}

#[tokio::test]
async fn s19_2_a_finished_download_brings_the_library_up_to_date() {
    let dir = Scratch::new("downloads-update");
    // Its file is already there, so the job only reads the list and writes
    // the record.
    let repo_dir = dir.join("acme").join("Tiny-GGUF");
    std::fs::create_dir_all(&repo_dir).unwrap();
    std::fs::write(repo_dir.join("Tiny-Q8_0.gguf"), b"weights").unwrap();
    let list = br#"[{"type":"file","path":"Tiny-Q8_0.gguf","size":7}]"#;
    let mut answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        list.len()
    )
    .into_bytes();
    answer.extend_from_slice(list);
    let address = crate::llama::scratch::serving(answer).await;
    let models = Models::new([], 0);
    let library =
        Arc::new(Library::new(dir.path().to_path_buf(), Vec::new(), models.clone()).unwrap());
    let work = Work {
        models_dir: dir.path().to_path_buf(),
        base_url: address,
        token: None,
        advice: Advice::Settings,
        mmproj: None,
        local_models: Arc::new(Vec::new()),
        library: None,
    };
    let downloads = Downloads::new(
        Jobs::default(),
        work,
        models,
        Arc::clone(&library),
        crate::progress::Queue::default(),
    );
    let (job, _) = downloads.start(asked("acme/Tiny-GGUF:Q8_0")).unwrap();
    // Nobody asks the library: the job's end brings it up to date.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while library.last_names() != ["acme/Tiny-GGUF:Q8_0"] {
        assert!(
            std::time::Instant::now() < deadline,
            "never listed; the job: {:?}",
            serde_json::to_value(job.row()).unwrap()
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(serde_json::to_value(job.row()).unwrap()["status"], "done");
}

#[tokio::test]
async fn s19_38_no_download_starts_while_the_models_folder_is_cleared() {
    let dir = Scratch::new("downloads-clearing");
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let models = Models::new(Vec::<String>::new(), 0);
    let downloads = manager(&dir, &models, Vec::new(), &silent);
    let held = downloads.hold_clear();
    let error = downloads
        .start(asked("acme/Eyes-GGUF:Q2_K"))
        .unwrap_err()
        .object();
    assert_eq!(error["code"], "remove_in_progress");
    assert_eq!(
        error["message"],
        "'acme/Eyes-GGUF' is being removed from disk; start the download again when that is done"
    );
    drop(held);
    let (job, new) = downloads.start(asked("acme/Eyes-GGUF:Q2_K")).unwrap();
    assert!(new);
    downloads.stop_all().await;
    assert!(!job.is_running());
}
