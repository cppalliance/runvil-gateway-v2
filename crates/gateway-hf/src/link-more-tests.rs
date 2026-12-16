//! More of S-18.37's pinned links: cancelling a check, one fetch per file,
//! redirects, links in the Gateway's own place, and an unfinished file begun
//! for another pin.

use super::Address;
use super::FOLDER;
use super::PinnedRef as Pinned;
use super::address;
use super::check_path;
use super::ensure_at;
use super::file_name;
use super::pin_path;
use super::place_of;
use super::tests::LINK;
use super::tests::bytes;
use super::tests::ensure_from;
use super::tests::serving;
use super::tests::sha256_hex;
use crate::fetch::part_path;
use crate::hub::Hub;
use crate::hub::Redirects;
use crate::scratch::Scratch;
use std::cell::Cell;
use std::fs;
use std::path::Path;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
/// 16 MiB: 16 chunks of the check's reading.
const BIG: usize = 16 << 20;

/// A cancel that turns true on its `at`-th question, and how many were
/// asked.
fn cancelled_at(at: usize) -> (Cell<usize>, impl Fn(&Cell<usize>) -> bool) {
    (Cell::new(0), move |asked: &Cell<usize>| {
        asked.set(asked.get() + 1);
        asked.get() >= at
    })
}

#[tokio::test]
async fn s18_2_s18_37_an_unload_stops_the_check_of_a_copy_at_once() {
    let dir = Scratch::new("link-cancel-copy");
    let target = place_of(dir.path(), LINK);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    let big = vec![7u8; BIG];
    fs::write(&target, &big).unwrap();
    let pin = sha256_hex(&big);
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let address = Address {
        url: "http://127.0.0.1:9/model.gguf".to_owned(),
        redirects: Redirects::Any,
    };
    let (asked, cancel) = cancelled_at(3);
    let ended = ensure_at(
        &hub,
        dir.path(),
        LINK,
        &pin,
        &address,
        &mut |_, _| {},
        &|| cancel(&asked),
    )
    .await
    .map_err(|e| e.to_string());
    assert_eq!(ended, Err("the load was cancelled".to_owned()));
    // Stopped at the third question, not after reading all 16 chunks.
    assert_eq!(asked.get(), 3);
    assert_eq!(fs::read(&target).unwrap().len(), BIG);
}

#[test]
fn s18_2_s18_37_an_unload_stops_the_check_of_a_pinned_file_at_once() {
    let dir = Scratch::new("link-cancel-path");
    let file = dir.join("big.gguf");
    let big = vec![9u8; BIG];
    fs::write(&file, &big).unwrap();
    let (asked, cancel) = cancelled_at(2);
    let ended = check_path(&file, "C:/big.gguf", &sha256_hex(&big), &|| cancel(&asked))
        .map_err(|e| e.to_string());
    assert_eq!(ended, Err("the load was cancelled".to_owned()));
    assert_eq!(asked.get(), 2);
}

#[tokio::test]
async fn s18_37_two_loads_of_one_link_fetch_it_once() {
    let dir = Scratch::new("link-one-fetch");
    let bytes = bytes();
    let pin = sha256_hex(&bytes);
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let url = format!("{}/model.gguf", served.address);
    let pinned = Pinned {
        link: LINK,
        pin: &pin,
    };
    let (mut quiet, mut also_quiet) = (|_, _| {}, |_, _| {});
    let (one, other) = tokio::join!(
        ensure_from(&hub, dir.path(), pinned, &url, &mut quiet),
        ensure_from(&hub, dir.path(), pinned, &url, &mut also_quiet),
    );
    let target = place_of(dir.path(), LINK);
    assert_eq!(one.unwrap(), target);
    assert_eq!(other.unwrap(), target);
    // The second waited, then used the checked copy.
    assert_eq!(served.heads().len(), 1);
    assert_eq!(fs::read(&target).unwrap(), bytes);
}

/// A server answering every request with a redirect to `to`, and how many
/// requests it was sent.
async fn redirecting(to: String) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let count = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&count);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0; 1024];
            let _ = socket.read(&mut buffer).await;
            counted.fetch_add(1, Ordering::SeqCst);
            let answer = format!(
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = socket.write_all(answer.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (address, count)
}

#[tokio::test]
async fn s18_37_s17_4_a_redirect_that_leaves_https_is_not_followed() {
    use std::sync::atomic::Ordering;
    let dir = Scratch::new("link-redirects");
    let bytes = bytes();
    let pin = sha256_hex(&bytes);
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let pinned = Pinned {
        link: LINK,
        pin: &pin,
    };
    // The real Gateway's rule: a redirect to plain http is refused, once.
    let (from, count) = redirecting(format!("{}/model.gguf", served.address)).await;
    let https_only = Address {
        url: format!("{from}/model.gguf"),
        redirects: Redirects::HttpsOnly,
    };
    let ended = ensure_at(
        &hub,
        dir.path(),
        pinned.link,
        pinned.pin,
        &https_only,
        &mut |_, _| {},
        &|| false,
    )
    .await
    .map_err(|e| e.to_string());
    assert_eq!(
        ended,
        Err(
            "contacting files.example: a redirect to an address that is not https is not followed"
                .to_owned()
        )
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(served.heads().is_empty());
    // A test build's rule: only addresses on this computer are followed.
    let (away, _) = redirecting("http://files.example/model.gguf".to_owned()).await;
    let loopback = Address {
        url: format!("{away}/model.gguf"),
        redirects: Redirects::Loopback,
    };
    let ended = ensure_at(
        &hub,
        dir.path(),
        pinned.link,
        pinned.pin,
        &loopback,
        &mut |_, _| {},
        &|| false,
    )
    .await
    .map_err(|e| e.to_string());
    assert_eq!(
        ended,
        Err("contacting files.example: a redirect off this computer is not followed in a test build".to_owned())
    );
    let loopback = Address {
        url: format!("{from}/model.gguf"),
        redirects: Redirects::Loopback,
    };
    ensure_at(
        &hub,
        dir.path(),
        pinned.link,
        pinned.pin,
        &loopback,
        &mut |_, _| {},
        &|| false,
    )
    .await
    .unwrap();
    assert_eq!(served.heads().len(), 1);
}

#[test]
fn s18_37_the_real_gateway_fetches_only_https_links_and_keeps_to_https() {
    let found = address("https://files.example/m.gguf", None, false).unwrap();
    assert_eq!(found.url, "https://files.example/m.gguf");
    assert_eq!(found.redirects, Redirects::HttpsOnly);
    for link in ["http://files.example/m.gguf", "ftp://files.example/m.gguf"] {
        for test_build in [false, true] {
            assert_eq!(
                address(link, Some("http://127.0.0.1:9000"), test_build)
                    .unwrap_err()
                    .to_string(),
                format!(
                    "{link} is not an https link; only https links with a sha256 pin may be downloaded"
                )
            );
        }
    }
    assert_eq!(
        super::validate_sha256_pin("   ").unwrap_err().to_string(),
        "an https source needs a sha256 pin"
    );
    assert!(
        super::validate_sha256_pin("not-hex")
            .unwrap_err()
            .to_string()
            .contains("expected 64 hexadecimal digits")
    );
    let valid_pin = "ab".repeat(32);
    assert_eq!(
        super::validate_sha256_pin(&format!("  {valid_pin} \n")).unwrap(),
        valid_pin
    );
    let found = address(LINK, Some("http://127.0.0.1:9000"), true).unwrap();
    assert_eq!(found.redirects, Redirects::Loopback);
}

/// Makes the junction (or directory symlink on Unix) `link` leading to `target`.
fn junction(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).unwrap();
    }
}

#[tokio::test]
async fn s18_37_s2_19_a_junction_in_the_link_s_own_place_is_never_followed() {
    let dir = Scratch::new("link-junction");
    let models = dir.join("models");
    let elsewhere = dir.join("elsewhere");
    fs::create_dir_all(&models).unwrap();
    let bytes = bytes();
    let pin = sha256_hex(&bytes);
    let served = serving(bytes.clone()).await;
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    let url = format!("{}/model.gguf", served.address);
    let pinned = Pinned {
        link: LINK,
        pin: &pin,
    };
    let target = place_of(&models, LINK);
    let hex = target.parent().unwrap().file_name().unwrap().to_owned();
    // `.runvil-links` itself, then the link's own folder, as a junction.
    for (link, inside) in [
        (models.join(FOLDER), elsewhere.join(&hex)),
        (models.join(FOLDER).join(&hex), elsewhere.clone()),
    ] {
        fs::create_dir_all(&elsewhere).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        junction(&elsewhere, &link);
        fs::create_dir_all(&inside).unwrap();
        // A matching copy reached through it, and an unfinished file.
        fs::write(inside.join(file_name(LINK)), &bytes).unwrap();
        fs::write(inside.join(format!("{}.part", file_name(LINK))), b"part").unwrap();
        let ended = ensure_from(&hub, &models, pinned, &url, &mut |_, _| {}).await;
        let refused = ended.unwrap_err();
        assert!(
            refused.contains("which the Gateway never reads or writes"),
            "{refused}"
        );
        // Nothing fetched, nothing changed where the junction leads.
        assert!(served.heads().is_empty());
        assert_eq!(fs::read(inside.join(file_name(LINK))).unwrap(), bytes);
        assert_eq!(
            fs::read(inside.join(format!("{}.part", file_name(LINK)))).unwrap(),
            b"part"
        );
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
        fs::remove_dir_all(&elsewhere).unwrap();
    }
}

#[tokio::test]
async fn s18_37_s18_4_an_unfinished_file_begun_for_another_pin_starts_over() {
    let dir = Scratch::new("link-other-pin");
    let old = b"the old file's first bytes".to_vec();
    let bytes = bytes();
    let hub = Hub::new("https://huggingface.co", None).unwrap();
    // A download begun for the old pin, then cancelled: its unfinished file
    // and the pin it was begun for.
    let target = place_of(dir.path(), LINK);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(part_path(&target), &old[..10]).unwrap();
    fs::write(pin_path(&target), sha256_hex(&old)).unwrap();
    // The settings' pin changed: the unfinished file is not resumed.
    let served = serving(bytes.clone()).await;
    let pin = sha256_hex(&bytes);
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
    assert!(!heads[0].contains("range:"), "{}", heads[0]);
    // Nothing of the download is left beside the file.
    let left: Vec<String> = fs::read_dir(target.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, [file_name(LINK)]);
}

#[test]
fn s18_37_names_that_only_start_like_a_device_are_kept() {
    for name in [
        "COM10.gguf",
        "CONSOLE.gguf",
        "lpt0.gguf",
        "COMx.gguf",
        "CONIN.gguf",
    ] {
        assert_eq!(file_name(&format!("https://h.example/a/{name}")), name);
    }
}
