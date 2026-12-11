use super::Decided;
use super::decide;
use super::find::Choice;
use super::find::Platform;
use super::find::Record;
use super::github::Asset;
use super::github::Release;
use super::pick;
use super::unavailable_text;
use crate::system::hardware::Hardware;
const WINDOWS: Platform = Platform {
    os: "windows",
    arch: "x86_64",
};

fn intel() -> Hardware {
    Hardware {
        intel: true,
        ..Hardware::default()
    }
}

/// A record of a `backend` build with `choice` remembered.
fn record(backend: &str, choice: Option<&str>, unavailable: bool) -> Record {
    Record {
        tag: "b1".to_owned(),
        backend: backend.to_owned(),
        asset: "a.zip".to_owned(),
        sha256: "0".repeat(64),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-21T00:00:00Z".to_owned(),
        backend_choice: choice.map(str::to_owned),
        backend_choice_unavailable: unavailable,
        runtime_asset: None,
        runtime_sha256: None,
    }
}

const fn named(backend: &'static str) -> Choice {
    Choice {
        backend,
        automatic: false,
    }
}

const fn automatic(backend: &'static str) -> Choice {
    Choice {
        backend,
        automatic: true,
    }
}

fn decided(choice: Choice, fallback: Option<Choice>, backend_choice: &str) -> Decided {
    Decided {
        choice,
        fallback,
        backend_choice: backend_choice.to_owned(),
        unavailable: None,
    }
}

#[test]
fn s13_19_a_backend_asked_for_or_auto_is_installed_and_recorded() {
    let cuda = record("cuda", Some("cuda"), false);
    assert_eq!(
        decide(Some("cpu"), Some(&cuda), &intel(), WINDOWS),
        Ok(decided(named("cpu"), None, "cpu"))
    );
    assert_eq!(
        decide(Some("auto"), Some(&cuda), &intel(), WINDOWS),
        Ok(decided(automatic("vulkan"), None, "auto"))
    );
    // A backend asked for that this computer cannot use is refused.
    assert_eq!(
        decide(Some("cuda"), None, &intel(), WINDOWS),
        Err("a CUDA build needs an NVIDIA card that nvidia-smi can see".to_owned())
    );
}

#[test]
fn s13_19_nothing_asked_uses_the_remembered_choice_unless_auto() {
    assert_eq!(
        decide(None, None, &intel(), WINDOWS),
        Ok(decided(automatic("vulkan"), None, "auto"))
    );
    let auto = record("vulkan", Some("auto"), false);
    assert_eq!(
        decide(None, Some(&auto), &Hardware::default(), WINDOWS),
        Ok(decided(automatic("cpu"), None, "auto"))
    );
    let cpu = record("cpu", Some("cpu"), false);
    assert_eq!(
        decide(None, Some(&cpu), &intel(), WINDOWS),
        Ok(decided(named("cpu"), Some(automatic("vulkan")), "cpu"))
    );
    // A choice marked unavailable is tried again.
    let again = record("cpu", Some("vulkan"), true);
    assert_eq!(
        decide(None, Some(&again), &Hardware::default(), WINDOWS),
        Ok(decided(named("vulkan"), Some(automatic("cpu")), "vulkan"))
    );
}

#[test]
fn s13_20_an_old_record_without_a_choice_counts_as_its_backend() {
    let old = record("cpu", None, false);
    assert_eq!(
        decide(None, Some(&old), &intel(), WINDOWS),
        Ok(decided(named("cpu"), Some(automatic("vulkan")), "cpu"))
    );
}

#[test]
fn s13_19_remembered_choice_this_computer_cannot_use_installs_the_automatic_one() {
    let cuda = record("cuda", Some("cuda"), false);
    assert_eq!(
        decide(None, Some(&cuda), &intel(), WINDOWS),
        Ok(Decided {
            choice: automatic("vulkan"),
            fallback: None,
            backend_choice: "cuda".to_owned(),
            unavailable: Some(
                "a CUDA build needs an NVIDIA card that nvidia-smi can see".to_owned()
            ),
        })
    );
    assert_eq!(
        unavailable_text("cuda"),
        "the cuda backend chosen earlier isn't available here; installing the automatic choice"
    );
}

#[test]
fn s13_19_unsupported_remembered_choice_is_refused() {
    let odd = record("vulkan", Some("cuda-blackwell"), false);
    assert_eq!(
        decide(None, Some(&odd), &intel(), WINDOWS),
        Err("this install records an unsupported llama.cpp backend choice (\"cuda-blackwell\"); install with --backend to replace it".to_owned())
    );
    // Asking for a backend replaces it.
    assert_eq!(
        decide(Some("cpu"), Some(&odd), &intel(), WINDOWS),
        Ok(decided(named("cpu"), None, "cpu"))
    );
}

fn release(names: &[&str]) -> Release {
    Release {
        tag_name: "b2".to_owned(),
        draft: false,
        published_at: None,
        assets: names
            .iter()
            .map(|name| Asset {
                name: (*name).to_owned(),
                size: 1,
                digest: None,
                browser_download_url: format!("https://example.invalid/{name}"),
            })
            .collect(),
    }
}

#[test]
fn s13_19_remembered_choice_the_release_lacks_installs_the_automatic_one() {
    let only_cpu = release(&["llama-b2-bin-win-cpu-x64.zip"]);
    let remembered = decided(named("vulkan"), Some(automatic("vulkan")), "vulkan");
    let (picked, unavailable) = pick(&only_cpu, &remembered, &intel(), WINDOWS).unwrap();
    assert_eq!(picked.backend, "cpu");
    assert!(unavailable);
    // Without a fallback (a backend asked for) the release's lack is the
    // install's error.
    let asked = decided(named("vulkan"), None, "vulkan");
    assert_eq!(
        pick(&only_cpu, &asked, &intel(), WINDOWS).unwrap_err(),
        "no vulkan build of llama.cpp is published for this computer (windows x86_64) in release b2"
    );
    // A remembered choice the release has is installed as it is.
    let both = release(&[
        "llama-b2-bin-win-cpu-x64.zip",
        "llama-b2-bin-win-vulkan-x64.zip",
    ]);
    let (picked, unavailable) = pick(&both, &remembered, &intel(), WINDOWS).unwrap();
    assert_eq!(picked.backend, "vulkan");
    assert!(!unavailable);
    // Known unavailable from the start stays marked.
    let mut known = decided(automatic("vulkan"), None, "cuda");
    known.unavailable = Some("no card".to_owned());
    let (picked, unavailable) = pick(&both, &known, &intel(), WINDOWS).unwrap();
    assert_eq!(picked.backend, "vulkan");
    assert!(unavailable);
}
