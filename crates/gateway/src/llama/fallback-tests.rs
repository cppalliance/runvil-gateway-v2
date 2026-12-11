use super::Fallback;
use super::Placement;
use super::Reason;
use super::processor_options;
use crate::llama::find::Source;
use crate::llama::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
/// An install in `folder` with `libraries` and a record whose choice is
/// `choice`; its program.
fn install(folder: &Path, libraries: &[&str], choice: Option<&str>) -> std::path::PathBuf {
    fs::create_dir_all(folder).unwrap();
    for library in libraries {
        fs::write(folder.join(library), b"").unwrap();
    }
    let program = folder.join("llama-server.exe");
    fs::write(&program, b"program").unwrap();
    let mut record = serde_json::json!({
        "tag": "b1", "backend": "vulkan", "asset": "a.zip", "sha256": "0".repeat(64),
        "size_bytes": 1, "binary": "llama-server.exe", "installed_at": "2026-11-18T08:28:45Z",
    });
    if let Some(choice) = choice {
        record["backend_choice"] = choice.into();
    }
    fs::write(folder.join("runvil-llama.json"), record.to_string()).unwrap();
    program
}

fn nothing(_: &str) -> Option<OsString> {
    None
}

fn automatic() -> Placement<'static> {
    Placement {
        gpu_layers: None,
        gpus: 0,
        tensor_split: false,
        n_cpu_moe: None,
        extra_args: &[],
        model_env: &[],
        env: &nothing,
    }
}

#[test]
fn s13_35_s13_19_s13_20_s12_1_only_the_own_automatic_vulkan_build_may_fall_back() {
    let scratch = Scratch::new("fallback-may");
    let vulkan = ["ggml-base.dll", "ggml-vulkan.dll", "ggml-cpu.dll"];
    let own = scratch.join("llama.cpp");
    let program = install(&own, &vulkan, Some("auto"));
    let source = Arc::new(Mutex::new(Some(Source::Own)));
    let fallback = Fallback::new(scratch.join("runtime"), own.clone(), Arc::clone(&source));
    assert!(fallback.may(&program, &automatic()));
    // By hand placement.
    let args = ["-ngl".to_owned(), "99".to_owned()];
    assert!(!fallback.may(
        &program,
        &Placement {
            extra_args: &args,
            ..automatic()
        }
    ));
    // A program from the setting, the variable or PATH, or none.
    for other in [
        Some(Source::ConfigFile),
        Some(Source::Env),
        Some(Source::Path),
        None,
    ] {
        *source.lock().unwrap() = other;
        assert!(!fallback.may(&program, &automatic()), "{other:?}");
    }
    *source.lock().unwrap() = Some(Source::Own);
    // A build chosen by hand; an old record without a choice is automatic.
    install(&own, &vulkan, Some("vulkan"));
    assert!(!fallback.may(&program, &automatic()));
    install(&own, &vulkan, None);
    assert!(fallback.may(&program, &automatic()));
    // Not a Vulkan build (S-12.1).
    let cpu = scratch.join("cpu");
    let cpu_program = install(&cpu, &["ggml-base.dll", "ggml-cpu.dll"], Some("auto"));
    let fallback = Fallback::new(scratch.join("runtime"), cpu, source);
    assert!(!fallback.may(&cpu_program, &automatic()));
}

#[test]
fn s13_38_the_replay_options() {
    let words = |text: &str| -> Vec<OsString> { text.split(' ').map(OsString::from).collect() };
    let card = words("-m m.gguf --port 9 --fit on --flash-attn on --metrics");
    assert_eq!(processor_options(false, card.clone()), card);
    assert_eq!(
        processor_options(true, card),
        words(
            "-m m.gguf --port 9 --flash-attn on --metrics --gpu-layers 0 --fit off --device none"
        )
    );
}

#[test]
fn s13_40_the_reasons_names() {
    assert_eq!(Reason::StartupCrash.name(), "vulkan_startup_crash");
    assert_eq!(Reason::StartupStall.name(), "vulkan_startup_stall");
    assert_eq!(Reason::NoDevice.name(), "vulkan_no_device");
}

#[test]
fn s13_37_a_card_start_ended_by_its_limits_says_so() {
    let generic = "model \"m\": llama-server was not ready after 9 s.".to_owned();
    assert_eq!(
        super::limit_message(false, "m", super::STARTUP_LIMIT, generic.clone()),
        generic
    );
    assert_eq!(
        super::limit_message(true, "m", super::NO_PROGRESS, generic.clone()),
        "model \"m\": llama-server did not finish starting on the auto-selected Vulkan build (no loading progress). If this keeps happening, switch llama.cpp to the processor-only build (from the Settings page, or runvil-gateway --install-llama-cpp --backend cpu) to run models without the Vulkan driver."
    );
    assert_eq!(
        super::limit_message(true, "m", super::STARTUP_LIMIT, generic),
        "model \"m\": llama-server did not finish starting on the auto-selected Vulkan build (startup time limit reached). If this keeps happening, switch llama.cpp to the processor-only build (from the Settings page, or runvil-gateway --install-llama-cpp --backend cpu) to run models without the Vulkan driver."
    );
}
