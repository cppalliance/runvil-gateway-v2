use super::bytes_total;
use crate::llama::scratch::Scratch;
use std::fs;
#[test]
fn s10_22_the_bytes_to_load_add_up_a_split_models_parts_and_its_projector() {
    let scratch = Scratch::new("bytes_total");
    let folder = scratch.path();
    let write = |name: &str, len: usize| {
        let path = folder.join(name);
        fs::write(&path, vec![0u8; len]).unwrap();
        path
    };
    let single = write("one.gguf", 10);
    let projector = write("mmproj-f16.gguf", 7);
    assert_eq!(bytes_total(&single, None), 10);
    assert_eq!(bytes_total(&single, Some(&projector)), 17);
    let first = write("Big-Q4-00001-of-00003.GGUF", 5);
    write("Big-Q4-00002-of-00003.GGUF", 6);
    write("Big-Q4-00003-of-00003.GGUF", 7);
    write("Big-Q4-00004-of-00003.GGUF", 100);
    assert_eq!(bytes_total(&first, Some(&projector)), 25);
    // A missing part, and a missing file, count as 0.
    let gap = write("Gap-00001-of-00002.gguf", 3);
    assert_eq!(bytes_total(&gap, None), 3);
    assert_eq!(bytes_total(&folder.join("none.gguf"), None), 0);
    // Only the first part names the others.
    let second = folder.join("Big-Q4-00002-of-00003.GGUF");
    assert_eq!(bytes_total(&second, None), 6);
}

#[test]
#[cfg(windows)]
fn s2_18_s11_19_a_load_whose_template_file_has_no_device_starts_no_model_server() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{Loader, Outcome};
    use crate::llama::models::{Models, State};
    use crate::settings::{LocalModel, Written};
    use gateway_platform::test_support::FakeDrives;
    // A remembered network drive that is not connected now: handing the
    // path to the model server would make Windows reconnect it.
    let scratch = Scratch::new("load-template-no-device");
    let fake = FakeDrives::here();
    let path = format!(r"{}:\templates\t.jinja", fake.no_device_letter());
    let _stand_in = fake.install();
    let file = scratch.join("m.gguf");
    fs::write(&file, b"GGUF").unwrap();
    let models = Models::new(["m".to_owned()], 0);
    let loader = Loader {
        logs_dir: scratch.join("logs"),
        secrets: gateway_platform::Secrets::default(),
        ports: crate::llama::server::Ports::default(),
        limits: std::sync::Mutex::new(crate::llama::server::Limits {
            stall: Duration::from_secs(5),
            max: Duration::from_secs(5),
        }),
        models: models.clone(),
        progress: crate::progress::Progress::default(),
        help: crate::llama::help::Cache::default(),
        slots_dir: scratch.join("slots"),
        jobs: crate::downloads::Jobs::default(),
        record: crate::llama::children::Record::in_folder(&scratch.join("run")),
        fallback: crate::llama::fallback::Fallback::new(
            scratch.join("runtime"),
            scratch.join("llama.cpp"),
            Arc::new(Mutex::new(None)),
        ),
        home: scratch.join("home"),
        templates_dir: scratch.join("chat-templates"),
        hold: Mutex::default(),
        saves: crate::llama::loads::Saves::default(),
    };
    let model = LocalModel {
        name: "m".to_owned(),
        source: file.display().to_string(),
        chat_template_file: Some(Written::Text(path.clone())),
        ..LocalModel::default()
    };
    let reason = format!("model \"m\": chat_template_file ({path}): Path does not exist");
    let program = scratch.join("llama-server.exe");
    assert_eq!(
        loader.load(&program, &model, &file, (None, None, None), None),
        Outcome::Failed(reason.clone())
    );
    assert_eq!(models.state("m"), Some((State::Failed, Some(reason))));
    // No model server was started: none has a log or a record entry.
    assert!(!scratch.join("logs").exists());
    assert!(!scratch.join("run").exists());
}

#[test]
#[cfg(windows)]
fn s11_18_s1_18_a_crashed_model_servers_template_file_is_deleted() {
    use std::process::{Command, Stdio};
    use std::sync::Arc;

    use crate::llama::models::Models;
    use crate::llama::options::LoadOptions;
    use crate::llama::server::{Override, put};

    let scratch = Scratch::new("crash-template");
    let template = scratch.join("override-m-62c66a7a.jinja");
    let given = LoadOptions {
        template: Some(Override {
            path: template.clone(),
            text: "{{ messages }}".to_owned(),
            at: 0,
        }),
        ..LoadOptions::default()
    };
    let (_, written) = put("m", &given);
    let mut child = Command::new("cmd")
        .args(["/c", "exit 3"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let status = child.wait().unwrap();
    let server = Arc::new(crate::llama::server::Server::for_tests_with(
        "m", child, written,
    ));
    assert!(template.exists());
    // Noticed at once, before any new start of the model could write it
    // again (S-1.17).
    super::noticed(&Models::new(["m".to_owned()], 0), "m", &server, status);
    assert!(!template.exists());
}

#[test]
fn s10_23_s1_2_a_failed_load_ends_its_own_progress_text_and_leaves_another_s() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{Loader, Outcome};
    use crate::llama::models::Models;
    use crate::settings::LocalModel;
    let scratch = Scratch::new("load-failed-idle");
    let models = Models::new(["m".to_owned()], 0);
    let progress = crate::progress::Progress::default();
    let speech = progress.begin("Getting the speech runtime");
    let loader = Loader {
        logs_dir: scratch.join("logs"),
        secrets: gateway_platform::Secrets::default(),
        ports: crate::llama::server::Ports::default(),
        limits: Mutex::new(crate::llama::server::Limits {
            stall: Duration::from_secs(5),
            max: Duration::from_secs(5),
        }),
        models,
        progress: progress.clone(),
        help: crate::llama::help::Cache::default(),
        slots_dir: scratch.join("slots"),
        jobs: crate::downloads::Jobs::default(),
        record: crate::llama::children::Record::in_folder(&scratch.join("run")),
        fallback: crate::llama::fallback::Fallback::new(
            scratch.join("runtime"),
            scratch.join("llama.cpp"),
            Arc::new(Mutex::new(None)),
        ),
        home: scratch.join("home"),
        templates_dir: scratch.join("chat-templates"),
        hold: Mutex::default(),
        saves: crate::llama::loads::Saves::default(),
    };
    let file = scratch.join("m.gguf");
    fs::write(&file, b"GGUF").unwrap();
    let model = LocalModel {
        name: "m".to_owned(),
        source: file.display().to_string(),
        ..LocalModel::default()
    };
    let program = scratch.join("no-such-llama-server.exe");
    let outcome = loader.load(&program, &model, &file, (None, None, None), None);
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    // The speech load's text, begun before, shows again and is not touched.
    assert_eq!(progress.snapshot().text, "Getting the speech runtime");
    drop(speech);
    assert_eq!(progress.snapshot(), gateway_platform::Summary::default());
}
