//! The home-network listener (S-2.28). No test listens on an address other
//! computers could reach (Windows could ask about its firewall): the
//! listener is bound at `127.0.0.1` here, and what makes it the
//! home-network listener is which router serves it.

use super::address;
use super::listen;
use super::router;
use super::serve;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpStream;
const MAIN: &str = "127.0.0.1:8081";

fn at(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

#[test]
fn s2_28_it_listens_on_every_address_at_the_port() {
    assert_eq!(address(8090), at("0.0.0.0:8090"));
    assert_eq!(address(9000), at("0.0.0.0:9000"));
}

#[tokio::test]
async fn s2_28_off_or_with_a_bind_other_computers_reach_nothing_more_listens() {
    assert!(
        listen(None, at(MAIN), |_| at("127.0.0.1:0"))
            .await
            .is_none()
    );
    assert!(
        listen(Some(8090), at("192.168.1.5:8080"), |_| at("127.0.0.1:0"))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn s2_28_a_port_in_use_leaves_the_gateway_serving_this_computer() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let at = SocketAddr::from(([127, 0, 0, 1], port));
    assert!(listen(Some(port), self::at(MAIN), |_| at).await.is_none());
}

/// Sends `GET path` with `headers` to `port` and reads the whole answer.
async fn get(port: u16, path: &str, headers: &str) -> String {
    get_as(port, path, &format!("192.168.1.5:{port}"), headers).await
}

/// Sends `GET path` naming `host`, with `headers`, to `port` and reads the
/// whole answer.
async fn get_as(port: u16, path: &str, host: &str, headers: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let text = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n");
    stream.write_all(text.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

#[tokio::test]
async fn s2_28_s3_4_requests_through_it_count_as_another_computer() {
    let listener = listen(Some(8090), at(MAIN), |_| at("127.0.0.1:0"))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let gate = Arc::new(crate::http::tests::gate(true));
    let app = router(&gate).unwrap();
    let (close, closing) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(serve(Some(listener), app, async move {
        let _ = closing.await;
    }));
    // Another name in `Host` is fine there (S-3.5).
    assert!(get(port, "/health", "").await.starts_with("HTTP/1.1 200"));
    let keyless = get(port, "/v1/models", "").await;
    assert!(keyless.starts_with("HTTP/1.1 401"), "{keyless}");
    assert!(
        keyless.contains("the request did not come from this computer"),
        "{keyless}"
    );
    let keyed = get(port, "/v1/models", "Authorization: Bearer the-key\r\n").await;
    assert!(keyed.starts_with("HTTP/1.1 200"), "{keyed}");
    let page = get(port, "/config/", "Authorization: Bearer the-key\r\n").await;
    assert!(page.starts_with("HTTP/1.1 403"), "{page}");
    close.send(()).unwrap();
    server.await.unwrap();
}

/// Over real connections, both listeners, with the main one's `Host` check
/// off as when it is bound off loopback (D-137, S-3.2, S-3.18): only a
/// `Host` naming this computer, with the port of the listener reached,
/// earns trust or the Gateway's own origin. Inside only: both listen at
/// `127.0.0.1`.
#[tokio::test]
async fn s2_28_s3_2_s3_18_over_real_connections_only_this_computer_s_names_earn_anything() {
    let main = tokio::net::TcpListener::bind(at("127.0.0.1:0"))
        .await
        .unwrap();
    let home = tokio::net::TcpListener::bind(at("127.0.0.1:0"))
        .await
        .unwrap();
    let (main_port, home_port) = (
        main.local_addr().unwrap().port(),
        home.local_addr().unwrap().port(),
    );
    // The main listener's port, as the Gateway records it at start.
    let gate = Arc::new(crate::http::tests::gate_with(
        main_port,
        false,
        true,
        Arc::new(gateway_secrets::NamedKeys::for_tests()),
    ));
    let app = crate::http::router(Arc::clone(&gate), crate::http::Listener::Main).unwrap();
    let (close, server) = super::spawn((main, app), Some(home), &gate).unwrap();
    // The main listener: a program here, its `Host` a website's own name
    // pointed at this computer.
    let foreign = format!("evil.example:{main_port}");
    let keyless = get_as(main_port, "/v1/models", &foreign, "").await;
    assert!(keyless.starts_with("HTTP/1.1 401"), "{keyless}");
    assert!(
        keyless.contains("browser requests from other sites need a key"),
        "{keyless}"
    );
    let own = format!("127.0.0.1:{main_port}");
    let trusted = get_as(main_port, "/v1/models", &own, "").await;
    assert!(trusted.starts_with("HTTP/1.1 200"), "{trusted}");
    let rebound = format!("Authorization: Bearer the-key\r\nOrigin: http://{foreign}\r\n");
    let refused = get_as(main_port, "/v1/models", &foreign, &rebound).await;
    assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
    assert!(refused.contains("origin_not_allowed"), "{refused}");
    // The home-network listener: the address and port it was reached at.
    let reached = format!("127.0.0.1:{home_port}");
    let own_origin = format!("Authorization: Bearer the-key\r\nOrigin: http://{reached}\r\n");
    let admitted = get_as(home_port, "/v1/models", &reached, &own_origin).await;
    assert!(admitted.starts_with("HTTP/1.1 200"), "{admitted}");
    let named = format!("my-pc.home:{home_port}");
    let other = format!("Authorization: Bearer the-key\r\nOrigin: http://{named}\r\n");
    let refused = get_as(home_port, "/v1/models", &named, &other).await;
    assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
    close.send(true).unwrap();
    server.await.unwrap();
}
