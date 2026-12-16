use super::System;
use crate::scratch::Scratch;
use serde_json::json;
#[tokio::test]
async fn s12_10_without_a_model_server_there_are_no_cards_and_the_hub_is_hugging_face() {
    let scratch = Scratch::new("system-report");
    let system = System::new(vec![scratch.join("models")]);
    let report = serde_json::to_value(system.report(true).await).unwrap();
    let keys: Vec<&str> = report
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "cpu",
            "ram",
            "disk",
            "gpu_backend",
            "gpu_source",
            "gpu_note",
            "gpus",
            "hub"
        ]
    );
    assert_eq!(report["gpu_backend"], json!("unknown"));
    assert_eq!(report["gpu_source"], json!("none"));
    assert_eq!(report["gpu_note"], json!(null));
    assert_eq!(report["gpus"], json!([]));
    assert_eq!(report["hub"], json!("huggingface"));
    #[cfg(windows)]
    assert_eq!(
        report["disk"]["path"],
        json!(scratch.path().to_string_lossy())
    );
    #[cfg(not(windows))]
    assert_eq!(
        report["disk"],
        json!({
            "path": null, "total_gb": null, "free_gb": null, "percent_used": null
        })
    );
    let hidden = serde_json::to_value(system.report(false).await).unwrap();
    assert_eq!(
        hidden["disk"]["path"],
        if cfg!(windows) {
            json!("")
        } else {
            json!(null)
        }
    );
}

#[tokio::test]
async fn s12_10_a_program_that_cannot_run_gives_no_cards_and_its_reason() {
    let scratch = Scratch::new("system-no-program");
    let system = System::new(Vec::new());
    system.use_program(Some(scratch.join("llama-server.exe")));
    let report = serde_json::to_value(system.report(false).await).unwrap();
    assert_eq!(report["gpu_source"], json!("none"));
    assert_eq!(report["gpus"], json!([]));
    let note = report["gpu_note"].as_str().unwrap();
    assert!(
        note.starts_with("llama-server --list-devices failed ("),
        "{note}"
    );
    assert_eq!(
        report["disk"],
        json!({"path": null, "total_gb": null, "free_gb": null, "percent_used": null})
    );
}
