use super::Counts;
use super::Jobs;
use super::KEPT_FINISHED;
use super::Row;
use super::Status;
use crate::download::pick::parse_source;
use crate::llama::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::time::Duration;
fn row(done: u64, total: u64, running_for: Option<Duration>) -> Value {
    let row = Row::new(
        Some(1),
        "a/b:Q".to_owned(),
        "running",
        None,
        Counts {
            done,
            total,
            running_for,
        },
        None,
        "download",
    );
    serde_json::to_value(row).unwrap()
}

#[test]
fn s18_16_a_row_s_fields_in_order() {
    let row = Row::new(
        None,
        "a/b:Q".to_owned(),
        "running",
        Some("x".to_owned()),
        Counts {
            done: 1,
            total: 2,
            running_for: None,
        },
        Some("m".to_owned()),
        "load",
    );
    let text = serde_json::to_string(&row).unwrap();
    assert_eq!(
        text,
        "{\"id\":null,\"source\":\"a/b:Q\",\"status\":\"running\",\"error\":\"x\",\"bytes_done\":1,\"bytes_total\":2,\"fraction\":0.5,\"bytes_per_second\":0,\"eta_seconds\":null,\"model\":\"m\",\"started_by\":\"load\"}"
    );
}

#[test]
fn s18_16_fraction_speed_and_time_left() {
    // No total yet: no fraction.
    let early = row(0, 0, Some(Duration::from_secs(2)));
    assert_eq!(early["fraction"], Value::Null);
    assert_eq!(early["bytes_per_second"], 0);
    assert_eq!(early["eta_seconds"], Value::Null);
    // 300 of 1,000 bytes in 2 seconds: 150 a second, 700 left, 5 s (4.67).
    let half = row(300, 1000, Some(Duration::from_secs(2)));
    assert_eq!(half["fraction"], json!(0.3));
    assert_eq!(half["bytes_per_second"], 150);
    assert_eq!(half["eta_seconds"], 5);
    // Never above 1.0, and nothing left: no time left.
    let over = row(1200, 1000, Some(Duration::from_secs(1)));
    assert_eq!(over["fraction"], json!(1.0));
    assert_eq!(over["eta_seconds"], Value::Null);
    // Not running: no speed.
    let ended = row(300, 1000, None);
    assert_eq!(ended["bytes_per_second"], 0);
    assert_eq!(ended["eta_seconds"], Value::Null);
    // Nothing yet, no speed: no time left.
    let none = row(0, 1000, Some(Duration::from_secs(1)));
    assert_eq!(none["eta_seconds"], Value::Null);
    // Huge counts never overflow.
    let huge = row(u64::MAX, u64::MAX, Some(Duration::from_nanos(1)));
    assert_eq!(huge["fraction"], json!(1.0));
}

#[test]
fn s18_16_s3_9_s3_10_a_row_as_a_key_holder_sees_it() {
    let row = Row::new(
        Some(1),
        "a/b:Q".to_owned(),
        "failed",
        Some("saving C:\\x\\y: denied".to_owned()),
        Counts {
            done: 0,
            total: 0,
            running_for: None,
        },
        Some("C:\\m.gguf".to_owned()),
        "download",
    )
    .shown(|_| "code".to_owned(), |_| "hidden".to_owned());
    let value = serde_json::to_value(row).unwrap();
    assert_eq!(value["model"], "code");
    assert_eq!(value["error"], "hidden");
}

fn source(text: &str) -> crate::download::pick::HfSource {
    parse_source(text).unwrap()
}

#[test]
fn s18_16_s18_17_jobs_are_numbered_and_end_once() {
    let jobs = Jobs::default();
    let first = jobs.table().add("a/b:Q".to_owned(), source("a/b:Q"));
    let second = jobs.table().add("a/c:Q".to_owned(), source("a/c:Q"));
    assert_eq!((first.id, second.id), (1, 2));
    assert!(jobs.table().running("A/B:q").is_some());
    // A cancel ends it at once; an end after that changes nothing.
    assert!(first.cancel());
    assert!(!first.cancel());
    assert!(!first.end(Status::Done("a/b:Q".to_owned())));
    assert_eq!(
        serde_json::to_value(first.row()).unwrap()["status"],
        "cancelled"
    );
    assert!(jobs.table().running("a/b:Q").is_none());
    // A finished job is not cancelled.
    assert!(second.end(Status::Failed("why".to_owned())));
    assert!(!second.cancel());
    let value = serde_json::to_value(second.row()).unwrap();
    assert_eq!(
        (value["status"].clone(), value["error"].clone()),
        (json!("failed"), json!("why"))
    );
    assert_eq!(jobs.find(2).unwrap().id, 2);
    assert!(jobs.find(3).is_none());
}

#[test]
fn s18_16_every_running_job_and_the_50_newest_finished_are_kept() {
    let jobs = Jobs::default();
    let running = jobs.table().add("r/r:Q".to_owned(), source("r/r:Q"));
    for n in 0..60 {
        let text = format!("a/b{n}:Q");
        let job = jobs.table().add(text.clone(), source(&text));
        job.end(Status::Done(text));
        job.finished();
    }
    let listed = jobs.listed();
    assert_eq!(listed.len(), KEPT_FINISHED + 1);
    assert_eq!(listed[0].id, running.id);
    assert_eq!(listed[1].source, "a/b10:Q");
    assert_eq!(listed.last().unwrap().source, "a/b59:Q");
    // A new job forgets the older finished ones for good.
    jobs.table().add("n/n:Q".to_owned(), source("n/n:Q"));
    assert!(jobs.find(5).is_none());
    assert_eq!(jobs.listed().len(), KEPT_FINISHED + 2);
    assert_eq!(jobs.active().len(), 2);
}

#[test]
fn s18_21_a_load_is_refused_while_a_job_writes_its_repo() {
    let dir = Scratch::new("downloads-refuse-load");
    let jobs = Jobs::default();
    let models = dir.path();
    assert_eq!(jobs.refuses_load(models, "Qwen/Qwen3-4B-GGUF:Q4_K_M"), None);
    let job = jobs.table().add(
        "qwen/qwen3-4b-gguf:q8_0".to_owned(),
        source("qwen/qwen3-4b-gguf:q8_0"),
    );
    let refused = Some(
        "'Qwen/Qwen3-4B-GGUF' is currently being downloaded by the download manager".to_owned(),
    );
    // Another version, not complete on the computer: refused.
    assert_eq!(
        jobs.refuses_load(models, "Qwen/Qwen3-4B-GGUF:Q4_K_M"),
        refused
    );
    // The same version, any letter case: refused.
    assert_eq!(
        jobs.refuses_load(models, "Qwen/Qwen3-4B-GGUF:Q8_0"),
        Some(
            "'Qwen/Qwen3-4B-GGUF' is currently being downloaded by the download manager".to_owned()
        )
    );
    // Another repo, or not a Hugging Face model: not refused.
    assert_eq!(jobs.refuses_load(models, "Qwen/Qwen3-8B-GGUF:Q4_K_M"), None);
    assert_eq!(jobs.refuses_load(models, "C:\\models\\x.gguf"), None);
    // Another version complete on the computer: it loads.
    let repo_dir = models.join("Qwen").join("Qwen3-4B-GGUF");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(repo_dir.join("Qwen3-4B-Q4_K_M.gguf"), b"abc").unwrap();
    assert_eq!(jobs.refuses_load(models, "Qwen/Qwen3-4B-GGUF:Q4_K_M"), None);
    // Once the job and its thread have ended, nothing is refused.
    job.end(Status::Failed("x".to_owned()));
    job.finished();
    assert_eq!(jobs.refuses_load(models, "Qwen/Qwen3-4B-GGUF:Q8_0"), None);
}

#[test]
fn s18_3_one_job_at_a_time_writes_a_file() {
    let jobs = Jobs::default();
    let path = std::path::Path::new("C:/models/Qwen/X/mmproj-X-f16.gguf");
    let first = jobs.claim(path).unwrap();
    // Another job, the path in another letter case: it waits.
    assert!(
        jobs.claim(std::path::Path::new("C:/models/qwen/x/MMPROJ-X-F16.gguf"))
            .is_none()
    );
    // Another file is free.
    let other = jobs.claim(std::path::Path::new("C:/models/Qwen/X/X-Q8_0.gguf"));
    assert!(other.is_some());
    // Given back when dropped.
    drop(first);
    assert!(jobs.claim(path).is_some());
}

#[test]
fn s18_17_past_the_commit_point_a_cancel_is_too_late() {
    let jobs = Jobs::default();
    let job = jobs.table().add("a/b:Q".to_owned(), source("a/b:Q"));
    assert!(job.commit());
    // Committed once, it stays so; it still runs and is listed as such.
    assert!(job.commit());
    assert!(!job.cancel());
    assert!(job.is_running());
    assert_eq!(
        serde_json::to_value(job.row()).unwrap()["status"],
        "running"
    );
    // It ends done, not cancelled.
    assert!(job.end(Status::Done("a/b:Q".to_owned())));
    assert_eq!(serde_json::to_value(job.row()).unwrap()["status"], "done");
}

#[test]
fn s18_17_a_cancelled_job_never_reaches_its_commit_point() {
    let jobs = Jobs::default();
    let job = jobs.table().add("a/b:Q".to_owned(), source("a/b:Q"));
    assert!(job.cancel());
    assert!(!job.commit());
}

#[test]
fn s18_21_a_cancelled_job_holds_its_repo_until_its_thread_has_stopped() {
    let dir = Scratch::new("downloads-held-until-stopped");
    let jobs = Jobs::default();
    let job = jobs.table().add("a/b:Q".to_owned(), source("a/b:Q"));
    assert!(job.cancel());
    // Its thread may still be writing: a load of the version waits.
    assert!(jobs.refuses_load(dir.path(), "a/b:Q").is_some());
    assert_eq!(jobs.active().len(), 1);
    job.finished();
    assert_eq!(jobs.refuses_load(dir.path(), "a/b:Q"), None);
    assert!(jobs.active().is_empty());
}

#[test]
fn s19_24_a_load_is_refused_while_its_repo_is_removed_from_disk() {
    let dir = Scratch::new("downloads-refuse-load-removing");
    let jobs = Jobs::default();
    jobs.table().removing.push("qwen/qwen3-4b-gguf".to_owned());
    // Any version of the repo, any letter case, even one complete on disk.
    let repo_dir = dir.path().join("Qwen").join("Qwen3-4B-GGUF");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(repo_dir.join("Qwen3-4B-Q4_K_M.gguf"), b"abc").unwrap();
    for (source, repo) in [
        ("Qwen/Qwen3-4B-GGUF:Q4_K_M", "Qwen/Qwen3-4B-GGUF"),
        ("QWEN/qwen3-4b-gguf:Q8_0", "QWEN/qwen3-4b-gguf"),
    ] {
        assert_eq!(
            jobs.refuses_load(dir.path(), source),
            Some(format!(
                "'{repo}' is being removed from disk; load it again when that is done"
            )),
        );
    }
    // Another repo loads; once the removal is done, so does this one.
    assert_eq!(
        jobs.refuses_load(dir.path(), "Qwen/Qwen3-8B-GGUF:Q8_0"),
        None
    );
    jobs.table().removing.clear();
    assert_eq!(
        jobs.refuses_load(dir.path(), "Qwen/Qwen3-4B-GGUF:Q8_0"),
        None
    );
}
