//! The route registry: each area of the Gateway signs up its own
//! routes in its own `routes.rs`, and no file lists them all.
//!
//! An area signs up a route with
//! `#[distributed_slice(ROUTES)] static NAME: Route = Route { … };`, its
//! description ([`Operation`]) included, and
//! llama-server's own paths, which the Gateway refuses, with
//! `#[distributed_slice(REFUSED_PATHS)]`. The linker gathers both slices;
//! [`Table::build`] turns them into the lookup table once, at start, and
//! refuses two routes that one request could reach.

pub(crate) mod operation;
mod pattern;

use std::fmt;
use std::sync::Arc;

use axum::extract::Request;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;

use super::AppState;
pub(crate) use operation::Operation;
use pattern::Segment;

/// Who may call a route. "This computer" means a loopback peer; a peer
/// elsewhere gets a bare 403 before any key is looked at.
/// The sign-in cookie counts in place of the key on every route, but only
/// on requests whose `Sec-Fetch-Site` is `same-origin` or `none`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// Anyone the `Host` check admits; no key.
    Open,
    /// Callers with the key or the sign-in cookie.
    KeyOrCookie,
    /// Callers with the key or the sign-in cookie; a program on this
    /// computer may also come with neither, on the conditions of loopback
    /// trust: the model-round routes (local models only),
    /// the model lists and web search.
    KeyOrLoopbackTrust,
    /// Callers on this computer with the key or the sign-in cookie.
    ThisComputerKeyOrCookie,
    /// Callers on this computer with the Settings page's sign-in cookie
    /// only: the key alone is refused with 403 `sign_in_required`, and
    /// loopback trust never lets a request in. The log routes and
    /// the request monitor.
    ThisComputerCookieOnly,
    /// Callers on this computer; with no key at all, a program there is
    /// let in on the conditions of loopback trust, else it
    /// needs the key or the sign-in cookie. The page's files.
    ThisComputerNoKey,
    /// Callers on this computer, with no credential needed whatever
    /// `[server] trust_loopback` says (the identity proof, S-3.17; the
    /// owner's decision 619): a key or the sign-in cookie that is presented
    /// is judged as on every route, and a website on the allow-list must
    /// send the key.
    ThisComputerKeyless,
    /// Callers on this computer; the route checks what it needs itself and
    /// the headers' keys are not looked at (the sign-in link's `?key=`,
    /// C-8.3, C-10.1).
    ThisComputerRouteChecks,
}

impl Access {
    /// Whether a route with this access is for this computer only.
    pub(crate) const fn for_this_computer_only(self) -> bool {
        matches!(
            self,
            Self::ThisComputerKeyOrCookie
                | Self::ThisComputerCookieOnly
                | Self::ThisComputerNoKey
                | Self::ThisComputerKeyless
                | Self::ThisComputerRouteChecks
        )
    }
}

/// What let a request in; in the request's extensions when its handler is
/// called, so a route can tell the sign-in cookie from the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Credential {
    /// The Gateway's key, as a bearer header or `x-api-key`.
    Key,
    /// A named key, with its id and scope, the same way.
    NamedKey(gateway_secrets::KeyId, gateway_secrets::Scope),
    /// The sign-in cookie.
    Cookie,
    /// Nothing: an open route, loopback trust or a route that
    /// checks for itself.
    Nothing,
}

/// The code that answers a route: the Gateway's state and the request, with
/// the pattern's named pieces in its extensions ([`Params`]).
pub(in crate::http) type Handler = fn(Arc<AppState>, Request) -> BoxFuture<'static, Response>;

/// One route.
#[derive(Clone, Copy)]
pub(crate) struct Route {
    /// The method, such as `GET`.
    pub(crate) method: &'static str,
    /// The path pattern: `/` then segments, each literal text, a `{name}`
    /// (one segment that is not empty) or, last only, a `{*name}` (the rest
    /// of the path, not empty). Letter case counts. Named pieces are passed
    /// as they appear in the path, not decoded.
    pub(crate) pattern: &'static str,
    /// Who may call it.
    pub(crate) access: Access,
    /// The lowest scope of key that may call it.
    pub(crate) scope: gateway_secrets::Scope,
    /// The code that answers it.
    pub(crate) handler: Handler,
    /// Whether every 4xx it answers, the key and cross-site refusals
    /// included, lists its problems: the routes of
    /// ENHANCEMENTS.md section 1. Others keep the contract's envelope alone.
    pub(crate) lists_problems: bool,
    /// Its description in the OpenAPI document.
    pub(crate) doc: Operation,
}

impl Route {
    /// Whether it takes `?dry_run=`: its description lists the
    /// parameter, as the staging writes' do; the revert and the apply do
    /// not.
    pub(crate) fn takes_dry_run(&self) -> bool {
        self.doc
            .query
            .iter()
            .any(|parameter| parameter.name == "dry_run")
    }
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route")
            .field("method", &self.method)
            .field("pattern", &self.pattern)
            .field("access", &self.access)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// Every route the Gateway serves, each signed up by its own area.
#[distributed_slice]
pub(crate) static ROUTES: [Route];

/// Paths the Gateway refuses with 404 whatever the method, unless a route
/// serves them with the request's method. Each entry is a list of
/// patterns written without the `/` at either end and in lower case; a
/// request's path is compared with its `/`s at both ends removed and in
/// lower case.
#[distributed_slice]
pub(crate) static REFUSED_PATHS: [&'static [&'static str]];

/// A route's named pieces, from its pattern; in the request's extensions
/// when its handler is called.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Params(Vec<(&'static str, String)>);

impl Params {
    /// The piece named `name`, as it appears in the path.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The piece named `name` decoded per RFC 3986 (`%XX` hex bytes, `+`
    /// preserved literally), or `None` if `name` is absent or not valid UTF-8.
    pub(crate) fn decoded(&self, name: &str) -> Option<String> {
        self.get(name).and_then(gateway_platform::percent_decode)
    }
}

/// An answer that is ready at once, as a handler's future.
pub(crate) fn now(response: Response) -> BoxFuture<'static, Response> {
    Box::pin(std::future::ready(response))
}

/// Why the table could not be built: the problems found, each a sentence.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the route table cannot be built: {}", .0.join("; "))]
pub(crate) struct TableError(pub(crate) Vec<String>);

/// A route with its pattern's segments.
#[derive(Debug)]
struct Entry {
    route: &'static Route,
    segments: Vec<Segment>,
}

/// The lookup table, built once at start.
#[derive(Debug)]
pub(crate) struct Table {
    routes: Vec<Entry>,
    refused: Vec<Vec<Segment>>,
}

/// What a request's method and path lead to.
#[derive(Debug)]
pub(crate) enum Found {
    /// The route that serves it, with its named pieces.
    Route(&'static Route, Params),
    /// No route: 404 `route_not_found`.
    Missing,
    /// The path is served with these other methods, in name order: 405.
    MethodNotAllowed(Vec<&'static str>),
}

impl Table {
    /// The table of `routes` and `refused`. Every pattern must be valid, and
    /// no two routes with the same method may match the same path (the
    /// same pattern twice included).
    pub(crate) fn build(
        routes: impl IntoIterator<Item = &'static Route>,
        refused: impl IntoIterator<Item = &'static [&'static str]>,
    ) -> Result<Self, TableError> {
        let mut problems = Vec::new();
        let mut entries: Vec<Entry> = Vec::new();
        for route in routes {
            if route.method.is_empty() || !route.method.bytes().all(|b| b.is_ascii_uppercase()) {
                problems.push(format!(
                    "the route {} {} has a method that is not upper-case letters",
                    route.method, route.pattern
                ));
            }
            let segments = match pattern::parse(route.pattern) {
                Ok(segments) => segments,
                Err(problem) => {
                    problems.push(problem);
                    continue;
                }
            };
            for other in entries.iter().filter(|e| e.route.method == route.method) {
                if other.route.pattern == route.pattern {
                    problems.push(format!(
                        "the route {} {} is signed up twice",
                        route.method, route.pattern
                    ));
                } else if pattern::overlap(&other.segments, &segments) {
                    problems.push(format!(
                        "the routes {method} {} and {method} {} overlap: one request could reach both",
                        other.route.pattern,
                        route.pattern,
                        method = route.method
                    ));
                }
            }
            entries.push(Entry { route, segments });
        }
        let mut refused_segments = Vec::new();
        for path in refused.into_iter().flatten() {
            match pattern::parse_after(path, path) {
                Ok(segments) => refused_segments.push(segments),
                Err(problem) => problems.push(format!("refused path: {problem}")),
            }
        }
        if problems.is_empty() {
            entries.sort_by(|a, b| {
                (a.route.pattern, a.route.method).cmp(&(b.route.pattern, b.route.method))
            });
            Ok(Self {
                routes: entries,
                refused: refused_segments,
            })
        } else {
            Err(TableError(problems))
        }
    }

    /// Every route, in pattern then method order.
    #[cfg(test)]
    pub(crate) fn routes(&self) -> impl Iterator<Item = &'static Route> + '_ {
        self.routes.iter().map(|entry| entry.route)
    }

    /// Finds the route for `method` and `path`. A refused path
    /// that no route serves with `method` is not found, even when
    /// it is served with another method.
    pub(crate) fn find(&self, method: &str, path: &str) -> Found {
        let mut methods = Vec::new();
        for entry in &self.routes {
            if let Some(found) = pattern::matches(&entry.segments, path) {
                if entry.route.method == method {
                    return Found::Route(entry.route, Params(found));
                }
                methods.push(entry.route.method);
            }
        }
        if methods.is_empty() || self.is_refused(path) {
            return Found::Missing;
        }
        methods.sort_unstable();
        methods.dedup();
        Found::MethodNotAllowed(methods)
    }

    /// Whether `path` is a refused path.
    fn is_refused(&self, path: &str) -> bool {
        let path = format!("/{}", path.trim_matches('/').to_ascii_lowercase());
        self.refused
            .iter()
            .any(|segments| pattern::matches(segments, &path).is_some())
    }
}

#[cfg(test)]
#[path = "registry-tests.rs"]
mod tests;
