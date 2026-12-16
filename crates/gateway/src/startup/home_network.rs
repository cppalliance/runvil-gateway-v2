//! Home-network access: with `[server] lan_access` on, the Gateway
//! also listens on every IPv4 address of this computer, at `[server]
//! lan_port`, from the start. Requests through it count as from another
//! computer ([`http::Listener::HomeNetwork`]). The main listener and the
//! discovery file are unchanged. When `[server] bind` already names an
//! address other computers can reach, the setting has no effect and a log
//! line says so; when the listener cannot start, the reason is logged and
//! the Gateway goes on serving this computer.
//!
//! Switching it on or off, or moving its port, at apply, and the
//! `addresses` other computers can use (`GET /admin/config`), come with the
//! settings routes.

use crate::http;
use crate::http::AppState;
use crate::http::Listener;
use crate::http::registry::TableError;
use axum::Router;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
/// Where the home-network listener listens for `port`: every IPv4 address
/// of this computer.
pub(in crate::startup) fn address(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))
}

/// The home-network listener, bound at `at(port)` ([`address`] when
/// serving), when `port` is set (the setting is on) and the main listener,
/// at `main`, is on a loopback address; `None`, with a log line saying
/// why, otherwise.
pub(in crate::startup) async fn listen(
    port: Option<u16>,
    main: SocketAddr,
    at: impl Fn(u16) -> SocketAddr,
) -> Option<TcpListener> {
    let at = at(port?);
    if !main.ip().is_loopback() {
        tracing::info!(
            "[server] lan_access has no effect: the Gateway already listens on {main} ([server] bind)"
        );
        return None;
    }
    match TcpListener::bind(at).await {
        Ok(listener) => {
            tracing::info!("home-network access: also serving on {at}");
            Some(listener)
        }
        Err(error) => {
            tracing::error!(
                "home-network access could not start: cannot listen on {at}: {error}; serving this computer only"
            );
            None
        }
    }
}

/// The routes served through the home-network listener.
fn router(gate: &Arc<AppState>) -> Result<Router, TableError> {
    http::router(Arc::clone(gate), Listener::HomeNetwork)
}

/// Serves `app` on `listener`, when there is one, until `closing` ends
/// (as [`super::connections::serve`]).
async fn serve(
    listener: Option<TcpListener>,
    app: Router,
    closing: impl Future<Output = ()> + Send,
) {
    if let Some(listener) = listener {
        crate::startup::connections::serve(listener, app, closing).await;
    }
}

/// Serves the main listener and its routes, `main`, and the home-network
/// listener, when there is one, on one task, with `gate`. Gives the switch
/// that ends both (send `true`; open connections then finish, as
/// [`super::connections::serve`] says) and the task, which ends once both
/// have.
pub(in crate::startup) fn spawn(
    main: (TcpListener, Router),
    home: Option<TcpListener>,
    gate: &Arc<AppState>,
) -> Result<(watch::Sender<bool>, JoinHandle<()>), TableError> {
    let home_app = router(gate)?;
    let (close, closing) = watch::channel(false);
    let signal = |mut closing: watch::Receiver<bool>| async move {
        let _ = closing.wait_for(|closed| *closed).await;
    };
    let (listener, app) = main;
    let main = crate::startup::connections::serve(listener, app, signal(closing.clone()));
    let home = serve(home, home_app, signal(closing));
    let server = tokio::spawn(async move {
        tokio::join!(main, home);
    });
    Ok((close, server))
}

#[cfg(test)]
#[path = "home_network-tests.rs"]
mod tests;
