use super::serve;
use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::http::Response;
use axum::http::StatusCode;
use axum::routing::get;
use std::io::Read as _;
use std::io::Write as _;
use std::net::Ipv4Addr;
use std::net::TcpStream;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::oneshot;
/// A route that switches protocols gets the connection: the upgrade
/// Workshop's live transcription WebSocket (C-9.1) will need.
#[tokio::test]
async fn a_route_that_switches_protocols_gets_the_connection() {
    let (report, mut reports) = mpsc::unbounded_channel();
    let switch = move |mut request: Request<Body>| {
        let report = report.clone();
        async move {
            let upgrade = hyper::upgrade::on(&mut request);
            tokio::spawn(async move {
                let ended = upgrade.await.map(drop).map_err(|error| error.to_string());
                let _ = report.send(ended);
            });
            Response::builder()
                .status(StatusCode::SWITCHING_PROTOCOLS)
                .header("connection", "upgrade")
                .header("upgrade", "test")
                .body(Body::empty())
                .unwrap()
        }
    };
    let app = Router::new().route("/switch", get(switch));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(serve(listener, app, async {
        let _ = stopped.await;
    }));
    let (head, client) = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .write_all(
                b"GET /switch HTTP/1.1\r\nHost: 127.0.0.1\r\n\
                  Connection: upgrade\r\nUpgrade: test\r\n\r\n",
            )
            .unwrap();
        let mut answer = [0u8; 1024];
        let read = stream.read(&mut answer).unwrap();
        (
            String::from_utf8_lossy(&answer[..read]).into_owned(),
            stream,
        )
    })
    .await
    .unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    let upgraded = tokio::time::timeout(Duration::from_secs(10), reports.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(upgraded, Ok(()));
    drop(client);
    stop.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
}
