//! Getting the speech files: the speech runtime's builds
//! (`builds`) and which one this computer gets (`choice`); the runtime
//! zip, the voice-activity model and the speech models. Nothing goes into
//! the Hugging Face cache.
//!
//! - **The runtime** is unpacked into `<cache_dir>/whisper.cpp/b4938-<build>`.
//!   A folder with the mark of a whole unpack naming the build's pin, and
//!   the library at its root, is used without fetching anything. Otherwise
//!   the zip comes only from its build's own address, as a pinned link
//!   ([`gateway_hf::ensure_pinned`]) whose place is under
//!   `<cache_dir>/whisper.cpp`: resumed, retried, checked against its pin,
//!   and its `.part` file removed when a download fails the pin. It is
//!   unpacked into the folder, emptied first; the mark is written last, and
//!   the zip is then removed.
//! - **The voice-activity model** and **speech models named by a link** go
//!   into the models folder as pinned links. A Hugging Face link with no
//!   pin is checked against the SHA-256 Hugging Face publishes for it; any
//!   other link with no pin is refused.
//! - **A speech model on this computer** is used where it is, checked
//!   against its pin when it has one.

use crate::settings::SpeechModel;
use gateway_hf::{Hub, Pinned, check_pinned_path, ensure_pinned, is_link, list_repo};
use gateway_platform::{HardwareTools, NvidiaCard, NvidiaMigSlice, atomic_save, unpack};
use reqwest::Url;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// The voice-activity model.
pub(crate) const VOICE_ACTIVITY: &str =
    "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin";

/// The voice-activity model's SHA-256.
pub(crate) const VOICE_ACTIVITY_SHA256: &str =
    "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987";

/// The mark of a whole unpack, written last, holding the zip's pin.
const MARK: &str = ".runvil-unpacked";

/// Makes sure `build`'s runtime, unpacked from its zip checked against
/// `pin`, is in `whisper_dir`; the path of its library. A folder already
/// unpacked for `pin` is used without fetching anything; otherwise the zip
/// is fetched through `hub` (resumed when begun), checked, unpacked and
/// removed. `progress` and `cancelled` as [`ensure_pinned`] takes them.
pub(crate) async fn runtime(
    hub: &Hub,
    whisper_dir: &Path,
    (build, pin): (&Build, &str),
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let folder = whisper_dir.join(format!("{RELEASE}-{}", build.name));
    if let Some(library) = unpacked(&folder, build.library, pin) {
        return Ok(library);
    }
    let address = build.address();
    let pinned = Pinned::parse(&address, pin).map_err(|e| e.to_string())?;
    let zip = ensure_pinned(hub, whisper_dir, &pinned, progress, cancelled)
        .await
        .map_err(|e| e.to_string())?;
    unpack_checked(&zip, &folder, pin)?;
    unpacked(&folder, build.library, pin)
        .ok_or_else(|| format!("{} has no {}", zip_name(&zip), build.library))
}

/// The zip's file name, for messages.
fn zip_name(zip: &Path) -> String {
    zip.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Makes sure the voice-activity model, checked against `pin`, is in
/// `models_dir`; its path.
pub(crate) async fn voice_activity(
    hub: &Hub,
    models_dir: &Path,
    pin: &str,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let pinned = Pinned::parse(VOICE_ACTIVITY, pin).map_err(|e| e.to_string())?;
    ensure_pinned(hub, models_dir, &pinned, progress, cancelled)
        .await
        .map_err(|e| e.to_string())
}

/// The file of the speech model `model`: a link's in `models_dir`,
/// fetched through `hub` when needed, or a file on this computer where it
/// is.
pub(crate) async fn model(
    hub: &Hub,
    models_dir: &Path,
    model: &SpeechModel,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    if !is_link(&model.source) {
        let file = PathBuf::from(&model.source);
        match &model.sha256 {
            Some(pin) => check_pinned_path(&file, &model.source, pin, cancelled)
                .map_err(|e| e.to_string())?,
            None if file.is_file() => {}
            None => return Err(format!("source ({}): Path does not exist", model.source)),
        }
        return Ok(file);
    }
    let pin = match &model.sha256 {
        Some(pin) => pin.clone(),
        None => published(hub, model).await?,
    };
    let pinned = Pinned::parse(&model.source, &pin).map_err(|e| e.to_string())?;
    ensure_pinned(hub, models_dir, &pinned, progress, cancelled)
        .await
        .map_err(|e| e.to_string())
}

/// The SHA-256 Hugging Face publishes for the unpinned link of `model`;
/// a link elsewhere is refused.
async fn published(hub: &Hub, model: &SpeechModel) -> Result<String, String> {
    let (org, repo, path) = hub_file(&model.source).ok_or_else(|| {
        format!(
            "stt_model \"{}\": an https source needs a sha256 pin",
            model.name
        )
    })?;
    let name = format!("{org}/{repo}");
    let files = list_repo(hub, &org, &repo)
        .await
        .map_err(|error| error.with_advice(hub.advice()))?;
    files
        .into_iter()
        .find(|file| file.path == path)
        .and_then(|file| file.sha256)
        .ok_or_else(|| format!("Hugging Face publishes no sha256 for {path} in {name}"))
}

/// `org`, `repo` and the file's path of a link to a file of a Hugging Face
/// model on its main branch (`https://huggingface.co/<org>/<repo>/resolve/main/<path>`).
pub(crate) fn hub_file(link: &str) -> Option<(String, String, String)> {
    let url = Url::parse(link).ok()?;
    let plain = url.scheme() == "https"
        && url.host_str() == Some("huggingface.co")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if !plain {
        return None;
    }
    let parts: Vec<&str> = url.path_segments()?.collect();
    let [org, repo, "resolve", "main", rest @ ..] = parts.as_slice() else {
        return None;
    };
    if rest.is_empty() || rest.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(((*org).to_owned(), (*repo).to_owned(), rest.join("/")))
}

/// Unpacks `zip`, checked against `pin`, into `folder`, emptied first;
/// the mark naming `pin` is written last, then the zip and its place are
/// removed, so its bytes are not kept twice.
pub(crate) fn unpack_checked(zip: &Path, folder: &Path, pin: &str) -> Result<(), String> {
    unpack(zip, folder).map_err(|error| error.to_string())?;
    let mark = folder.join(MARK);
    atomic_save(&mark, pin.as_bytes())
        .map_err(|error| format!("saving {}: {error}", mark.display()))?;
    if let Err(error) = fs::remove_file(zip) {
        tracing::warn!("cannot remove {} ({error})", zip.display());
    }
    // Its own place, empty now; left alone if anything else is there.
    if let Some(place) = zip.parent() {
        let _ = fs::remove_dir(place);
    }
    Ok(())
}

/// The library `library` of the build unpacked in `folder`, when the
/// folder has the mark of a whole unpack for `pin` and the library at its
/// root, where every build's zip has it.
pub(crate) fn unpacked(folder: &Path, library: &str, pin: &str) -> Option<PathBuf> {
    let marked = fs::read_to_string(folder.join(MARK))
        .is_ok_and(|mark| mark.trim().eq_ignore_ascii_case(pin));
    let library = folder.join(library);
    let there = fs::symlink_metadata(&library).is_ok_and(|meta| meta.is_file());
    (marked && there).then_some(library)
}

/// The whisper.cpp release.
pub(crate) const RELEASE: &str = "b4938";

/// One build of the speech runtime.
#[derive(Debug)]
pub(in crate::speech) struct Build {
    /// `<build>` in its address, such as `windows-x86_64`.
    pub(in crate::speech) name: &'static str,
    /// The zip's SHA-256 pin.
    pub(in crate::speech) sha256: &'static str,
    /// The library file in the zip that the Gateway opens.
    pub(in crate::speech) library: &'static str,
}

impl Build {
    /// Where the zip is fetched from.
    pub(crate) fn address(&self) -> String {
        format!(
            "https://github.com/cppalliance/runvil-gateway/releases/download/whisper-lib-{RELEASE}/whisper-{RELEASE}-{}.zip",
            self.name
        )
    }
}

/// Windows x86-64, on the processor.
pub(crate) const WINDOWS: Build = Build {
    name: "windows-x86_64",
    sha256: "7d4b402495dd8ce1574abcdde3fb37823155571efc3f056caaf3c2b4220de42f",
    library: "whisper.dll",
};

/// Windows x86-64, on an NVIDIA card.
pub(crate) const WINDOWS_CUDA: Build = Build {
    name: "windows-x86_64-cuda",
    sha256: "b2683fe38fd28d80fdb42d123c3e03d480786095b4a0affa0542ae1ce88ac752",
    library: "whisper.dll",
};

/// macOS on Apple processors.
pub(crate) const MACOS_ARM: Build = Build {
    name: "macos-aarch64-metal",
    sha256: "3afe9e7b5754af9bb0231e6b817f2a3dc164e8d72f7e5dab11aaab529cd0e37f",
    library: "libwhisper.dylib",
};

/// macOS on Intel processors.
pub(crate) const MACOS_X86: Build = Build {
    name: "macos-x86_64",
    sha256: "7dc019031785d1d9d5da3e0235cfd4e161b9b28dee842ef743d9a11965af081a",
    library: "libwhisper.dylib",
};

/// Linux x86-64, on the processor.
pub(crate) const LINUX: Build = Build {
    name: "linux-x86_64",
    sha256: "1f29906b27587b5ed3412bdcaaa335cd2058e2291c496a73c03a8977e387d427",
    library: "libwhisper.so",
};

/// Linux x86-64, on an NVIDIA card.
pub(crate) const LINUX_CUDA: Build = Build {
    name: "linux-x86_64-cuda",
    sha256: "d08cfcdfc72ee373745b19a71da8fd67d32fa42ac8d63cfb4a28034937eafa97",
    library: "libwhisper.so",
};

/// Linux on ARM processors.
pub(crate) const LINUX_ARM: Build = Build {
    name: "linux-aarch64",
    sha256: "30033c694a77dc5a82a73a99f846461af38820efc558fd0e2c0665c43fbeee1f",
    library: "libwhisper.so",
};

use crate::settings::Backend;

/// The processor features every x86-64 build needs.
const FEATURES: [&str; 6] = ["SSE4.2", "AVX", "AVX2", "BMI2", "FMA", "F16C"];

/// The card kinds (compute capabilities) the Windows CUDA build runs on.
const WINDOWS_KINDS: [&str; 4] = ["8.6", "8.9", "12.0", "12.1"];

/// Where Linux's C++ runtime library usually is; the first one found
/// counts. Only this processor's multiarch folders come before the generic
/// ones, so a cross architecture runtime is never read.
#[cfg(target_arch = "x86_64")]
const CXX_RUNTIMES: [&str; 6] = [
    "/usr/lib/x86_64-linux-gnu/libstdc++.so.6",
    "/lib/x86_64-linux-gnu/libstdc++.so.6",
    "/usr/lib64/libstdc++.so.6",
    "/lib64/libstdc++.so.6",
    "/usr/lib/libstdc++.so.6",
    "/lib/libstdc++.so.6",
];

/// Where Linux's C++ runtime library usually is; the first one found
/// counts. Only this processor's multiarch folders come before the generic
/// ones, so a cross architecture runtime is never read.
#[cfg(target_arch = "aarch64")]
const CXX_RUNTIMES: [&str; 6] = [
    "/usr/lib/aarch64-linux-gnu/libstdc++.so.6",
    "/lib/aarch64-linux-gnu/libstdc++.so.6",
    "/usr/lib64/libstdc++.so.6",
    "/lib64/libstdc++.so.6",
    "/usr/lib/libstdc++.so.6",
    "/lib/libstdc++.so.6",
];

/// Where Linux's C++ runtime library usually is; the first one found
/// counts.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const CXX_RUNTIMES: [&str; 4] = [
    "/usr/lib64/libstdc++.so.6",
    "/lib64/libstdc++.so.6",
    "/usr/lib/libstdc++.so.6",
    "/lib/libstdc++.so.6",
];

/// The symbol version GCC 12's C++ runtime brought, which every newer one
/// keeps.
const GCC12_MARK: &[u8] = b"GLIBCXX_3.4.30";

/// What `auto` looks at on Windows x86-64 and Linux x86-64.
#[derive(Debug, Default)]
pub(crate) struct Look {
    /// The cards `nvidia-smi` lists, in its order.
    pub(crate) cards: Vec<NvidiaCard>,
    /// Each MIG slice's `MIG-` identifier with its card's `GPU-` identifier.
    pub(crate) slices: Vec<NvidiaMigSlice>,
    /// `CUDA_VISIBLE_DEVICES`, when set.
    pub(crate) visible: Option<String>,
    /// Linux: whether the system's C++ runtime comes from GCC 12 or newer.
    pub(crate) gcc12: bool,
}

/// The build this computer gets for `backend`, or why there is none it
/// can run. `nvidia-smi` is found through `tools`.
pub(crate) fn chosen(backend: Backend, tools: &HardwareTools) -> Result<&'static Build, String> {
    choose(
        std::env::consts::OS,
        std::env::consts::ARCH,
        backend,
        || look(tools),
        has_feature,
    )
}

/// The build for system `os` and processor `arch` (as Rust names them) and
/// `backend`; `look` is asked only for `auto` on Windows or Linux x86-64,
/// and `has` says whether the processor has a feature of [`FEATURES`].
pub(crate) fn choose(
    os: &str,
    arch: &str,
    backend: Backend,
    look: impl FnOnce() -> Look,
    has: impl Fn(&str) -> bool,
) -> Result<&'static Build, String> {
    let build = match (os, arch) {
        ("windows", "x86_64") => pick(true, backend, look),
        ("linux", "x86_64") => pick(false, backend, look),
        ("macos", "aarch64") => &MACOS_ARM,
        ("macos", "x86_64") => &MACOS_X86,
        ("linux", "aarch64") => &LINUX_ARM,
        _ => {
            return Err(format!(
                "There is no build of the speech runtime for this system ({os} {arch})."
            ));
        }
    };
    if arch == "x86_64" {
        let missing: Vec<&str> = FEATURES
            .into_iter()
            .filter(|feature| !has(feature))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "The speech runtime build {} needs processor features this computer does not have: {}.",
                build.name,
                missing.join(", ")
            ));
        }
    }
    Ok(build)
}

/// Windows's (`windows`) or Linux's x86-64 build for `backend`.
fn pick(windows: bool, backend: Backend, look: impl FnOnce() -> Look) -> &'static Build {
    let (cpu, cuda) = if windows {
        (&WINDOWS, &WINDOWS_CUDA)
    } else {
        (&LINUX, &LINUX_CUDA)
    };
    match backend {
        Backend::Cuda => cuda,
        Backend::Auto if cuda_suits(windows, &look()) => cuda,
        Backend::Cpu | Backend::Auto => cpu,
    }
}

/// Whether `auto` takes the CUDA build: a card is visible and every
/// visible card suits it.
fn cuda_suits(windows: bool, look: &Look) -> bool {
    let driver = if windows { 580 } else { 570 };
    let cards = visible(look);
    !cards.is_empty()
        && (windows || look.gcc12)
        && cards.iter().all(|card| {
            card.driver.is_some_and(|major| major >= driver)
                && (!windows || WINDOWS_KINDS.contains(&card.kind.as_str()))
        })
}

/// The cards `CUDA_VISIBLE_DEVICES` leaves visible: all when it is not
/// set; else each card an entry names by number, by its `GPU-` identifier
/// or a start of it that only that card has, or by one of its `MIG-`
/// slices. As CUDA itself reads the list, the first entry that names no
/// card ends it, so an empty value, `-1` or a value naming no listed card
/// hides every card.
fn visible(look: &Look) -> Vec<&NvidiaCard> {
    let Some(value) = &look.visible else {
        return look.cards.iter().collect();
    };
    value
        .split(',')
        .map_while(|entry| {
            if !entry.is_empty() && entry.bytes().all(|b| b.is_ascii_digit()) {
                entry
                    .parse()
                    .ok()
                    .and_then(|number: usize| look.cards.get(number))
            } else if entry.starts_with("GPU-") {
                let mut named = look
                    .cards
                    .iter()
                    .filter(|card| card.uuid.starts_with(entry));
                named.next().filter(|_| named.next().is_none())
            } else if entry.starts_with("MIG-") {
                let slice = look.slices.iter().find(|s| s.slice_uuid == entry)?;
                look.cards.iter().find(|card| card.uuid == slice.card_uuid)
            } else {
                None
            }
        })
        .collect()
}

/// This computer's cards, `CUDA_VISIBLE_DEVICES` and C++ runtime. Each
/// question to `nvidia-smi` is allowed S-12.2's 10 seconds; the MIG slices
/// are asked for only when `CUDA_VISIBLE_DEVICES` names one.
fn look(tools: &HardwareTools) -> Look {
    let visible =
        std::env::var_os("CUDA_VISIBLE_DEVICES").map(|value| value.to_string_lossy().into_owned());
    let cards = tools.probe_nvidia_cards();
    let slices = if visible
        .as_deref()
        .is_some_and(|value| value.contains("MIG-"))
    {
        tools.probe_nvidia_mig_slices()
    } else {
        Vec::new()
    };
    let gcc12 = cfg!(target_os = "linux") && gcc12_in(&CXX_RUNTIMES);
    Look {
        cards,
        slices,
        visible,
        gcc12,
    }
}

/// Whether the first readable C++ runtime among `paths` comes from GCC 12
/// or newer.
fn gcc12_in<P: AsRef<Path>>(paths: &[P]) -> bool {
    paths
        .iter()
        .find_map(|path| std::fs::read(path.as_ref()).ok())
        .is_some_and(|bytes| gcc12_runtime(&bytes))
}

/// Whether a C++ runtime library's `bytes` come from GCC 12 or newer.
fn gcc12_runtime(bytes: &[u8]) -> bool {
    bytes
        .windows(GCC12_MARK.len())
        .any(|part| part == GCC12_MARK)
}

/// Whether this processor has `feature`, one of [`FEATURES`].
fn has_feature(feature: &str) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        match feature {
            "SSE4.2" => std::arch::is_x86_feature_detected!("sse4.2"),
            "AVX" => std::arch::is_x86_feature_detected!("avx"),
            "AVX2" => std::arch::is_x86_feature_detected!("avx2"),
            "BMI2" => std::arch::is_x86_feature_detected!("bmi2"),
            "FMA" => std::arch::is_x86_feature_detected!("fma"),
            "F16C" => std::arch::is_x86_feature_detected!("f16c"),
            _ => false,
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = feature;
        false
    }
}

#[cfg(test)]
#[path = "files-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "files-builds-tests.rs"]
mod builds_tests;

#[cfg(test)]
#[path = "files-choice-tests.rs"]
mod choice_tests;
