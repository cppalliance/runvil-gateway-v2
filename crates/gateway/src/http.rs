//! HTTP security choke point and decentralized route dispatcher across the
//! main, home-network, and public-tunnel listeners.
//!
//! Enforces `Host` validation, public-tunnel lockout, locality, CORS origin
//! checks, bearer/cookie/loopback authentication, named-key scopes, and
//! response security headers via [`HttpPolicy`] before invoking any registered
//! [`registry::Route`] handler. This module names no domain area,
//! checked by `cargo xtask tidy`.

pub(crate) mod body;
pub(crate) mod error;
mod health;
pub(crate) mod host;
pub(crate) mod key;
pub(crate) mod policy;
mod public;
pub(crate) mod registry;
mod routes;
mod scope;
pub(crate) mod sites;
mod state;
pub(crate) mod trust;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::StatusCode;
use axum::http::header::{AUTHORIZATION, HOST};
use axum::response::Response;

use error::{ApiError, bare, method_not_allowed};
pub(crate) use policy::{HttpPolicy, PublicCaller, PublicTunnelGuard};
use registry::{
    Access, Credential, Found, Params, REFUSED_PATHS, ROUTES, Route, Table, TableError,
};
pub(crate) use state::AppState;
use trust::Site;

/// Which listener a request came through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Listener {
    /// The main listener, at `[server] bind`.
    Main,
    /// The home-network listener: a request through it counts as
    /// from another computer, so it always needs the key,
    /// and the `Host` check does not apply.
    HomeNetwork,
    /// The public address's own listener: a request through it
    /// counts as from another computer, always needs the key, never the
    /// sign-in cookie or loopback trust, and must name the public address in
    /// `Host`.
    Public,
}

/// The HTTP security policy, the binary-shell state, the route table, and
/// the listener served.
#[derive(Debug)]
struct Served {
    policy: Arc<HttpPolicy>,
    state: Arc<AppState>,
    table: Table,
    listener: Listener,
}

/// The router serving every signed-up route ([`registry::ROUTES`]), or why
/// the route table cannot be built, for requests through `listener`.
/// Serve it with the peer's address in each request's extensions
/// (`ConnectInfo<SocketAddr>`), or routes for this computer only refuse
/// every caller.
pub(crate) fn router(state: Arc<AppState>, listener: Listener) -> Result<Router, TableError> {
    let table = Table::build(ROUTES.iter(), REFUSED_PATHS.iter().copied())?;
    let policy = Arc::clone(&state.policy);
    let served = Served {
        policy,
        state,
        table,
        listener,
    };
    Ok(Router::new()
        .fallback(dispatch)
        .with_state(Arc::new(served)))
}

/// Answers one request.
async fn dispatch(State(served): State<Arc<Served>>, request: Request) -> Response {
    let method = request.method().as_str().to_owned();
    let path = request.uri().path().to_owned();
    let response = respond(&served, request).await;
    tracing::debug!("{method} {path} {}", response.status().as_u16());
    response
}

/// The answer to `request`: its route's, or the refusal, or a listed
/// website's preflight; each with the security headers and, for a
/// listed website, its cross-site permission, which a route's own
/// answer never carries.
async fn respond(served: &Served, mut request: Request) -> Response {
    let policy = served.policy.as_ref();
    let site = {
        let own_host = this_computer(served, &request).own_host(&request);
        let public = |origin: &[u8]| policy.public_tunnel.is_origin(origin);
        trust::origin(request.headers(), own_host, &policy.allowed_sites, &public)
    };
    // No cross-site permission is given through the public address.
    let listed = match &site {
        _ if served.listener == Listener::Public => None,
        Ok(Site::Listed(origin)) => Some(origin.clone()),
        _ => None,
    };
    let mut response = match checked(served, &request, site) {
        Err(answer) => *answer,
        Ok((route, params, credential, let_in)) => {
            // A named key that is let in was used; its name goes
            // with the request, for who staged a change.
            if let Credential::NamedKey(id, _) = credential
                && let Some(name) = policy.named_keys.note_use(id)
            {
                request.extensions_mut().insert(key::KeyName(name));
            }
            request.extensions_mut().insert(params);
            request.extensions_mut().insert(credential);
            request.extensions_mut().insert(let_in);
            request
                .extensions_mut()
                .insert(body::BodyLimit(policy.request_limit()));
            let mut response = (route.handler)(Arc::clone(&served.state), request).await;
            sites::strip(response.headers_mut());
            response
        }
    };
    sites::finish(response.headers_mut(), listed.as_ref());
    response
}

/// The route of `request`, with its named pieces, what let it in and
/// whether it was let in (an open route lets everyone through, [`health`]),
/// once it has passed the checks, in the order they apply; else the
/// refusal, or the answer to a listed website's preflight. `site` is the
/// cross-site check's finding.
fn checked(
    served: &Served,
    request: &Request,
    site: Result<Site, ApiError>,
) -> Result<(&'static Route, Params, Credential, health::LetIn), Box<Response>> {
    let (policy, table) = (served.policy.as_ref(), &served.table);
    let main = served.listener == Listener::Main;
    if main && policy.check_host && !host_admitted(request, policy.port) {
        return Err(Box::new(bare(StatusCode::FORBIDDEN)));
    }
    let public = served.listener == Listener::Public;
    if public && !public::host(request, policy) {
        return Err(Box::new(bare(StatusCode::FORBIDDEN)));
    }
    // Through the public address the key comes first, before any route is
    // looked for: without it every path and method is the 401, and there
    // is no preflight. A caller locked
    // for too many wrong keys gets the 429 before that.
    let keyed = if public {
        Some(public::key_only(policy, request)?)
    } else {
        None
    };
    let method = request.method().as_str();
    let path = request.uri().path();
    let here = main && from_this_computer(request);
    if method == "OPTIONS"
        && !public
        && matches!(site, Ok(Site::Listed(_)))
        && let Some(answer) = preflight(table, path, here)
    {
        return Err(Box::new(answer));
    }
    let (route, params) = match table.find(method, path) {
        Found::Route(route, params) => (route, params),
        Found::Missing => return Err(Box::new(ApiError::route_not_found().into_response())),
        Found::MethodNotAllowed(allowed) => {
            return Err(Box::new(method_not_allowed(method, path, &allowed)));
        }
    };
    let own_host = this_computer(served, request).own_host(request);
    if route.access.for_this_computer_only() && !here {
        return Err(Box::new(bare(StatusCode::FORBIDDEN)));
    }
    // A route that lists its problems lists the request as a whole in its
    // key and cross-site refusals too.
    let refused = |error: ApiError| {
        let error = if route.lists_problems {
            error.structured()
        } else {
            error
        };
        Box::new(error.into_response())
    };
    let site = site.map_err(refused)?;
    let caller = Caller {
        here,
        own_host,
        listed: matches!(site, Site::Listed(_) | Site::Public),
    };
    let mut let_in = health::LetIn(true);
    let admitted = match route.access {
        _ if let Some(credential) = keyed => Ok(credential),
        // Judged, never refused.
        Access::Open => {
            let judged = health::judge(policy, request, caller);
            let_in = health::LetIn(judged.is_some());
            Ok(judged.unwrap_or(Credential::Nothing))
        }
        Access::ThisComputerRouteChecks => Ok(Credential::Nothing),
        Access::KeyOrCookie | Access::ThisComputerKeyOrCookie => {
            key_or_cookie(policy, request, caller)
        }
        Access::ThisComputerNoKey | Access::KeyOrLoopbackTrust => no_key(policy, request, caller),
        Access::ThisComputerKeyless => keyless_here(policy, request, caller),
        Access::ThisComputerCookieOnly => cookie_only(policy, request, caller),
    };
    let credential = admitted.map_err(refused)?;
    scope::check(route, credential, request.uri().query().unwrap_or_default()).map_err(refused)?;
    Ok((route, params, credential, let_in))
}

/// Where a request came from, as loopback trust needs it.
#[derive(Debug, Clone, Copy)]
struct Caller<'r> {
    /// Whether it came from this computer through the main listener.
    here: bool,
    /// Its `Host`, when that names this computer.
    own_host: Option<&'r [u8]>,
    /// Whether it came from a website on the allow-list: then
    /// only the key lets it in, never the sign-in cookie or loopback trust.
    listed: bool,
}

/// The answer to a preflight `OPTIONS` from a listed website for `path`:
/// 204, but a path with a route for this computer only still
/// gives another computer (`here` false) its bare 403; `None`
/// when no route serves `path`, which is then not found.
fn preflight(table: &Table, path: &str, here: bool) -> Option<Response> {
    let routes: Vec<&Route> = ["GET", "POST", "PUT", "PATCH", "DELETE"]
        .into_iter()
        .filter_map(|method| match table.find(method, path) {
            Found::Route(route, _) => Some(route),
            Found::Missing | Found::MethodNotAllowed(_) => None,
        })
        .collect();
    if routes.is_empty() {
        return None;
    }
    if !here
        && routes
            .iter()
            .any(|route| route.access.for_this_computer_only())
    {
        return Some(bare(StatusCode::FORBIDDEN));
    }
    Some(sites::preflight())
}

/// What names this computer for `request`: the main listener's port, or
/// the port the home-network listener was reached at, and the address the
/// request arrived at.
fn this_computer(served: &Served, request: &Request) -> host::ThisComputer {
    let arrived = request
        .extensions()
        .get::<host::Arrived>()
        .map(|host::Arrived(at)| *at);
    host::ThisComputer {
        port: match served.listener {
            Listener::Main => Some(served.policy.port),
            Listener::HomeNetwork => arrived.map(|at| at.port()),
            Listener::Public => None,
        },
        own: arrived.map(|at| at.ip()),
    }
}

/// Admits a request with the key or the sign-in cookie (C-10.1, S-3.1,
/// S-3.3). A key that is presented is judged by itself: a wrong one is
/// refused whatever cookie comes with it. A request with neither is told
/// why loopback trust does not let it in.
fn key_or_cookie(
    policy: &HttpPolicy,
    request: &Request,
    caller: Caller<'_>,
) -> Result<Credential, ApiError> {
    let headers = request.headers();
    match judge_key(policy, headers) {
        Ok(credential) => Ok(credential),
        Err(key::Refusal::Wrong) => Err(ApiError::wrong_key()),
        Err(key::Refusal::Expired) => Err(ApiError::expired_key()),
        Err(key::Refusal::Missing) if signed_in(policy, headers, caller) => Ok(Credential::Cookie),
        Err(key::Refusal::Missing) => Err(match trusted(policy, headers, caller) {
            Ok(()) => ApiError::keyless_refused(
                "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray.",
            ),
            Err(refusal) => refusal,
        }),
    }
}

/// Admits a request with the Settings page's sign-in cookie only:
/// a wrong key is refused as [`key_or_cookie`] refuses it, the right key
/// without the cookie with 403 `sign_in_required`, and a request with
/// neither as [`key_or_cookie`] tells it; loopback trust never admits.
fn cookie_only(
    policy: &HttpPolicy,
    request: &Request,
    caller: Caller<'_>,
) -> Result<Credential, ApiError> {
    let headers = request.headers();
    let wrong = matches!(
        judge_key(policy, headers),
        Err(key::Refusal::Wrong | key::Refusal::Expired)
    );
    if !wrong && signed_in(policy, headers, caller) {
        return Ok(Credential::Cookie);
    }
    key_or_cookie(policy, request, caller)?;
    Err(ApiError::sign_in_required())
}

/// Whether loopback trust lets in a request that presents no key and no
/// sign-in cookie: it is on, the request came from this
/// computer and its headers meet [`trust::keyless`]. Else the refusal with
/// S-3.2's message.
fn trusted(
    policy: &HttpPolicy,
    headers: &axum::http::HeaderMap,
    caller: Caller<'_>,
) -> Result<(), ApiError> {
    if !policy.trust_loopback {
        return Err(ApiError::missing_key());
    }
    if !caller.here {
        return Err(ApiError::keyless_refused(
            "An API key is required: the request did not come from this computer.",
        ));
    }
    // A listed website's origin is never the Gateway's own, so it never
    // meets these conditions.
    trust::keyless(headers, caller.own_host)
}

/// Admits a request that presents no key and no sign-in cookie on the
/// conditions of loopback trust ([`trusted`]), or else as
/// [`key_or_cookie`]. Any `Authorization` or `x-api-key` header counts as
/// presenting a key.
fn no_key(
    policy: &HttpPolicy,
    request: &Request,
    caller: Caller<'_>,
) -> Result<Credential, ApiError> {
    let headers = request.headers();
    let presented = headers.contains_key(AUTHORIZATION) || headers.contains_key(key::X_API_KEY);
    if presented || signed_in(policy, headers, caller) {
        return key_or_cookie(policy, request, caller);
    }
    trusted(policy, headers, caller).map(|()| Credential::Nothing)
}

/// Admits a request from this computer with no credential at all, whatever
/// `[server] trust_loopback` says; a key or the
/// sign-in cookie that it presents is judged as [`key_or_cookie`] judges
/// it, and a listed website must send the key.
fn keyless_here(
    policy: &HttpPolicy,
    request: &Request,
    caller: Caller<'_>,
) -> Result<Credential, ApiError> {
    let headers = request.headers();
    let presented = headers.contains_key(AUTHORIZATION) || headers.contains_key(key::X_API_KEY);
    if presented || caller.listed || signed_in(policy, headers, caller) {
        return key_or_cookie(policy, request, caller);
    }
    Ok(Credential::Nothing)
}

/// What the key a request presents is: the Gateway's, a named
/// key, or why it is refused.
fn judge_key(
    policy: &HttpPolicy,
    headers: &axum::http::HeaderMap,
) -> Result<Credential, key::Refusal> {
    key::check(headers, policy.key(), |presented| {
        policy.named_keys.judge(presented)
    })
}

/// Whether `headers` carry the sign-in cookie, as the page sends it;
/// never for a request from a listed website.
fn signed_in(policy: &HttpPolicy, headers: &axum::http::HeaderMap, caller: Caller<'_>) -> bool {
    !caller.listed
        && policy.session.admits(
            trust::fetch_site(headers),
            headers
                .get_all(axum::http::header::COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok()),
            policy.key(),
        )
}

/// Whether the request's peer is a loopback address, an IPv4 one written
/// as IPv6 (`::ffff:127.0.0.1`) included. A request whose peer is not
/// known is not.
fn from_this_computer(request: &Request) -> bool {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(peer)| peer.ip().to_canonical().is_loopback())
}

/// Whether the request names this computer: every `Host` header, and the
/// authority of an absolute request target, must be admitted, and there
/// must be at least one.
fn host_admitted(request: &Request, port: u16) -> bool {
    let mut named = false;
    if let Some(authority) = request.uri().authority() {
        named = true;
        if !host::admitted(authority.as_str().as_bytes(), port) {
            return false;
        }
    }
    for value in request.headers().get_all(HOST) {
        named = true;
        if !host::admitted(value.as_bytes(), port) {
            return false;
        }
    }
    named
}

#[cfg(test)]
#[path = "http-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "http-access-tests.rs"]
mod access_tests;

#[cfg(test)]
#[path = "http-origin-tests.rs"]
mod origin_tests;

#[cfg(test)]
#[path = "http-keyless-tests.rs"]
mod keyless_tests;

#[cfg(test)]
#[path = "http-routes-tests.rs"]
mod routes_tests;

#[cfg(test)]
#[path = "http-own-names-tests.rs"]
mod own_names_tests;

#[cfg(test)]
#[path = "http-public-tests.rs"]
mod public_tests;
