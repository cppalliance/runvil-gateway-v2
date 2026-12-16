use super::Build;
/// One row of S-23.4's build list: the build, its pin and its library.
fn row(build: &Build, name: &str, sha256: &str, library: &str) {
    assert_eq!(build.name, name);
    assert_eq!(build.sha256, sha256, "{name}");
    assert_eq!(build.library, library, "{name}");
    assert_eq!(
        build.address(),
        format!(
            "https://github.com/cppalliance/runvil-gateway/releases/download/whisper-lib-b4938/whisper-b4938-{name}.zip"
        )
    );
}

#[test]
fn s23_4_build_windows_x86_64() {
    row(
        &super::WINDOWS,
        "windows-x86_64",
        "7d4b402495dd8ce1574abcdde3fb37823155571efc3f056caaf3c2b4220de42f",
        "whisper.dll",
    );
}

#[test]
fn s23_4_build_windows_x86_64_cuda() {
    row(
        &super::WINDOWS_CUDA,
        "windows-x86_64-cuda",
        "b2683fe38fd28d80fdb42d123c3e03d480786095b4a0affa0542ae1ce88ac752",
        "whisper.dll",
    );
}

#[test]
fn s23_4_build_macos_aarch64_metal() {
    row(
        &super::MACOS_ARM,
        "macos-aarch64-metal",
        "3afe9e7b5754af9bb0231e6b817f2a3dc164e8d72f7e5dab11aaab529cd0e37f",
        "libwhisper.dylib",
    );
}

#[test]
fn s23_4_build_macos_x86_64() {
    row(
        &super::MACOS_X86,
        "macos-x86_64",
        "7dc019031785d1d9d5da3e0235cfd4e161b9b28dee842ef743d9a11965af081a",
        "libwhisper.dylib",
    );
}

#[test]
fn s23_4_build_linux_x86_64() {
    row(
        &super::LINUX,
        "linux-x86_64",
        "1f29906b27587b5ed3412bdcaaa335cd2058e2291c496a73c03a8977e387d427",
        "libwhisper.so",
    );
}

#[test]
fn s23_4_build_linux_x86_64_cuda() {
    row(
        &super::LINUX_CUDA,
        "linux-x86_64-cuda",
        "d08cfcdfc72ee373745b19a71da8fd67d32fa42ac8d63cfb4a28034937eafa97",
        "libwhisper.so",
    );
}

#[test]
fn s23_4_build_linux_aarch64() {
    row(
        &super::LINUX_ARM,
        "linux-aarch64",
        "30033c694a77dc5a82a73a99f846461af38820efc558fd0e2c0665c43fbeee1f",
        "libwhisper.so",
    );
}
