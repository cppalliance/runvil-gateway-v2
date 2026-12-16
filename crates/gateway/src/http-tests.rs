use super::AppState;
use super::HttpPolicy;
use super::PublicTunnelGuard;
use super::Served;
use super::error::json;
use super::registry::Access;
use super::registry::Found;
use super::registry::Params;
use super::registry::REFUSED_PATHS;
use super::registry::ROUTES;
use super::registry::Route;
use super::registry::Table;
use super::respond;
use crate::progress::Progress;
use crate::startup::stop::Stop;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use std::net::SocketAddr;
use std::sync::Arc;

pub(crate) fn gate(check_host: bool) -> AppState {
    gate_with(
        8081,
        check_host,
        true,
        Arc::new(gateway_secrets::NamedKeys::for_tests()),
    )
}

pub(crate) fn gate_with(
    port: u16,
    check_host: bool,
    trust_loopback: bool,
    named_keys: Arc<gateway_secrets::NamedKeys>,
) -> AppState {
    let models = crate::llama::models::Models::new([], 0);
    let library = Arc::new(
        crate::library::Library::new(std::path::PathBuf::new(), Vec::new(), models.clone())
            .unwrap(),
    );
    let tunnel = Arc::new(crate::tunnel::Tunnel::new(
        std::path::PathBuf::new(),
        Some("http://127.0.0.1:9".to_owned()),
    ));
    let policy = Arc::new(HttpPolicy::new(
        port,
        "the-key",
        named_keys,
        gateway_secrets::Session::for_tests(7),
        check_host,
        trust_loopback,
        super::body::BODY_LIMIT,
        super::sites::AllowList::default(),
        Arc::clone(&tunnel) as Arc<dyn PublicTunnelGuard>,
    ));
    AppState {
        policy,
        progress: Progress::new(),
        models: models.clone(),
        stop: Stop::new(),
        chat: crate::chat::Relay::new(crate::chat::Limits::from_seconds(5, 1200, 120)).unwrap(),
        system: Arc::new(gateway_platform::System::new(Vec::new())),
        library: Arc::clone(&library),
        hf: Arc::new(
            crate::hf::Hf::new(
                "http://127.0.0.1:9".to_owned(),
                gateway_hf::OwnToken::default(),
                std::path::PathBuf::new(),
            )
            .unwrap(),
        ),
        llama: Arc::new(crate::llama::manage::Manage::for_tests()),
        loads: Arc::new(crate::llama::loads::Loads::for_tests(
            models.clone(),
            Arc::clone(&library),
        )),
        downloads: Arc::new(crate::downloads::Downloads::for_tests(
            models,
            library,
            std::path::PathBuf::new(),
        )),
        profiles: Arc::new(crate::settings::profiles::Selection::new(
            &[],
            None,
            std::path::PathBuf::new(),
        )),
        view: Arc::new(crate::settings::view::View::new(std::path::Path::new(""))),
        log_level: gateway_platform::Level::default(),
        sheets: Arc::new(crate::download::sheet::Sheets::for_tests()),
        logs: Arc::new(gateway_platform::Logs::new(
            std::path::PathBuf::new(),
            gateway_platform::Secrets::default(),
            Arc::new(Vec::new),
        )),
        monitor: Arc::new(crate::log::monitor::Monitor::new(
            true,
            gateway_platform::Secrets::default(),
        )),
        speed: crate::llama::speed::Speed::new(10),
        tunnel,
        speech: Arc::new(crate::speech::Speech::default()),
    }
}

/// The answer to `request` from `state` through the real route table, as
/// the main listener gets it.
pub(crate) async fn call(state: &Arc<AppState>, request: Request) -> Response {
    let served = Served {
        policy: Arc::clone(&state.policy),
        state: Arc::clone(state),
        table: real_table(),
        listener: super::Listener::Main,
    };
    respond(&served, request).await
}

/// The table the Gateway builds from every signed-up route.
pub(super) fn real_table() -> Table {
    Table::build(ROUTES.iter(), REFUSED_PATHS.iter().copied()).unwrap()
}

pub(super) fn served(check_host: bool) -> Served {
    let state = Arc::new(gate(check_host));
    Served {
        policy: Arc::clone(&state.policy),
        state,
        table: real_table(),
        listener: super::Listener::Main,
    }
}

fn shutdown_from(peer: Option<&str>) -> Request {
    let mut request = Request::post("/shutdown")
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .body(Body::empty())
        .unwrap();
    if let Some(peer) = peer {
        let peer: SocketAddr = peer.parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
    }
    request
}

#[tokio::test]
async fn shutdown_refuses_a_peer_on_another_computer_before_the_key() {
    let served = served(false);
    for peer in [
        Some("192.168.1.20:5000"),
        Some("[2001:db8::1]:5000"),
        Some("[::ffff:192.168.1.20]:5000"),
        None,
    ] {
        let answer = respond(&served, shutdown_from(peer)).await;
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{peer:?}");
        assert!(!*served.state.stop.watch().borrow(), "{peer:?}");
    }
}

#[tokio::test]
async fn shutdown_from_this_computer_with_the_key_asks_for_the_stop() {
    for peer in ["127.0.0.1:5000", "[::1]:5000", "[::ffff:127.0.0.1]:5000"] {
        let served = served(true);
        let answer = respond(&served, shutdown_from(Some(peer))).await;
        assert_eq!(answer.status(), StatusCode::ACCEPTED, "{peer}");
        assert!(*served.state.stop.watch().borrow(), "{peer}");
    }
}

#[test]
fn s4_17_unknown_paths_are_not_found_and_other_methods_not_allowed() {
    let table = real_table();
    assert!(matches!(table.find("GET", "/nope"), Found::Missing));
    assert!(matches!(table.find("GET", "/admin/nope"), Found::Missing));
    assert!(matches!(table.find("GET", "/Health"), Found::Missing));
    // `/v1/models/` is the list too (S-9.1); a path one letter off is not.
    assert!(matches!(table.find("GET", "/v1/model"), Found::Missing));
    let Found::MethodNotAllowed(methods) = table.find("POST", "/v1/models") else {
        panic!("POST /v1/models was not refused as a method");
    };
    assert_eq!(methods, ["GET"]);
    let Found::MethodNotAllowed(methods) = table.find("GET", "/shutdown") else {
        panic!("GET /shutdown was not refused as a method");
    };
    assert_eq!(methods, ["POST"]);
}

#[test]
fn s4_16_llama_server_paths_are_not_found_whatever_the_method() {
    let table = real_table();
    for (method, path) in [
        ("POST", "/health"),
        ("HEAD", "/health"),
        ("POST", "/completion"),
        ("GET", "/tokenize"),
        ("POST", "/slots/0"),
        ("GET", "/slots//0"),
        ("GET", "/Props/"),
        ("GET", "/v1/chat/completions/control"),
    ] {
        assert!(
            matches!(table.find(method, path), Found::Missing),
            "{method} {path}"
        );
    }
    assert!(matches!(table.find("GET", "/health"), Found::Route(..)));
}

static NAMED: [Route; 1] = [Route {
    method: "GET",
    pattern: "/things/{owner}/{*rest}",
    access: Access::Open,
    scope: gateway_secrets::Scope::None,
    handler: echo,
    lists_problems: false,
    doc: super::registry::operation::FOR_TESTS,
}];

/// Answers with the request's named pieces `owner` and `rest`.
fn echo(_: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let params = request.extensions().get::<Params>();
        let piece = |name| params.and_then(|params| params.get(name)).unwrap_or("?");
        let body = format!("{}|{}", piece("owner"), piece("rest"));
        json(StatusCode::OK, body.into_bytes())
    })
}

#[tokio::test]
async fn r25_named_pieces_reach_the_handler_in_the_request_extensions() {
    let state = Arc::new(gate(false));
    let served = Served {
        policy: Arc::clone(&state.policy),
        state,
        table: Table::build(NAMED.iter(), []).unwrap(),
        listener: super::Listener::Main,
    };
    let request = Request::get("/things/ann/a/b%20c")
        .body(Body::empty())
        .unwrap();
    let answer = respond(&served, request).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let body = axum::body::to_bytes(answer.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(&body[..], b"ann|a/b%20c");
}

/// `method path` from this computer with `headers` (a `Host` naming this
/// computer unless `headers` has one).
fn from_here(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::builder().method(method).uri(path);
    if !headers.iter().any(|(name, _)| *name == "host") {
        builder = builder.header("host", "127.0.0.1:8081");
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

#[tokio::test]
async fn s3_20_every_answer_carries_the_security_headers_once() {
    let served = served(true);
    served
        .state
        .allowed_sites()
        .set(&["http://app.example".to_owned()]);
    let bearer = ("authorization", "Bearer the-key");
    let samples = [
        ("GET", "/health", vec![], StatusCode::OK),
        ("GET", "/v1/models", vec![bearer], StatusCode::OK),
        ("GET", "/admin/status", vec![], StatusCode::UNAUTHORIZED),
        ("GET", "/nope", vec![], StatusCode::NOT_FOUND),
        (
            "DELETE",
            "/v1/models",
            vec![],
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (
            "OPTIONS",
            "/v1/models",
            vec![],
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (
            "GET",
            "/health",
            vec![("host", "evil.example:8081")],
            StatusCode::FORBIDDEN,
        ),
        (
            "GET",
            "/v1/models",
            vec![bearer, ("origin", "http://evil.example")],
            StatusCode::FORBIDDEN,
        ),
        (
            "OPTIONS",
            "/v1/models",
            vec![("origin", "http://app.example")],
            StatusCode::NO_CONTENT,
        ),
        ("GET", "/config/", vec![], StatusCode::OK),
        ("GET", "/config/app.js", vec![], StatusCode::OK),
        ("GET", "/auth?key=the-key", vec![], StatusCode::FOUND),
        // An event stream, which never ends by itself (C-7.4).
        ("GET", "/admin/progress", vec![bearer], StatusCode::OK),
    ];
    for (method, path, headers, status) in samples {
        let answer = respond(&served, from_here(method, path, &headers)).await;
        assert_eq!(answer.status(), status, "{method} {path} {headers:?}");
        for (name, value) in [
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "no-referrer"),
            ("x-frame-options", "DENY"),
            (
                "permissions-policy",
                "camera=(), microphone=(), geolocation=()",
            ),
        ] {
            let found: Vec<_> = answer.headers().get_all(name).iter().collect();
            assert_eq!(found, [value], "{method} {path} {name}");
        }
    }
}

static CROSS_SITE: [Route; 1] = [Route {
    method: "GET",
    pattern: "/relayed",
    access: Access::Open,
    scope: gateway_secrets::Scope::None,
    handler: cross_site,
    lists_problems: false,
    doc: super::registry::operation::FOR_TESTS,
}];

/// Answers as a model server or provider might: with its own cross-site
/// permissions.
fn cross_site(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let mut answer = json(StatusCode::OK, b"{}".to_vec());
        for (name, value) in [
            ("access-control-allow-origin", "*"),
            ("access-control-allow-credentials", "true"),
            ("access-control-allow-methods", "GET, POST"),
            ("access-control-expose-headers", "x-secret"),
        ] {
            answer
                .headers_mut()
                .insert(name, axum::http::HeaderValue::from_static(value));
        }
        answer
    })
}

/// The `Access-Control-*` headers of `answer`.
fn cross_site_headers(answer: &Response) -> Vec<(String, String)> {
    answer
        .headers()
        .iter()
        .filter(|(name, _)| name.as_str().starts_with("access-control-"))
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                value.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn s3_12_a_route_s_own_cross_site_headers_are_never_passed_on() {
    let state = Arc::new(gate(true));
    let served = Served {
        policy: Arc::clone(&state.policy),
        state,
        table: Table::build(CROSS_SITE.iter(), []).unwrap(),
        listener: super::Listener::Main,
    };
    served
        .state
        .allowed_sites()
        .set(&["http://app.example".to_owned()]);
    // No website, or the Gateway's own address: none at all.
    for headers in [vec![], vec![("origin", "http://127.0.0.1:8081")]] {
        let answer = respond(&served, from_here("GET", "/relayed", &headers)).await;
        assert_eq!(answer.status(), StatusCode::OK, "{headers:?}");
        assert!(
            cross_site_headers(&answer).is_empty(),
            "{headers:?}: {:?}",
            answer.headers()
        );
    }
    // A listed website: only its own origin, never the route's others.
    let listed = [("origin", "http://app.example")];
    let answer = respond(&served, from_here("GET", "/relayed", &listed)).await;
    assert_eq!(
        cross_site_headers(&answer),
        [(
            "access-control-allow-origin".to_owned(),
            "http://app.example".to_owned()
        )]
    );
}

#[tokio::test]
async fn s3_12_options_is_405_without_cross_site_headers_unless_a_listed_preflight() {
    let served = served(true);
    served
        .state
        .allowed_sites()
        .set(&["http://app.example".to_owned()]);
    for headers in [
        vec![],
        vec![("origin", "http://evil.example")],
        vec![("origin", "http://127.0.0.1:8081")],
        vec![("authorization", "Bearer the-key")],
        vec![("access-control-request-method", "POST")],
    ] {
        for path in ["/v1/models", "/v1/chat/completions", "/admin/status"] {
            let answer = respond(&served, from_here("OPTIONS", path, &headers)).await;
            assert_eq!(
                answer.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "{path} {headers:?}"
            );
            assert!(
                cross_site_headers(&answer).is_empty(),
                "{path} {headers:?}: {:?}",
                answer.headers()
            );
        }
    }
    let listed = [("origin", "http://app.example")];
    let answer = respond(&served, from_here("OPTIONS", "/v1/models", &listed)).await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        answer.headers()["access-control-allow-origin"],
        "http://app.example"
    );
}

#[test]
fn r25_a_route_table_that_cannot_be_built_is_a_start_up_error() {
    static TWICE: [Route; 2] = [NAMED[0], NAMED[0]];
    let refusal = Table::build(TWICE.iter(), []).unwrap_err();
    let error = crate::startup::StartError::from(refusal);
    assert_eq!(
        gateway_platform::causes(&error),
        "the route table cannot be built: the route GET /things/{owner}/{*rest} is signed up twice"
    );
}
