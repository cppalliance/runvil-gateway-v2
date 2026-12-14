//! The proxy rule with stand-in proxy settings only: these tests never read
//! or change the computer's own (spec R-42, R-49). The proxy is a listener
//! on this computer that answers like one.

use super::ProxyLookup;
use super::is_loopback_url;
use super::named_proxy;
use super::through_proxy;
use hyper_util::client::proxy::matcher::Matcher;
use reqwest::Client;
use reqwest::Url;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Write as _;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::channel;
use std::time::Duration;
/// A listener on `address` that answers each request `200 ok` and sends
/// the request's head (its lines up to the blank line) on the channel.
fn answering(address: &str) -> (SocketAddr, Receiver<Vec<String>>) {
    let listener = TcpListener::bind(address).unwrap();
    let local = listener.local_addr().unwrap();
    let (heads, received) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                head.push(line.trim_end().to_owned());
            }
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            if heads.send(head).is_err() {
                return;
            }
        }
    });
    (local, received)
}

/// Stand-in settings that name `proxy` for every address.
fn always(proxy: &str) -> ProxyLookup {
    let proxy = Url::parse(proxy).unwrap();
    Arc::new(move |_: &Url| Some(proxy.clone()))
}

/// A client following `settings` by the rule.
fn client(settings: ProxyLookup) -> Client {
    through_proxy(Client::builder(), settings)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

#[tokio::test]
async fn r7_this_computers_addresses_never_go_through_a_proxy() {
    // The owner's answer, OVERNIGHT-DECISIONS.md 163: a loopback
    // `[hf] base_url` (a local mirror) goes direct, even when the settings
    // name a proxy.
    let (proxy, proxied) = answering("127.0.0.1:0");
    let (mirror, asked) = answering("127.0.0.1:0");
    let client = client(always(&format!("http://{proxy}")));
    let port = mirror.port();
    for address in [
        format!("http://127.0.0.1:{port}/api/models"),
        format!("http://localhost:{port}/acme/x/resolve/main/x.gguf"),
    ] {
        let answer = client.get(&address).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{address}");
        let head = asked.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(head[0].starts_with("GET /"), "asked directly: {head:?}");
    }
    assert!(proxied.try_recv().is_err(), "nothing went to the proxy");
}

#[test]
fn r7_this_computers_addresses_are_localhost_and_loopback_addresses() {
    for address in [
        "http://localhost:5/",
        "https://LOCALHOST/",
        "http://127.0.0.1:5/",
        "http://127.8.9.10/",
        "http://[::1]:5/",
        "http://[::ffff:127.0.0.1]:5/",
        // The conductor's choice in review: as the page's rule (card.ts),
        // with the name's closing dot allowed.
        "http://localhost.:5/",
        "http://gw.localhost:5/",
        "https://a.b.LOCALHOST./",
    ] {
        assert!(is_loopback_url(&Url::parse(address).unwrap()), "{address}");
    }
    for address in [
        "https://huggingface.co/",
        "http://10.0.0.1/",
        "http://[::2]/",
        "http://localhost.example/",
        "http://notlocalhost/",
        "http://localhost../",
        "ftp://127.0.0.1/",
    ] {
        assert!(!is_loopback_url(&Url::parse(address).unwrap()), "{address}");
    }
}

#[tokio::test]
async fn r7_other_addresses_go_through_the_proxy_the_settings_name() {
    let (proxy, proxied) = answering("127.0.0.1:0");
    let client = client(always(&format!("http://us%40er:p%3Ass@{proxy}")));
    // `.invalid` is never looked up: the request goes to the proxy.
    let answer = client
        .get("http://hub.invalid/api/models?search=x")
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    let head = proxied.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        head[0],
        "GET http://hub.invalid/api/models?search=x HTTP/1.1"
    );
    // `us@er:p:ss`, as the settings give it.
    assert!(
        head.iter()
            .any(|line| line.eq_ignore_ascii_case("proxy-authorization: Basic dXNAZXI6cDpzcw==")),
        "{head:?}"
    );
}

#[tokio::test]
async fn r7_a_proxy_password_holding_a_percent_sign_is_sent_as_the_settings_give_it() {
    // `HTTPS_PROXY=http://u:p%2541ss@...` means the password `p%41ss`:
    // escapes are read once, by the settings, never a second time.
    let (proxy, proxied) = answering("127.0.0.1:0");
    let matcher = Matcher::builder()
        .all(format!("http://u:p%2541ss@{proxy}"))
        .build();
    let settings: ProxyLookup = Arc::new(move |url: &Url| named_proxy(&matcher, url));
    let answer = client(settings)
        .get("http://hub.invalid/x")
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    let head = proxied.recv_timeout(Duration::from_secs(10)).unwrap();
    // `u:p%41ss`.
    assert!(
        head.iter()
            .any(|line| line.eq_ignore_ascii_case("proxy-authorization: Basic dTpwJTQxc3M=")),
        "{head:?}"
    );
}

#[test]
fn r7_the_settings_proxy_keeps_its_user_and_password_and_exceptions() {
    // A stand-in for the settings, never the computer's own.
    let matcher = Matcher::builder()
        .http("http://us%40er:p%3Ass@127.0.0.1:9")
        .https("other.invalid:8080")
        .no("skip.invalid")
        .build();
    let url = |text: &str| Url::parse(text).unwrap();
    assert_eq!(
        named_proxy(&matcher, &url("http://hub.invalid/x")).map(String::from),
        Some("http://us%40er:p%3Ass@127.0.0.1:9/".to_owned())
    );
    assert_eq!(
        named_proxy(&matcher, &url("https://hub.invalid/x")).map(String::from),
        Some("http://other.invalid:8080/".to_owned())
    );
    assert_eq!(named_proxy(&matcher, &url("https://skip.invalid/x")), None);
    let none = Matcher::builder().build();
    assert_eq!(named_proxy(&none, &url("https://hub.invalid/x")), None);
}
