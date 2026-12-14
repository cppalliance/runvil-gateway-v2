use super::super::What;
use super::super::fetch::part_path;
use super::super::hub::Hub;
use super::super::hub::Redirects;
use super::Address;
use super::Pinned;
use super::address;
use super::check_path;
use super::file_name;
use super::place_of;
use crate::llama::scratch::Scratch;
use gateway_platform::sha256_file as sha256_of;
use std::fs;
use std::sync::Arc;
use std::sync::Mutex;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
/// A link whose file is `model.gguf`.
pub(super) const LINK: &str = "https://files.example/org/repo/resolve/main/model.gguf";

/// A server on this computer answering every `GET` with `body` (from the
/// byte a `Range: bytes=<n>-` asks for, as 206), and the head of each
/// request it was sent, in lower case.
pub(super) struct Served {
    pub(super) address: String,
    heads: Arc<Mutex<Vec<String>>>,
}

impl Served {
    pub(super) fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }
}

pub(super) async fn serving(body: Vec<u8>) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heads = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&heads);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let head = String::from_utf8_lossy(&request).to_lowercase();
            kept.lock().unwrap().push(head.clone());
            let from = head
                .lines()
                .find_map(|line| line.strip_prefix("range: bytes="))
                .and_then(|range| range.trim().trim_end_matches('-').parse::<usize>().ok());
            let total = body.len();
            let mut answer = match from {
                Some(from) => format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    total - 1,
                    total - from
                )
                .into_bytes(),
                None => format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                )
                .into_bytes(),
            };
            answer.extend_from_slice(&body[from.unwrap_or(0)..]);
            let _ = socket.write_all(&answer).await;
            let _ = socket.shutdown().await;
        }
    });
    Served { address, heads }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat()
}

/// The bytes of the test's model file.
pub(super) fn bytes() -> Vec<u8> {
    (0..5000u32)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect()
}

/// [`super::ensure`] fetching from `url` as given, following any redirect,
/// never cancelled.
pub(super) async fn ensure_from(
    hub: &Hub,
    models_dir: &std::path::Path,
    pinned: Pinned<'_>,
    url: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<std::path::PathBuf, String> {
    let address = Address {
        url: url.to_owned(),
        redirects: Redirects::Any,
    };
    super::ensure(hub, models_dir, pinned, &address, progress, &|| false).await
}

/// [`check_path`], never cancelled.
fn check(file: &std::path::Path, shown: &str, pin: &str) -> Result<(), String> {
    check_path(file, shown, pin, &|| false)
}

#[test]
fn s18_37_two_links_with_one_file_name_never_collide() {
    let models = std::path::Path::new("C:/models");
    let one = place_of(models, "https://a.example/x/model.gguf");
    let other = place_of(models, "https://b.example/y/model.gguf");
    assert_ne!(one, other);
    for place in [&one, &other] {
        assert_eq!(place.file_name().unwrap(), "model.gguf");
        let folder = place.parent().unwrap();
        let hex = folder.file_name().unwrap().to_str().unwrap();
        assert_eq!(hex.len(), 16, "{hex}");
        assert!(
            hex.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(folder.parent().unwrap(), models.join(".runvil-links"));
    }
    // The same link always has the same place.
    assert_eq!(one, place_of(models, "https://a.example/x/model.gguf"));
}

#[test]
fn s18_37_the_file_takes_the_link_s_own_name_when_it_is_usable() {
    assert_eq!(file_name(LINK), "model.gguf");
    assert_eq!(
        file_name("https://h.example/a/My%20Model.gguf?download=true#x"),
        "My Model.gguf"
    );
    // Otherwise a fixed name: nothing outside its own folder can be named.
    for link in [
        "https://h.example/",
        "https://h.example/a/..%2F..%2Fx.gguf",
        "https://h.example/a/%5C..%5Cx.gguf",
        "https://h.example/a/CON",
        "https://h.example/a/nul.gguf",
        "https://h.example/a/.runvil-Q4_K_M.json",
        "https://h.example/a/x.gguf.",
        "https://h.example/a/x%3A.gguf",
        "https://h.example/a/%FF.gguf",
        "https://h.example/a/x%00.gguf",
        // Windows' other device names, any letter case, with or without an
        // extension.
        "https://h.example/a/COM%C2%B9",
        "https://h.example/a/com%C2%B2.gguf",
        "https://h.example/a/LPT%C2%B3.gguf",
        "https://h.example/a/lpt%C2%B9",
        "https://h.example/a/CONIN$",
        "https://h.example/a/conin$.gguf",
        "https://h.example/a/CONOUT$.txt",
        "https://h.example/a/ConOut$",
        "https://h.example/a/COM9.gguf",
        "https://h.example/a/lpt1",
    ] {
        assert_eq!(file_name(link), "model.gguf", "{link}");
    }
}

#[test]
fn s18_35_a_pinned_link_shows_its_file_name() {
    let pinned = Pinned {
        link: "https://h.example/a/Small.gguf",
        pin: "00",
    };
    assert_eq!(What::Link(pinned).shown("my-model"), "Small.gguf");
    assert_eq!(What::Hub("org/repo:Q4_K_M").shown("my-model"), "my-model");
}

#[test]
fn s18_37_r49_the_test_origin_stands_in_only_in_test_builds() {
    let link = "https://files.example/org/repo/resolve/main/model.gguf?download=true";
    // The real Gateway fetches the link itself, whatever is set.
    assert_eq!(
        address(link, Some("http://127.0.0.1:9000"), false)
            .map(|found| found.url)
            .as_deref(),
        Ok(link)
    );
    assert_eq!(
        address(link, None, false).map(|found| found.url).as_deref(),
        Ok(link)
    );
    // A test build fetches it only from a loopback stand-in, keeping its path.
    assert_eq!(
        address(link, Some("http://127.0.0.1:9000/"), true)
            .map(|found| found.url)
            .as_deref(),
        Ok("http://127.0.0.1:9000/org/repo/resolve/main/model.gguf?download=true")
    );
    assert_eq!(
        address(link, Some("http://localhost:9000"), true)
            .map(|found| found.url)
            .as_deref(),
        Ok("http://localhost:9000/org/repo/resolve/main/model.gguf?download=true")
    );
    let refused = "test builds fetch a link only from the loopback address in RUNVIL_GATEWAY_TEST_LINK_ORIGIN";
    for origin in [
        None,
        Some(""),
        Some("http://files.example"),
        Some("http://10.0.0.1:9000"),
        Some("ftp://127.0.0.1:9000"),
        Some("not an address"),
    ] {
        assert_eq!(
            address(link, origin, true),
            Err(refused.to_owned()),
            "{origin:?}"
        );
    }
}

#[tokio::test]
async fn s18_37_a_matching_copy_is_used_without_fetching() {
    let dir = Scratch::new("link-matching-copy");
    let bytes = bytes();
    let target = place_of(dir.path(), LINK);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, &bytes).unwrap();
    let served = serving(b"other bytes".to_vec()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pin = sha256_hex(&bytes).to_ascii_uppercase();
    let pinned = Pinned {
        link: LINK,
        pin: &pin,
    };
    let url = format!("{}/model.gguf", served.address);
    let mut told = Vec::new();
    let file = ensure_from(&hub, dir.path(), pinned, &url, &mut |done, total| {
        told.push((done, total));
    })
    .await
    .unwrap();
    assert_eq!(file, target);
    assert_eq!(fs::read(&target).unwrap(), bytes);
    assert!(served.heads().is_empty());
    assert_eq!(told.last(), Some(&(5000, 5000)));
}

#[tokio::test]
async fn s18_37_s18_3_a_copy_that_no_longer_matches_is_fetched_again() {
    let dir = Scratch::new("link-fetched-again");
    let bytes = bytes();
    let target = place_of(dir.path(), LINK);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, b"an older file").unwrap();
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pin = sha256_hex(&bytes);
    let url = format!("{}/model.gguf", served.address);
    let mut told = Vec::new();
    let file = ensure_from(
        &hub,
        dir.path(),
        Pinned {
            link: LINK,
            pin: &pin,
        },
        &url,
        &mut |done, total| told.push((done, total)),
    )
    .await
    .unwrap();
    assert_eq!(file, target);
    assert_eq!(fs::read(&target).unwrap(), bytes);
    assert!(!part_path(&target).exists());
    assert_eq!(served.heads().len(), 1);
    // Its size came from the answer (S-18.35's percent needs it).
    assert!(told.iter().all(|(_, total)| *total == 5000), "{told:?}");
    assert_eq!(told.last(), Some(&(5000, 5000)));
}

#[tokio::test]
async fn s18_4_s18_37_a_link_s_part_file_is_resumed_with_a_range() {
    let dir = Scratch::new("link-resumed");
    let bytes = bytes();
    let target = place_of(dir.path(), LINK);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(part_path(&target), &bytes[..1200]).unwrap();
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pin = sha256_hex(&bytes);
    // Begun for this same pin (in any letter case).
    fs::write(super::pin_path(&target), pin.to_ascii_uppercase()).unwrap();
    let url = format!("{}/model.gguf", served.address);
    ensure_from(
        &hub,
        dir.path(),
        Pinned {
            link: LINK,
            pin: &pin,
        },
        &url,
        &mut |_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&target).unwrap(), bytes);
    let heads = served.heads();
    assert_eq!(heads.len(), 1);
    assert!(heads[0].contains("range: bytes=1200-"), "{}", heads[0]);
}

#[tokio::test]
async fn s18_37_s18_5_a_wrong_download_fails_with_the_pin_reason() {
    let dir = Scratch::new("link-wrong-download");
    let bytes = bytes();
    let target = place_of(dir.path(), LINK);
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pin = "ab".repeat(32);
    let url = format!("{}/model.gguf", served.address);
    let failed = ensure_from(
        &hub,
        dir.path(),
        Pinned {
            link: LINK,
            pin: &pin,
        },
        &url,
        &mut |_, _| {},
    )
    .await;
    assert_eq!(
        failed,
        Err(format!(
            "model.gguf failed its checksum (expected sha256 {pin}, got {}); the download was discarded",
            sha256_hex(&bytes)
        ))
    );
    // Only the unfinished file it wrote is gone; not retried.
    assert!(!target.exists());
    assert!(!part_path(&target).exists());
    assert!(target.parent().unwrap().is_dir());
    assert_eq!(served.heads().len(), 1);
}

#[tokio::test]
async fn s18_37_s18_4_a_link_s_http_error_names_its_host_and_file() {
    let dir = Scratch::new("link-http-error");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0; 1024];
            let _ = socket.read(&mut buffer).await;
            let _ = socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        }
    });
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pin = "ab".repeat(32);
    let url = format!("http://127.0.0.1:{port}/model.gguf");
    let failed = ensure_from(
        &hub,
        dir.path(),
        Pinned {
            link: LINK,
            pin: &pin,
        },
        &url,
        &mut |_, _| {},
    )
    .await;
    assert_eq!(
        failed,
        Err("files.example answered 404 for model.gguf".to_owned())
    );
}

#[tokio::test]
async fn s18_37_s17_4_no_token_unless_the_link_is_hugging_faces() {
    let dir = Scratch::new("link-token");
    let bytes = bytes();
    let pin = sha256_hex(&bytes);
    let served = serving(bytes).await;
    let url = format!("{}/org/repo/resolve/main/model.gguf", served.address);
    // Another host: no token.
    let hub = Hub::new("https://huggingface.co", Some("secret-token")).unwrap();
    ensure_from(
        &hub,
        dir.path(),
        Pinned {
            link: LINK,
            pin: &pin,
        },
        &url,
        &mut |_, _| {},
    )
    .await
    .unwrap();
    // The Hugging Face address: its token.
    let hub = Hub::new(&served.address, Some("secret-token")).unwrap();
    let link = "https://huggingface.co/org/repo/resolve/main/other.gguf";
    ensure_from(
        &hub,
        dir.path(),
        Pinned { link, pin: &pin },
        &url,
        &mut |_, _| {},
    )
    .await
    .unwrap();
    let heads = served.heads();
    assert_eq!(heads.len(), 2);
    assert!(!heads[0].contains("authorization"), "{}", heads[0]);
    assert!(
        heads[1].contains("authorization: bearer secret-token"),
        "{}",
        heads[1]
    );
}

#[test]
fn s18_37_a_path_with_a_pin_is_checked_before_each_load() {
    let dir = Scratch::new("link-path-pin");
    let file = dir.join("m.gguf");
    let bytes = bytes();
    fs::write(&file, &bytes).unwrap();
    let pin = sha256_hex(&bytes);
    assert_eq!(check(&file, "C:/as written/m.gguf", &pin), Ok(()));
    assert_eq!(
        check(&file, "C:/as written/m.gguf", &pin.to_ascii_uppercase()),
        Ok(())
    );
    // Changed since: the next load's check fails, and the file is kept.
    fs::write(&file, b"changed").unwrap();
    assert_eq!(
        check(&file, "C:/as written/m.gguf", &pin),
        Err("C:/as written/m.gguf does not match its sha256 pin".to_owned())
    );
    assert_eq!(fs::read(&file).unwrap(), b"changed");
    assert_eq!(sha256_of(&file).unwrap(), sha256_hex(b"changed"));
}
