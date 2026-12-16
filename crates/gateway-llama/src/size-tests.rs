use super::COMMAND_OPTION;
use super::LIMIT;
use super::check_size as check;
use super::download_bytes;
use super::too_large;
use crate::error::LlamaError;
use crate::find::{Backend, Picked};
use gateway_platform::GitHubAsset as Asset;

fn asset(name: &str, size: u64) -> Asset {
    Asset {
        name: name.to_owned(),
        size,
        digest: None,
        browser_download_url: format!("https://example.invalid/{name}"),
    }
}

#[test]
fn s13_10_limit_counts_build_and_libraries() {
    let build = asset("llama-b1-bin-win-cuda-12.4-x64.zip", 600_000_000);
    let runtime = asset("cudart-llama-bin-win-cuda-12.4-x64.zip", 500_000_000);
    let cuda = Picked {
        backend: Backend::Cuda,
        build: &build,
        runtime: Some(&runtime),
        step_down: None,
    };
    assert_eq!(download_bytes(&cuda), 1_100_000_000);
    assert!(matches!(
        check(&cuda, false, COMMAND_OPTION),
        Err(LlamaError::LargeDownloadUnconfirmed { message })
            if message == too_large("cuda", 1_100_000_000, COMMAND_OPTION)
    ));
    assert!(check(&cuda, true, COMMAND_OPTION).is_ok());
    let at_limit = asset("llama-b1-bin-win-cpu-x64.zip", LIMIT);
    let over = asset("llama-b1-bin-win-cpu-x64.zip", LIMIT + 1);
    let picked = |build| Picked {
        backend: Backend::Cpu,
        build,
        runtime: None,
        step_down: None,
    };
    assert!(check(&picked(&at_limit), false, COMMAND_OPTION).is_ok());
    assert!(matches!(
        check(&picked(&over), false, COMMAND_OPTION),
        Err(LlamaError::LargeDownloadUnconfirmed { message })
            if message == too_large("cpu", LIMIT + 1, COMMAND_OPTION)
    ));
    assert!(check(&picked(&over), true, COMMAND_OPTION).is_ok());
    let huge = asset("huge.zip", u64::MAX);
    let both = Picked {
        backend: Backend::Cuda,
        build: &huge,
        runtime: Some(&huge),
        step_down: None,
    };
    assert_eq!(download_bytes(&both), u64::MAX);
}

#[test]
fn s13_10_message_text() {
    assert_eq!(
        too_large("cuda", 1_100_000_000, "confirm_large"),
        "the cuda build is 1.1 GB, over the 1 GB limit; ask again with confirm_large to download it"
    );
    assert_eq!(
        too_large("vulkan", 2_460_000_000, "confirm_large"),
        "the vulkan build is 2.5 GB, over the 1 GB limit; ask again with confirm_large to download it"
    );
    assert_eq!(
        too_large("cuda", 1_100_000_000, COMMAND_OPTION),
        "the cuda build is 1.1 GB, over the 1 GB limit; ask again with --confirm-large to download it"
    );
}
