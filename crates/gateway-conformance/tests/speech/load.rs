//! The speech load from outside (S-23.4, S-23.5, S-23.6, C-2.3, S-9.3,
//! C-5.1, C-5.2): the Gateway answers first and loads speech second, gets
//! each speech file once, checked, and uses it again at the next start,
//! asks for the build the computer suits, and loads nothing on a profile
//! switch.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use gateway_conformance::discovery::{LIVE_TIMEOUT, wait_until_live};
use gateway_conformance::http::{post, request};
use gateway_fakes::hf::{FileOptions, HfConfig};
use serde_json::{Value, json};

use super::kit::{
    ACCURATE_FILE, FAST_FILE, Plan, VAD_FILE, command, cpu_build, finish, gets_ending, launch,
    model_place, read, runvil, stop_for_restart, unpacked, wait_for_get, wait_for_ready,
    wait_for_status, zip_key, zip_name, zip_place,
};

/// The `endpoints` list with the live-transcription row's `ready` and
/// `provisioning`; the other rows idle.
fn endpoints(ready: bool, provisioning: bool) -> Value {
    json!([
        {"path": "/v1/chat/completions", "name": "Chat completions", "ready": false, "provisioning": false},
        {"path": "/v1/embeddings", "name": "Embeddings", "ready": false, "provisioning": false},
        {"path": "/v1/rerank", "name": "Rerank", "ready": false, "provisioning": false},
        {"path": "/v1/realtime", "name": "Live transcription", "ready": ready, "provisioning": provisioning},
    ])
}

/// Runs `future` on a runtime of its own.
fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn c2_3_s23_5_s23_6_s9_3_c5_1_c5_2_speech_loads_after_publication() {
    let gate = "release-the-runtime";
    let plan = Plan {
        hf: holding(&zip_key(cpu_build()), gate),
        ..Plan::default()
    };
    let kit = super::kit::kit("c2_3_speech_loads_after_publication", &plan, "speech");
    // Live within Workshop's limit while the speech files are held back:
    // publication waits for nothing of speech (C-2.3). A tighter time
    // (the test idea's 2 s) failed under the other tests' load, as the
    // process start alone can take longer.
    let mut gateway = command(&kit).spawn().unwrap();
    let found = wait_until_live(&kit.home, &mut gateway, LIVE_TIMEOUT).unwrap();
    // During: the runtime's download is held back.
    wait_for_get(&kit.home, &zip_name(cpu_build()));
    let status = read(&found, "/admin/status");
    assert_eq!(
        status["speech"],
        json!({"configured": true, "ready": false, "gpu": false})
    );
    assert_eq!(status["endpoints"], endpoints(false, true));
    assert_eq!(status["progress"]["busy"], true, "{status}");
    assert_eq!(status["models"], json!([]));
    assert_eq!(read(&found, "/v1/models")["data"], json!([]));
    let route = "/v1/realtime?intent=transcription";
    assert_eq!(
        request(found.port, "GET", route, &[&found.bearer()])
            .unwrap()
            .status,
        503
    );
    // After.
    fs::write(super::kit::hf_root(&kit.home).join(gate), b"").unwrap();
    let status = wait_for_ready(&found);
    assert_eq!(
        status["speech"],
        json!({"configured": true, "ready": true, "gpu": false})
    );
    assert_eq!(status["endpoints"], endpoints(true, false));
    assert_eq!(status["models"], json!(["fast-ears", "slow-ears"]));
    assert_eq!(
        read(&found, "/v1/models")["data"],
        json!([
            {"id": "fast-ears", "object": "model", "kind": "transcription"},
            {"id": "slow-ears", "object": "model", "kind": "transcription"},
        ])
    );
    let status = wait_for_status(&found, "idle", |status| status["progress"]["busy"] == false);
    assert_eq!(status["progress"], json!({"busy": false, "text": ""}));
    // The Harness client skips the speech entries and keeps the list (C-5.2).
    let root = format!("http://127.0.0.1:{}/v1", found.port);
    let catalog = block_on(harness_gateway_client::fetch_model_catalog(
        &root,
        &found.api_key,
    ));
    assert!(catalog.unwrap().models().is_empty());
    finish(kit, gateway);
}

#[test]
fn s23_4_each_file_is_fetched_once_checked_and_used_again_at_the_next_start() {
    let kit = super::kit::kit("s23_4_each_file_once", &Plan::default(), "speech");
    let home = &kit.home;
    let build = cpu_build();
    let (gateway, found) = launch(&kit);
    wait_for_ready(&found);
    let ends = [
        zip_name(build),
        VAD_FILE.to_owned(),
        FAST_FILE.to_owned(),
        ACCURATE_FILE.to_owned(),
    ];
    for end in &ends {
        assert_eq!(gets_ending(home, end).len(), 1, "{end}");
    }
    // The runtime is unpacked and its zip not kept; the models are in the
    // models folder; nothing went into the Hugging Face cache.
    let zip = zip_place(home, build);
    assert!(!zip.exists());
    assert!(!PathBuf::from(format!("{}.part", zip.display())).exists());
    let folder = unpacked(home, build);
    let library = folder.join(library_name());
    assert_eq!(fs::read(&library).unwrap(), b"stand-in library");
    assert_eq!(
        fs::read(model_place(home, FAST_FILE)).unwrap(),
        super::kit::script(&["ask", "not"])
    );
    assert!(!home.home().join(".cache").join("huggingface").exists());
    // The next start downloads nothing.
    stop_for_restart(&kit, gateway);
    let (mut gateway, found) = launch(&kit);
    wait_for_ready(&found);
    for end in &ends {
        assert_eq!(gets_ending(home, end).len(), 1, "{end} again");
    }
    // Without its library, or without its mark, the build is fetched,
    // checked and unpacked again.
    for damage in [library.clone(), folder.join(".runvil-unpacked")] {
        fs::remove_file(&damage).unwrap();
        let before = gets_ending(home, &zip_name(build)).len();
        stop_for_restart(&kit, gateway);
        let (next, found) = launch(&kit);
        gateway = next;
        wait_for_ready(&found);
        assert_eq!(gets_ending(home, &zip_name(build)).len(), before + 1);
        assert_eq!(fs::read(&library).unwrap(), b"stand-in library");
        assert!(!zip.exists());
    }
    assert!(runvil(home).join("whisper.cpp").is_dir());
    finish(kit, gateway);
}

/// The library file each build's zip holds at its root (S-23.4).
fn library_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "whisper.dll",
        "macos" => "libwhisper.dylib",
        _ => "libwhisper.so",
    }
}

/// Whether this Linux host's C++ runtime comes from GCC 12 or newer, as
/// Linux `auto` checks before taking the CUDA build (S-23.4).
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
fn linux_gcc12_runtime() -> bool {
    use std::path::Path;

    const MARK: &[u8] = b"GLIBCXX_3.4.30";
    #[cfg(target_arch = "x86_64")]
    const PATHS: [&str; 6] = [
        "/usr/lib/x86_64-linux-gnu/libstdc++.so.6",
        "/lib/x86_64-linux-gnu/libstdc++.so.6",
        "/usr/lib64/libstdc++.so.6",
        "/lib64/libstdc++.so.6",
        "/usr/lib/libstdc++.so.6",
        "/lib/libstdc++.so.6",
    ];
    #[cfg(target_arch = "aarch64")]
    const PATHS: [&str; 6] = [
        "/usr/lib/aarch64-linux-gnu/libstdc++.so.6",
        "/lib/aarch64-linux-gnu/libstdc++.so.6",
        "/usr/lib64/libstdc++.so.6",
        "/lib64/libstdc++.so.6",
        "/usr/lib/libstdc++.so.6",
        "/lib/libstdc++.so.6",
    ];
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const PATHS: [&str; 4] = [
        "/usr/lib64/libstdc++.so.6",
        "/lib64/libstdc++.so.6",
        "/usr/lib/libstdc++.so.6",
        "/lib/libstdc++.so.6",
    ];
    PATHS
        .iter()
        .map(Path::new)
        .find_map(|path| fs::read(path).ok())
        .is_some_and(|bytes| bytes.windows(MARK.len()).any(|part| part == MARK))
}

/// `auto` with a card that suits the CUDA build, and `cpu` with the same
/// card (S-23.4, D-121). On Linux an old host C++ runtime makes `auto`
/// choose the CPU build.
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
#[test]
fn s23_4_auto_asks_for_the_cuda_zip_when_the_card_suits_and_cpu_does_not() {
    use gateway_conformance::fake_exe;
    use gateway_fakes::gpu_tool::{self, Answer, ToolConfig};

    let (cpu, cuda) = if cfg!(windows) {
        ("windows-x86_64", "windows-x86_64-cuda")
    } else {
        ("linux-x86_64", "linux-x86_64-cuda")
    };
    let cases = if cfg!(windows) || linux_gcc12_runtime() {
        [("auto", cuda, true), ("cpu", cpu, false)]
    } else {
        [("auto", cpu, false), ("cpu", cpu, false)]
    };
    for (backend, build, gpu) in cases {
        let plan = Plan {
            stt: format!("whisper_backend = \"{backend}\""),
            ..Plan::default()
        };
        let kit = super::kit::kit(&format!("s23_4_build_for_{backend}"), &plan, "speech");
        let tools = kit.home.root().join("tools");
        fs::create_dir_all(&tools).unwrap();
        let config = ToolConfig {
            answers: vec![Answer::for_args(
                &[
                    "--query-gpu=uuid,driver_version,compute_cap",
                    "--format=csv,noheader",
                ],
                "GPU-12345678-aaaa-bbbb-cccc-1234567890ab, 581.15, 8.6\n",
            )],
        };
        let tool = gpu_tool::install(
            &fake_exe("fake-gpu-tool").unwrap(),
            &tools,
            "nvidia-smi",
            &config,
        )
        .unwrap();
        let command = command(&kit).env("RUNVIL_NVIDIA_SMI", &tool);
        let (gateway, found) =
            gateway_conformance::discovery::start_live(&kit.home, command).unwrap();
        let status = wait_for_ready(&found);
        assert_eq!(status["speech"]["gpu"], gpu, "{backend}");
        assert_eq!(
            gets_ending(&kit.home, &zip_name(build)).len(),
            1,
            "{backend}"
        );
        assert!(unpacked(&kit.home, build).is_dir(), "{backend}");
        finish(kit, gateway);
    }
}

#[test]
fn s23_3_s9_3_a_profile_with_only_an_interim_model_loads_and_lists_it() {
    let plan = Plan {
        models: Some(super::kit::pinned(
            "fast-ears",
            "interim",
            FAST_FILE,
            &super::kit::script(&["ask", "not"]),
        )),
        ..Plan::default()
    };
    let kit = super::kit::kit("s23_3_interim_only", &plan, "speech");
    let (gateway, found) = launch(&kit);
    wait_for_ready(&found);
    assert_eq!(
        read(&found, "/v1/models")["data"],
        json!([{"id": "fast-ears", "object": "model", "kind": "transcription"}])
    );
    assert!(gets_ending(&kit.home, ACCURATE_FILE).is_empty());
    finish(kit, gateway);
}

#[test]
fn s23_5_c7_3_switching_to_a_speech_profile_loads_nothing() {
    let kit = super::kit::kit("s23_5_switching_loads_nothing", &Plan::default(), "quiet");
    let (gateway, found) = launch(&kit);
    let answer = post(
        found.port,
        "/admin/switch-profile",
        &[&found.bearer()],
        "{\"name\": \"speech\"}",
    )
    .unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    std::thread::sleep(Duration::from_secs(1));
    let status = read(&found, "/admin/status");
    assert_eq!(
        status["speech"],
        json!({"configured": false, "ready": false, "gpu": false})
    );
    assert_eq!(status["endpoints"], endpoints(false, false));
    let asked = gateway_fakes::record::requests(&super::kit::hf_root(&kit.home)).unwrap();
    assert!(asked.is_empty(), "{asked:?}");
    finish(kit, gateway);
}

/// The fake's settings with `file`'s `GET`s held until `gate` exists.
pub(super) fn holding(key: &str, gate: &str) -> HfConfig {
    let mut config = HfConfig::default();
    config.files.insert(
        key.to_owned(),
        FileOptions {
            wait_for: Some(gate.to_owned()),
            ..FileOptions::default()
        },
    );
    config
}
