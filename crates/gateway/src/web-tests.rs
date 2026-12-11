use super::CONTENT_SECURITY_POLICY;
use super::FILES;
use super::INDEX;
use super::PERMISSIONS_POLICY;
use super::answer;
use super::find;
use super::found;
use axum::http::StatusCode;
#[test]
fn the_built_page_is_packed_in_sorted_with_content_types() {
    let names: Vec<_> = FILES.iter().map(|file| file.name).collect();
    for name in [
        "app.css",
        "app.js",
        "icons/runvil-icon.png",
        "icons/runvil-icon@2x.png",
        "index.html",
    ] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    for (name, kind) in [
        ("index.html", "text/html; charset=utf-8"),
        ("app.js", "text/javascript; charset=utf-8"),
        ("app.css", "text/css; charset=utf-8"),
        ("icons/runvil-icon.png", "image/png"),
        // A provider's logo (decision 478), copied by web/build.ts.
        ("icons/providers/openai.svg", "image/svg+xml"),
    ] {
        assert_eq!(find(name).unwrap().content_type, kind, "{name}");
    }
    let page = std::str::from_utf8(find(INDEX).unwrap().bytes).unwrap();
    assert!(page.contains("<title>Runvil Gateway Config</title>"));
    // The libraries bundled into app.js keep their licenses inside it; no
    // other file carries them (C-8.1 names the page's files).
    let script = std::str::from_utf8(find("app.js").unwrap().bytes).unwrap();
    assert!(script.contains("dompurify 3.4.18 ((MPL-2.0 OR Apache-2.0))"));
    assert!(script.contains("marked 18.2.1 (MIT)"));
    assert!(find("licenses.txt").is_none());
}

#[test]
fn s3_13_the_page_gets_every_protection_and_other_files_nosniff() {
    let page = answer(INDEX);
    assert_eq!(page.status(), StatusCode::OK);
    let headers = page.headers();
    assert_eq!(headers["content-security-policy"], CONTENT_SECURITY_POLICY);
    assert_eq!(
        CONTENT_SECURITY_POLICY,
        "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
    );
    assert_eq!(headers["x-frame-options"], "DENY");
    assert_eq!(headers["referrer-policy"], "no-referrer");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["permissions-policy"], PERMISSIONS_POLICY);
    assert_eq!(
        PERMISSIONS_POLICY,
        "camera=(), microphone=(), geolocation=()"
    );
    let length = find(INDEX).unwrap().bytes.len().to_string();
    assert_eq!(headers["content-length"], length.as_str());
    for name in ["app.js", "app.css", "icons/runvil-icon@2x.png"] {
        let file = answer(name);
        assert_eq!(file.status(), StatusCode::OK, "{name}");
        assert_eq!(file.headers()["x-content-type-options"], "nosniff");
        assert!(file.headers().get("content-security-policy").is_none());
    }
}

/// The `/docs` page (E-2.4, decision 520): its own HTML and script and
/// styles in the build, with every protection, loading only the Gateway's
/// own files by their full address (it is served at `/docs`, not under
/// `/config/`).
#[test]
fn e2_4_the_docs_page_is_packed_with_its_own_files_and_protections() {
    for (name, kind) in [
        ("docs.html", "text/html; charset=utf-8"),
        ("docs.js", "text/javascript; charset=utf-8"),
        ("docs.css", "text/css; charset=utf-8"),
    ] {
        assert_eq!(
            find(name).map(|file| file.content_type),
            Some(kind),
            "{name}"
        );
    }
    let page = std::str::from_utf8(find("docs.html").unwrap().bytes).unwrap();
    assert!(page.contains("<title>Runvil Gateway API</title>"), "{page}");
    for address in [
        "/config/docs.js",
        "/config/docs.css",
        "/config/icons/runvil-icon.png",
    ] {
        assert!(
            page.contains(&format!("\"{address}\"")),
            "{address} in {page}"
        );
    }
    let answered = answer("docs.html");
    assert_eq!(answered.status(), StatusCode::OK);
    let headers = answered.headers();
    assert_eq!(headers["content-security-policy"], CONTENT_SECURITY_POLICY);
    assert_eq!(headers["x-frame-options"], "DENY");
    assert_eq!(headers["referrer-policy"], "no-referrer");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["permissions-policy"], PERMISSIONS_POLICY);
}

#[test]
fn unknown_files_are_not_found_and_config_redirects() {
    for name in [
        "",
        "nope.js",
        "icons/",
        "../Cargo.toml",
        "ICONS/runvil-icon.png",
        "licenses.txt",
    ] {
        assert_eq!(answer(name).status(), StatusCode::NOT_FOUND, "{name}");
    }
    let redirect = found("/config/");
    assert_eq!(redirect.status(), StatusCode::FOUND);
    assert_eq!(redirect.headers()["location"], "/config/");
    assert_eq!(redirect.headers()["content-length"], "0");
}
