use super::OWNER_FILE;
use super::PREFIX;
use super::make;
#[cfg(windows)]
use super::remove_folder;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
#[cfg(windows)]
use std::time::Duration;
/// An install folder holding `names` (empty files) and `llama-server.exe`;
/// its program.
fn install(dir: &Path, names: &[&str]) -> std::path::PathBuf {
    fs::create_dir_all(dir).unwrap();
    for name in names {
        fs::write(dir.join(name), b"").unwrap();
    }
    let program = dir.join("llama-server.exe");
    fs::write(&program, b"program").unwrap();
    program
}

fn sorted(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn s13_38_copy_leaves_out_graphics_libraries_and_adds_owner_file() {
    let scratch = Scratch::new("fallback-copy");
    let source = scratch.join("llama.cpp");
    let program = install(
        &source,
        &[
            "ggml-base.dll",
            "ggml-cpu-haswell.dll",
            "GGML-Vulkan.dll",
            "ggml-cuda.dll",
            "ggml-hip.dll",
            "ggml-sycl.dll",
            "ggml-opencl.dll",
            "ggml-musa.dll",
            "ggml-cann.dll",
            "ggml-virtgpu.dll",
            "libggml-metal.dylib",
            "libggml-vulkan.so",
            "libggml-cpu.so.1",
            "llama.dll",
            "ggml-rpc.dll",
            "runvil-llama.json",
            "fake-llama-server.json",
            "notes.txt",
        ],
    );
    fs::create_dir(source.join("sub")).unwrap();
    fs::write(source.join("sub").join("ggml-cpu.dll"), b"").unwrap();
    let runtime = scratch.join("runtime");
    let copy = make(&runtime, &program).unwrap();
    let folder = copy.program().parent().unwrap().to_path_buf();
    assert_eq!(folder.parent().unwrap(), runtime);
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    let hex = name.strip_prefix(PREFIX).unwrap();
    assert_eq!(hex.len(), 16, "{name}");
    assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
    assert_eq!(
        sorted(&folder),
        [
            "ggml-base.dll",
            "ggml-cpu-haswell.dll",
            "ggml-rpc.dll",
            "libggml-cpu.so.1",
            "llama-server.exe",
            "llama.dll",
            OWNER_FILE,
        ]
    );
    assert_eq!(
        fs::read_to_string(folder.join(OWNER_FILE)).unwrap(),
        std::process::id().to_string()
    );
    assert_eq!(fs::read(copy.program()).unwrap(), b"program");
    // A retry makes a new copy, never reusing one (S-13.38).
    let again = make(&runtime, &program).unwrap();
    assert_ne!(again.program(), copy.program());
    // Removing it leaves the install as it was; a second removal does
    // nothing.
    copy.remove();
    assert!(!folder.exists());
    copy.remove();
    drop(again);
    assert_eq!(sorted(&runtime), Vec::<String>::new());
    assert_eq!(fs::read(&program).unwrap(), b"program");
    assert_eq!(sorted(&source).len(), 20);
}

#[test]
fn s13_38_no_cpu_library_no_replay() {
    let scratch = Scratch::new("fallback-no-cpu");
    let program = install(
        &scratch.join("llama.cpp"),
        &["ggml-base.dll", "ggml-vulkan.dll", "llama.dll"],
    );
    let runtime = scratch.join("runtime");
    let refused = make(&runtime, &program).unwrap_err();
    assert!(refused.contains("no processor library"), "{refused}");
    assert_eq!(sorted(&runtime), Vec::<String>::new());
}

#[test]
#[cfg(windows)]
fn s13_38_s1_16_the_owner_file_goes_last() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new("fallback-owner-last");
    let program = install(&scratch.join("llama.cpp"), &["ggml-cpu.dll"]);
    let copy = make(&scratch.join("runtime"), &program).unwrap();
    let folder = copy.program().parent().unwrap().to_path_buf();
    // A file Windows still holds: the removal fails and keeps the owner.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(folder.join("ggml-cpu.dll"))
        .unwrap();
    assert!(remove_folder(&folder, Duration::ZERO).is_err());
    assert!(folder.join(OWNER_FILE).exists());
    drop(held);
    remove_folder(&folder, Duration::from_secs(3)).unwrap();
    assert!(!folder.exists());
}

/// A junction at `link` to `target` (no special rights needed).
#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(made.success());
}

#[test]
#[cfg(windows)]
fn s13_38_s1_16_a_folder_that_is_a_junction_loses_only_the_link() {
    let scratch = Scratch::new("fallback-junction");
    let target = scratch.join("elsewhere");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("precious.txt"), b"keep me").unwrap();
    fs::write(target.join(OWNER_FILE), b"41").unwrap();
    fs::create_dir(scratch.join("runtime")).unwrap();
    let link = scratch.join("runtime").join("llama-cpu-0123456789abcdef");
    junction(&link, &target);
    remove_folder(&link, Duration::ZERO).unwrap();
    assert!(fs::symlink_metadata(&link).is_err(), "the link stays");
    assert_eq!(fs::read(target.join("precious.txt")).unwrap(), b"keep me");
    assert!(target.join(OWNER_FILE).exists());
}
