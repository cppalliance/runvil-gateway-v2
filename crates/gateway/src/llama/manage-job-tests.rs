use super::*;
fn start(automatic: bool) -> Start<'static> {
    Start {
        operation: Operation::Install,
        requested_backend: Some("auto"),
        from_tag: None,
        automatic,
    }
}

#[test]
fn s13_26_progress_steps() {
    assert!(downloading(0, 100).abs() < f64::EPSILON);
    assert!((downloading(50, 100) - 0.45).abs() < 1e-9);
    assert!((downloading(100, 100) - 0.9).abs() < 1e-9);
    assert!((downloading(500, 100) - 0.9).abs() < 1e-9);
    assert!(downloading(5, 0).abs() < f64::EPSILON);
    assert!(downloading(99, 100) < UNPACKING);
    let steps = [downloading(1, 1), UNPACKING, TRYING, PLACING, DONE];
    assert!(steps.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!((DONE - 1.0).abs() < f64::EPSILON);
}

#[test]
fn s13_26_job_idle_with_nulls_before_first_job() {
    let job = Job::default();
    let shown = serde_json::to_value(job.view()).unwrap();
    assert_eq!(
        shown,
        serde_json::json!({
            "state": "idle", "operation": null, "requested_backend": null, "message": null,
            "from_tag": null, "to_tag": null, "reload_required": null, "error": null,
            "progress": null, "phase": null, "started_at": null, "finished_at": null,
        })
    );
    assert!(!job.automatic_install_running());
    let names = [Operation::Install, Operation::Update, Operation::Switch]
        .map(|operation| serde_json::to_value(operation).unwrap());
    assert_eq!(names, ["install", "update", "switch"]);
}

#[test]
fn s13_26_one_job_at_a_time_and_its_end() {
    let job = Job::default();
    assert!(job.begin(start(true)));
    assert!(job.automatic_install_running());
    assert!(!job.begin(start(false)), "a second job while one runs");
    job.step("downloading", "downloading x.zip (1.0 MB)".to_owned(), 0.45);
    let view = job.view();
    assert_eq!(view.state, JobState::Running);
    assert_eq!(view.phase.as_deref(), Some("downloading"));
    assert_eq!(view.progress, Some(0.45));
    assert!(view.started_at.is_some());
    job.succeed("b1", false, "Installed llama.cpp b1 (cpu).".to_owned());
    let view = job.view();
    assert_eq!(view.state, JobState::Success);
    assert_eq!(view.to_tag.as_deref(), Some("b1"));
    assert_eq!(view.reload_required, Some(false));
    assert_eq!(view.progress, Some(DONE));
    assert!(view.finished_at.is_some());
    assert!(!job.automatic_install_running());
    // A later job may start; a failure keeps its reason.
    assert!(job.begin(start(false)));
    assert!(!job.automatic_install_running());
    job.fail("The install failed.", "no build");
    let view = job.view();
    assert_eq!(view.state, JobState::Error);
    assert_eq!(view.error.as_deref(), Some("no build"));
    assert_eq!(view.to_tag, None);
    // Steps after the end change nothing.
    job.step("unpacking", "unpacking".to_owned(), UNPACKING);
    assert_eq!(job.view().phase, None);
}

fn change(operation: Operation) -> Start<'static> {
    Start {
        operation,
        requested_backend: Some("cpu"),
        from_tag: Some("b1"),
        automatic: false,
    }
}

#[test]
fn s13_27_loads_are_refused_only_while_the_job_says_so_and_runs() {
    let job = Job::default();
    assert!(!job.loads_refused());
    assert!(job.begin(change(Operation::Switch)));
    // A switch refuses loads only once its checks have passed (S-13.33).
    assert!(!job.loads_refused());
    job.refuse_loads();
    assert!(job.loads_refused());
    // Not shown in the job.
    let shown = serde_json::to_value(job.view()).unwrap();
    assert!(shown.get("refusing_loads").is_none(), "{shown}");
    // Allowed again as soon as it ends, whether it succeeded or failed.
    job.fail("Could not switch llama.cpp to cpu.", "no build");
    assert!(!job.loads_refused());
    assert!(job.begin(change(Operation::Update)));
    job.refuse_loads();
    job.succeed("b2", true, "Updated.".to_owned());
    assert!(!job.loads_refused());
    // Nothing changes once the job has ended.
    job.refuse_loads();
    assert!(!job.loads_refused());
}

#[test]
fn s13_32_the_message_and_from_tag_follow_the_steps_and_a_refusal_ends_the_job() {
    let job = Job::default();
    assert!(job.begin(change(Operation::Switch)));
    job.say("Checking the cpu llama.cpp build...", None);
    assert_eq!(
        job.view().message.as_deref(),
        Some("Checking the cpu llama.cpp build...")
    );
    assert_eq!(job.view().from_tag.as_deref(), Some("b1"));
    job.say("Installing the cpu llama.cpp build...", Some("b7"));
    assert_eq!(job.view().from_tag.as_deref(), Some("b7"));
    job.refuse("llama.cpp is already set to cpu.", true);
    let view = job.view();
    assert_eq!(view.state, JobState::Success, "{view:?}");
    assert_eq!(view.progress, Some(DONE));
    assert_eq!(
        view.message.as_deref(),
        Some("llama.cpp is already set to cpu.")
    );
    assert_eq!(
        view.error.as_deref(),
        Some("llama.cpp is already set to cpu.")
    );
    assert!(view.finished_at.is_some());
    assert!(job.begin(change(Operation::Switch)));
    job.refuse(
        "No cpu llama.cpp build is available for this machine.",
        false,
    );
    let view = job.view();
    assert_eq!(view.state, JobState::Error);
    assert_eq!(view.message, view.error);
    assert!(view.finished_at.is_some());
}

#[test]
fn s13_33_a_failure_before_stopping_models_says_no_reload_is_needed() {
    let job = Job::default();
    assert!(job.begin(change(Operation::Switch)));
    job.fail_before_stopping(
        "Could not switch llama.cpp to cpu; no model was stopped.",
        "why",
    );
    let view = job.view();
    assert_eq!(view.state, JobState::Error);
    assert_eq!(view.reload_required, Some(false));
    assert_eq!(view.error.as_deref(), Some("why"));
}

#[test]
fn s13_34_a_dropped_request_ends_the_job_unless_disarmed() {
    let job = Job::default();
    assert!(job.begin(change(Operation::Update)));
    job.refuse_loads();
    let armed = job.end_if_dropped();
    drop(armed);
    let view = job.view();
    assert_eq!(view.state, JobState::Error);
    assert_eq!(view.message.as_deref(), Some(DROPPED));
    assert_eq!(view.error.as_deref(), Some(DROPPED));
    assert!(view.finished_at.is_some());
    assert!(!job.loads_refused(), "loads are allowed again");
    // Disarmed: the job runs on.
    assert!(job.begin(change(Operation::Switch)));
    job.end_if_dropped().disarm();
    assert_eq!(job.view().state, JobState::Running);
}

#[test]
fn s13_34_a_guard_never_ends_a_later_job() {
    let job = Job::default();
    assert!(job.begin(change(Operation::Switch)));
    let armed = job.end_if_dropped();
    job.refuse(
        "No cpu llama.cpp build is available for this machine.",
        false,
    );
    assert!(job.begin(change(Operation::Update)));
    drop(armed);
    assert_eq!(job.view().state, JobState::Running);
}
