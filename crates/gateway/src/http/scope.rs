//! The scope check: after the key check, a named key whose scope
//! is below its route's ([`Scope`]) is refused with 403
//! `api_key_scope_refused` before the route runs, so nothing changes. The
//! Gateway's own key and the sign-in cookie are `admin`; a request
//! let in with no credential passes (its route needs none). A staging
//! write asked as a dry run (`?dry_run=true`, E-1.4) needs only `read`:
//! only a route that takes one ([`Route::takes_dry_run`]); the revert,
//! which takes none, stays `stage`.

use gateway_secrets::Scope;

use super::error::ApiError;
use super::registry::{Credential, Route};

/// Whether `credential` may call `route` with the query `query`.
///
/// # Errors
///
/// E-1.18's 403, naming the key's scope and the route asked for (its
/// method and pattern).
pub(crate) fn check(route: &Route, credential: Credential, query: &str) -> Result<(), ApiError> {
    let have = match credential {
        Credential::Key | Credential::Cookie => Scope::Admin,
        Credential::NamedKey(_, scope) => scope,
        Credential::Nothing => return Ok(()),
    };
    let needed = match route.scope {
        Scope::Stage if route.takes_dry_run() && dry_run(query) => Scope::Read,
        needed => needed,
    };
    if have >= needed {
        return Ok(());
    }
    Err(ApiError::scope_refused(
        have.name(),
        &format!("{} {}", route.method, route.pattern),
    ))
}

/// Whether `query` asks for a dry run as the staging routes read it: its
/// first field named `dry_run` is `true`. A query with a field name
/// written with `%` or `+` is never taken for one (its name could read as
/// `dry_run` once decoded), so the gate never sees a dry run where the
/// route sees a write.
fn dry_run(query: &str) -> bool {
    let mut first = None;
    for field in query.split('&') {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        if name.contains(['%', '+']) {
            return false;
        }
        if name == "dry_run" && first.is_none() {
            first = Some(value);
        }
    }
    first == Some("true")
}

#[cfg(test)]
mod tests {
    use super::{Credential, Route, Scope, check};
    use crate::http::registry::operation::{FOR_TESTS, Operation, Parameter, schema};
    use crate::http::registry::{Access, now};
    use gateway_secrets::KeyId;

    /// A route that takes `?dry_run=`, as the staging writes do.
    const DRY_RUN: Operation = Operation {
        query: &[Parameter {
            name: "dry_run",
            description: "A dry run.",
            required: false,
            schema: schema::<bool>,
            example: "true",
        }],
        ..FOR_TESTS
    };

    fn nothing(
        _: std::sync::Arc<crate::http::AppState>,
        _: axum::extract::Request,
    ) -> futures_util::future::BoxFuture<'static, axum::response::Response> {
        now(crate::http::error::bare(axum::http::StatusCode::NO_CONTENT))
    }

    const fn route(method: &'static str, scope: Scope) -> Route {
        Route {
            method,
            pattern: "/admin/thing",
            access: Access::ThisComputerKeyOrCookie,
            scope,
            handler: nothing,
            lists_problems: true,
            doc: DRY_RUN,
        }
    }

    fn named(scope: Scope) -> Credential {
        Credential::NamedKey(KeyId::parse("0123456789abcdef").unwrap(), scope)
    }

    #[test]
    fn e1_18_a_key_below_the_route_s_scope_is_refused_before_it_runs() {
        let scopes = [Scope::None, Scope::Read, Scope::Stage, Scope::Admin];
        for needed in scopes {
            let route = route("PUT", needed);
            for have in [Scope::Read, Scope::Stage, Scope::Admin] {
                let found = check(&route, named(have), "");
                assert_eq!(found.is_ok(), have >= needed, "{have:?} {needed:?}");
                if let Err(refused) = found {
                    assert_eq!(refused.status(), axum::http::StatusCode::FORBIDDEN);
                    assert_eq!(refused.code(), "api_key_scope_refused");
                    let object = refused.object();
                    assert_eq!(object["type"], "authentication_error");
                    assert_eq!(
                        object["message"],
                        format!(
                            "This API key's scope ({}) does not allow this: PUT /admin/thing.",
                            have.name()
                        )
                    );
                }
            }
            // The Gateway's key and the cookie are admin; no credential is
            // the route's own matter.
            for credential in [Credential::Key, Credential::Cookie, Credential::Nothing] {
                assert!(check(&route, credential, "").is_ok(), "{credential:?}");
            }
        }
    }

    #[test]
    fn e1_18_e1_4_a_dry_run_of_a_staging_write_needs_only_read() {
        let stage = route("PUT", Scope::Stage);
        let read = named(Scope::Read);
        assert!(check(&stage, read, "dry_run=true").is_ok());
        assert!(check(&stage, read, "revision=x&dry_run=true").is_ok());
        for query in [
            "",
            "dry_run=false",
            "dry_run=1",
            "dry_run",
            "dry_run=%74rue",
            // The route reads the first one; a name written encoded could
            // read as dry_run.
            "dry_run=false&dry_run=true",
            "dry%5Frun=false&dry_run=true",
            "dry_run=true&x+y=1",
        ] {
            assert!(check(&stage, read, query).is_err(), "{query}");
        }
        // Only a route that takes a dry run: the revert, which takes none,
        // stays stage.
        let revert = Route {
            doc: FOR_TESTS,
            ..route("POST", Scope::Stage)
        };
        assert!(check(&revert, read, "dry_run=true").is_err());
        assert!(check(&revert, named(Scope::Stage), "dry_run=true").is_ok());
        // Only staging writes: an apply asked as a dry run is still admin.
        let admin = route("POST", Scope::Admin);
        assert!(check(&admin, read, "dry_run=true").is_err());
        assert!(check(&admin, named(Scope::Stage), "dry_run=true").is_err());
    }
}
