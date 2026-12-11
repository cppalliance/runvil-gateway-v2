use super::hub_file;
use super::model;
use super::unpack_checked;
use super::unpacked;
use crate::download::hub::Hub;
use crate::llama::scratch::Scratch;
use crate::settings::Role;
use crate::settings::SpeechModel;
use std::fs;
use std::io::Write as _;
use std::path::Path;
/// Writes a zip at `path` holding `entries` (name, bytes).
fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn speech_model(source: &str, sha256: Option<&str>) -> SpeechModel {
    SpeechModel {
        name: "ears".to_owned(),
        role: Role::Interim,
        source: source.to_owned(),
        sha256: sha256.map(str::to_owned),
    }
}

/// A Hugging Face address nothing answers on; the tests never reach it.
fn hub() -> Hub {
    Hub::new("http://127.0.0.1:9", None).unwrap()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[test]
fn s23_4_an_unpinned_hugging_face_link_names_its_repo_and_file() {
    assert_eq!(
        hub_file("https://huggingface.co/org/repo/resolve/main/sub/ggml-base.en.bin"),
        Some((
            "org".to_owned(),
            "repo".to_owned(),
            "sub/ggml-base.en.bin".to_owned()
        ))
    );
    assert_eq!(
        hub_file("HTTPS://HuggingFace.co/org/repo/resolve/main/f.bin"),
        Some(("org".to_owned(), "repo".to_owned(), "f.bin".to_owned()))
    );
    for other in [
        "https://files.example/org/repo/resolve/main/f.bin",
        "https://huggingface.co.example/org/repo/resolve/main/f.bin",
        "https://huggingface.co/org/repo/resolve/v1.0/f.bin",
        "https://huggingface.co/org/repo/blob/main/f.bin",
        "https://huggingface.co/org/repo/resolve/main/",
        "https://user@huggingface.co/org/repo/resolve/main/f.bin",
    ] {
        assert_eq!(hub_file(other), None, "{other}");
    }
}

#[tokio::test]
async fn s23_4_an_unpinned_link_elsewhere_is_refused_naming_the_model() {
    let dir = Scratch::new("speech_unpinned_elsewhere");
    let unpinned = speech_model("https://files.example/ears.bin", None);
    let refused = model(&hub(), dir.path(), &unpinned, &mut |_, _| {}, &|| false).await;
    assert_eq!(
        refused.unwrap_err(),
        "stt_model \"ears\": an https source needs a sha256 pin"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn s23_4_a_file_on_this_computer_is_used_where_it_is_and_checked() {
    let dir = Scratch::new("speech_local_file");
    let file = dir.join("ears.bin");
    fs::write(&file, b"speech model").unwrap();
    let shown = file.to_string_lossy().into_owned();
    let pin = sha256_hex(b"speech model");
    for local in [
        speech_model(&shown, Some(&pin)),
        speech_model(&shown, Some(&pin.to_uppercase())),
        speech_model(&shown, None),
    ] {
        let found = model(&hub(), &dir.join("models"), &local, &mut |_, _| {}, &|| {
            false
        })
        .await;
        assert_eq!(found.unwrap(), file);
    }
    let wrong = speech_model(&shown, Some(&"0".repeat(64)));
    let refused = model(&hub(), &dir.join("models"), &wrong, &mut |_, _| {}, &|| {
        false
    })
    .await;
    assert_eq!(
        refused.unwrap_err(),
        format!("{shown} does not match its sha256 pin")
    );
    let missing = dir.join("none.bin").to_string_lossy().into_owned();
    let refused = model(
        &hub(),
        &dir.join("models"),
        &speech_model(&missing, None),
        &mut |_, _| {},
        &|| false,
    )
    .await;
    assert_eq!(
        refused.unwrap_err(),
        format!("source ({missing}): Path does not exist")
    );
    // Nothing was copied anywhere.
    assert!(!dir.join("models").exists());
}

#[test]
fn s23_4_an_unpacked_build_is_used_again_only_with_its_mark_and_library() {
    let dir = Scratch::new("speech_unpacked_reuse");
    let zip = dir.join("whisper.zip");
    write_zip(
        &zip,
        &[("whisper.dll", b"library"), ("ggml.dll", b"more library")],
    );
    let folder = dir.join("b4938-windows-x86_64");
    let pin = "ab".repeat(32);
    // Nothing unpacked yet.
    assert_eq!(unpacked(&folder, "whisper.dll", &pin), None);
    unpack_checked(&zip, &folder, &pin).unwrap();
    assert_eq!(fs::read(folder.join("ggml.dll")).unwrap(), b"more library");
    // The zip is not kept once unpacked.
    assert!(!zip.exists());
    assert_eq!(
        unpacked(&folder, "whisper.dll", &pin),
        Some(folder.join("whisper.dll"))
    );
    assert_eq!(
        unpacked(&folder, "whisper.dll", &pin.to_uppercase()),
        Some(folder.join("whisper.dll"))
    );
    // Unpacked for another pin.
    assert_eq!(unpacked(&folder, "whisper.dll", &"cd".repeat(32)), None);
    // The library gone.
    fs::remove_file(folder.join("whisper.dll")).unwrap();
    assert_eq!(unpacked(&folder, "whisper.dll", &pin), None);
}

#[test]
fn s23_4_a_failed_unpack_leaves_nothing_that_counts_as_unpacked() {
    let dir = Scratch::new("speech_unpack_fails");
    let zip = dir.join("whisper.zip");
    // Its library is there, but a later entry is cut short.
    write_zip(&zip, &[("whisper.dll", b"library"), ("ggml.dll", b"more")]);
    let mut bytes = fs::read(&zip).unwrap();
    bytes.truncate(bytes.len() - 30);
    fs::write(&zip, bytes).unwrap();
    let folder = dir.join("b4938-windows-x86_64");
    let pin = "ab".repeat(32);
    let failed = unpack_checked(&zip, &folder, &pin).unwrap_err();
    assert!(failed.contains("unpacking whisper.zip failed"), "{failed}");
    assert_eq!(unpacked(&folder, "whisper.dll", &pin), None);
}
