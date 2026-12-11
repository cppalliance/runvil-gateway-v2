//! Serving the Gateway's connections with hyper's HTTP/1 server, in place
//! of `axum::serve`, for one reason: a client that opens a connection and
//! does not finish sending a request's headers within [`HEAD_LIMIT`] is cut
//! off (the owner's milestone 8.1, OVERNIGHT-DECISIONS.md 62). hyper has
//! that limit built in, but it needs a timer, which `axum::serve` does not
//! give it. The limit also closes a kept-alive connection that sits idle
//! that long between requests, so it is longer than the 90 seconds
//! Workshop's client keeps an idle connection: the Gateway never closes
//! one before Workshop's client has dropped it.
//!
//! There is no limit on a whole request or its answer: the progress stream
//! never ends by itself (C-7.4) and a model's first word may take minutes
//! (S-8.5). How long a body may pause is the routes' own limit
//! ([`crate::http::body`]).
//!
//! Each request carries its peer's address (`ConnectInfo<SocketAddr>`), as
//! the routes for this computer only need (C-10.4), and the address on this
//! computer it arrived at ([`Arrived`]), the one network address of this
//! computer a `Host` may name to earn trust (D-137). Connections are served
//! with upgrades, as `axum::serve` did. When `closing` ends, no
//! new connection is taken, open ones finish the request in hand and close,
//! and [`serve`] returns once every one has.

use crate::http::host::Arrived;
use axum::Router;
use axum::extract::ConnectInfo;
use axum::http::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::Service as _;
use hyper_util::rt::TokioIo;
use hyper_util::rt::TokioTimer;
use hyper_util::service::TowerToHyperService;
use std::io;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::sync::watch;
/// How long a client may take to send a request's headers.
pub(crate) const HEAD_LIMIT: Duration = Duration::from_secs(120);

/// How long taking connections pauses after an error that is not about one
/// connection (too many open files, for example).
const ACCEPT_PAUSE: Duration = Duration::from_secs(1);

/// Serves `app` on `listener` until `closing` ends and every open
/// connection has finished.
pub(crate) async fn serve(
    listener: TcpListener,
    app: Router,
    closing: impl Future<Output = ()> + Send,
) {
    let (stop, stopping) = watch::channel(false);
    let (open, open_marker) = watch::channel(());
    tokio::pin!(closing);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(pair) => pair,
                Err(error) => {
                    paused_on(&error).await;
                    continue;
                }
            },
            () = &mut closing => break,
        };
        // Unknown when the system cannot say: then no address of this
        // computer is named by it.
        let arrived = stream.local_addr().ok();
        tokio::spawn(connection(
            stream,
            (peer, arrived),
            app.clone(),
            stopping.clone(),
            open_marker.clone(),
        ));
    }
    drop(listener);
    let _ = stop.send(true);
    drop(open_marker);
    open.closed().await;
}

/// Serves one connection, from `peer` and arrived at `arrived`; `_open` is
/// held until it closes.
async fn connection(
    stream: TcpStream,
    (peer, arrived): (SocketAddr, Option<SocketAddr>),
    app: Router,
    mut stopping: watch::Receiver<bool>,
    _open: watch::Receiver<()>,
) {
    let routes = TowerToHyperService::new(app);
    let service = hyper::service::service_fn(move |mut request: Request<Incoming>| {
        request.extensions_mut().insert(ConnectInfo(peer));
        if let Some(arrived) = arrived {
            request.extensions_mut().insert(Arrived(arrived));
        }
        routes.call(request)
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD_LIMIT);
    // With upgrades, as `axum::serve` had: Workshop's live transcription
    // WebSocket (C-9.1) will need them.
    let served = builder
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::pin!(served);
    let stop_asked = async {
        let _ = stopping.wait_for(|stop| *stop).await;
    };
    tokio::select! {
        ended = served.as_mut() => log_end(ended),
        () = stop_asked => {
            served.as_mut().graceful_shutdown();
            log_end(served.await);
        }
    }
}

/// Logs why a connection ended, when it was not a clean close.
fn log_end(ended: Result<(), hyper::Error>) {
    if let Err(error) = ended {
        tracing::debug!("a connection ended: {error}");
    }
}

/// Waits after an error taking a connection, unless it was about that one
/// connection only.
async fn paused_on(error: &io::Error) {
    let one_connection = matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    );
    if !one_connection {
        tracing::warn!("cannot take a connection: {error}");
        tokio::time::sleep(ACCEPT_PAUSE).await;
    }
}

#[cfg(test)]
#[path = "connections-tests.rs"]
mod tests;
