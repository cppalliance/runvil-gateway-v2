use super::Access;
use super::Found;
use super::Params;
use super::Route;
use super::Table;
use super::TableError;
use super::now;
use crate::http::AppState;
use crate::http::error::bare;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use std::sync::Arc;
fn nothing(_: Arc<AppState>, _: Request) -> BoxFuture<'static, Response> {
    now(bare(StatusCode::NO_CONTENT))
}

/// Routes made for one test; they live as long as the test program.
fn routes(list: &[(&'static str, &'static str)]) -> &'static [Route] {
    let made: Vec<Route> = list
        .iter()
        .map(|&(method, pattern)| Route {
            method,
            pattern,
            access: Access::KeyOrCookie,
            scope: gateway_secrets::Scope::Read,
            handler: nothing,
            lists_problems: false,
            doc: super::operation::FOR_TESTS,
        })
        .collect();
    Vec::leak(made)
}

fn table(list: &[(&'static str, &'static str)]) -> Table {
    Table::build(routes(list), []).unwrap()
}

fn refusal(list: &[(&'static str, &'static str)]) -> String {
    Table::build(routes(list), []).unwrap_err().to_string()
}

fn params(found: Found) -> Vec<(&'static str, String)> {
    match found {
        Found::Route(_, Params(pieces)) => pieces,
        other => panic!("not found: {other:?}"),
    }
}

#[test]
fn r25_the_same_method_and_pattern_twice_is_refused_with_a_clear_message() {
    assert_eq!(
        refusal(&[("GET", "/health"), ("POST", "/health"), ("GET", "/health")]),
        "the route table cannot be built: the route GET /health is signed up twice"
    );
}

#[test]
fn r25_overlapping_patterns_for_one_method_are_refused() {
    for (a, b) in [
        ("/models/{name}", "/models/qwen"),
        ("/models/{name}", "/models/{other}"),
        ("/hf/{*rest}", "/hf/{owner}/{name}"),
        ("/hf/{*rest}", "/hf/a/{*more}"),
        ("/{*all}", "/health"),
        ("/config/{*rest}", "/config/x/"),
        ("/a/{x}/c", "/a/b/{y}"),
    ] {
        let message = refusal(&[("GET", a), ("GET", b)]);
        assert_eq!(
            message,
            format!(
                "the route table cannot be built: the routes GET {a} and GET {b} overlap: one request could reach both"
            )
        );
    }
}

#[test]
fn r25_patterns_that_no_one_path_matches_together_are_accepted() {
    for (a, b) in [
        ("/models/{name}", "/models"),
        ("/models/{name}", "/models/"),
        ("/models/{name}", "/models/{name}/readme"),
        ("/config/{*rest}", "/config"),
        ("/config/{*rest}", "/config/"),
        ("/a/{x}/c", "/a/b/d"),
        ("/health", "/Health"),
    ] {
        let built = Table::build(routes(&[("GET", a), ("GET", b)]), []);
        assert!(built.is_ok(), "{a} and {b}: {built:?}");
    }
    assert!(Table::build(routes(&[("GET", "/x/{a}"), ("POST", "/x/b")]), []).is_ok());
}

#[test]
fn r25_bad_patterns_and_methods_are_refused() {
    for (method, pattern, problem) in [
        (
            "GET",
            "health",
            "the pattern `health` does not start with `/`",
        ),
        (
            "GET",
            "/a/{*rest}/b",
            "the pattern `/a/{*rest}/b` has a `{*…}` segment that is not last",
        ),
        ("GET", "/a/{}", "the pattern `/a/{}` has a bad name"),
        ("GET", "/a/{*}", "the pattern `/a/{*}` has a bad name"),
        (
            "GET",
            "/a/b{c}",
            "the pattern `/a/b{c}` has `{` or `}` inside a segment",
        ),
        (
            "GET",
            "/a/{x}/{x}",
            "the pattern `/a/{x}/{x}` uses a name twice",
        ),
        (
            "get",
            "/a",
            "the route get /a has a method that is not upper-case letters",
        ),
    ] {
        assert_eq!(
            refusal(&[(method, pattern)]),
            format!("the route table cannot be built: {problem}")
        );
    }
    let error = Table::build(routes(&[]), [&["slots/{*}"][..]]).unwrap_err();
    assert_eq!(
        error,
        TableError(vec![
            "refused path: the pattern `slots/{*}` has a bad name".to_owned()
        ])
    );
}

#[test]
fn r25_every_problem_is_named() {
    let message = refusal(&[("GET", "/a"), ("GET", "/a"), ("GET", "b")]);
    assert_eq!(
        message,
        "the route table cannot be built: the route GET /a is signed up twice; the pattern `b` does not start with `/`"
    );
}

#[test]
fn r25_named_pieces_and_the_rest_match() {
    let table = table(&[
        ("GET", "/hf/model/{owner}/{name}/readme"),
        ("GET", "/config/{*rest}"),
        ("GET", "/config"),
        ("GET", "/config/"),
    ]);
    assert_eq!(
        params(table.find("GET", "/hf/model/Qwen/Qwen3-4B/readme")),
        [
            ("owner", "Qwen".to_owned()),
            ("name", "Qwen3-4B".to_owned())
        ]
    );
    assert_eq!(
        params(table.find("GET", "/config/icons/a.png")),
        [("rest", "icons/a.png".to_owned())]
    );
    assert_eq!(params(table.find("GET", "/config/")), []);
    assert_eq!(params(table.find("GET", "/config")), []);
    for path in [
        "/hf/model/Qwen//readme",
        "/hf/model/Qwen/Qwen3-4B",
        "/hf/model/Qwen/Qwen3-4B/readme/",
        "/hf/model/Qwen/a/b/readme",
        "/configs/x",
        "",
    ] {
        assert!(matches!(table.find("GET", path), Found::Missing), "{path}");
    }
}

#[test]
fn r25_a_path_served_with_other_methods_is_not_allowed_and_lists_them() {
    let table = table(&[
        ("POST", "/items/{id}"),
        ("DELETE", "/items/{id}"),
        ("GET", "/items/new"),
    ]);
    let Found::MethodNotAllowed(methods) = table.find("PUT", "/items/7") else {
        panic!("PUT /items/7 was not refused as a method");
    };
    assert_eq!(methods, ["DELETE", "POST"]);
    let Found::MethodNotAllowed(methods) = table.find("PUT", "/items/new") else {
        panic!("PUT /items/new was not refused as a method");
    };
    assert_eq!(methods, ["DELETE", "GET", "POST"]);
    assert!(matches!(table.find("GET", "/items/new"), Found::Route(..)));
    assert!(matches!(table.find("GET", "/items"), Found::Missing));
}

#[test]
fn r25_s4_16_refused_paths_are_not_found_unless_served_with_the_method() {
    let refused: &[&str] = &["health", "slots", "slots/{*rest}", "v1/health"];
    let table = Table::build(
        routes(&[
            ("GET", "/health"),
            ("GET", "/slots/{id}"),
            ("GET", "/other"),
        ]),
        [refused],
    )
    .unwrap();
    assert!(matches!(table.find("GET", "/health"), Found::Route(..)));
    assert!(matches!(table.find("GET", "/slots/3"), Found::Route(..)));
    for (method, path) in [
        ("POST", "/health"),
        ("POST", "/HEALTH/"),
        ("POST", "/slots/3"),
        ("GET", "/slots"),
        ("GET", "/V1/Health"),
    ] {
        assert!(
            matches!(table.find(method, path), Found::Missing),
            "{method} {path}"
        );
    }
    assert!(matches!(
        table.find("POST", "/other"),
        Found::MethodNotAllowed(_)
    ));
}

/// The serving routes that answer a model request, which a `read` key may
/// use (E-1.18); a new one is listed here by hand.
const MODEL_REQUESTS: [&str; 9] = [
    "/v1/chat/completions",
    "/v1/chat/completions/count_tokens",
    "/v1/completions",
    "/v1/embeddings",
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/v1/rerank",
    "/v1/responses",
    "/v1/tools/web_search",
];

/// The scope E-1.18's table gives a route.
fn e1_18_scope(route: &Route) -> gateway_secrets::Scope {
    use super::operation::Applies;
    use gateway_secrets::Scope;
    // The checks that change nothing (E-1.18's `read` row).
    const CHECKS: [&str; 5] = [
        "/admin/validate-model",
        "/admin/estimate-memory",
        "/admin/validate-chat-template",
        "/admin/library/remove-preview",
        "/admin/hf/token/validate",
    ];
    let keyless = matches!(
        route.access,
        Access::Open
            | Access::ThisComputerRouteChecks
            | Access::ThisComputerNoKey
            | Access::KeyOrLoopbackTrust
            | Access::ThisComputerKeyless
    );
    // The secret routes are admin only (E-3.5).
    let secret =
        route.pattern.starts_with("/admin/secrets") || route.pattern.starts_with("/admin/hf/token");
    if keyless {
        Scope::None
    } else if route.access == Access::ThisComputerCookieOnly
        || route.pattern.starts_with("/admin/api-keys")
    {
        Scope::Admin
    } else if matches!(route.method, "GET" | "HEAD")
        || (route.method == "POST" && MODEL_REQUESTS.contains(&route.pattern))
        || (route.method == "POST" && CHECKS.contains(&route.pattern))
    {
        Scope::Read
    } else if (route.doc.marks.applies == Applies::Staged && !secret)
        || (route.method, route.pattern) == ("POST", "/admin/config-revert")
    {
        Scope::Stage
    } else {
        Scope::Admin
    }
}

#[test]
fn e1_18_e2_2_every_route_s_scope_is_the_one_e1_18_gives() {
    use super::ROUTES;
    use gateway_secrets::Scope;
    let mut wrong = Vec::new();
    for route in ROUTES {
        if route.scope != e1_18_scope(route) {
            wrong.push(format!(
                "{} {}: {:?}, not {:?}",
                route.method,
                route.pattern,
                route.scope,
                e1_18_scope(route)
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let scope_of = |method: &str, pattern: &str| {
        ROUTES
            .iter()
            .find(|route| route.method == method && route.pattern == pattern)
            .map(|route| route.scope)
    };
    // A few by name, as E-1.16 to E-1.19 say.
    for (method, pattern, scope) in [
        ("POST", "/admin/config-apply", Scope::Admin),
        ("GET", "/admin/api-keys", Scope::Admin),
        ("GET", "/admin/config-log", Scope::Read),
        ("PUT", "/admin/config", Scope::Stage),
        ("POST", "/admin/endpoints/{id}", Scope::Stage),
        ("PUT", "/admin/secrets/{name}", Scope::Admin),
        ("POST", "/admin/identity", Scope::None),
        ("GET", "/admin/logs", Scope::Admin),
        ("POST", "/admin/load-model", Scope::Admin),
    ] {
        assert_eq!(scope_of(method, pattern), Some(scope), "{method} {pattern}");
    }
}

#[test]
fn e1_18_e1_4_every_staging_write_but_the_revert_takes_a_dry_run() {
    use super::ROUTES;
    use gateway_secrets::Scope;
    for route in ROUTES {
        let revert = (route.method, route.pattern) == ("POST", "/admin/config-revert");
        if route.scope == Scope::Stage {
            assert_eq!(
                route.takes_dry_run(),
                !revert,
                "{} {}",
                route.method,
                route.pattern
            );
        }
    }
}

#[test]
fn params_decoded_preserves_plus_and_decodes_rfc3986_bytes() {
    let table = table(&[("GET", "/items/{name}")]);
    let Found::Route(_, params) = table.find("GET", "/items/qwen%2B3%2F4b") else {
        panic!("expected route match");
    };
    assert_eq!(params.get("name"), Some("qwen%2B3%2F4b"));
    assert_eq!(params.decoded("name").as_deref(), Some("qwen+3/4b"));

    let Found::Route(_, literal_plus) = table.find("GET", "/items/c++20%20model") else {
        panic!("expected route match");
    };
    assert_eq!(literal_plus.decoded("name").as_deref(), Some("c++20 model"));

    let Found::Route(_, bad_utf8) = table.find("GET", "/items/%FF") else {
        panic!("expected route match");
    };
    assert_eq!(bad_utf8.decoded("name"), None);
    assert_eq!(bad_utf8.decoded("missing"), None);
}
