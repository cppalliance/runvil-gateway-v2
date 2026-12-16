use serde_json::json;

use super::{check, verify_metadata};
use crate::fixture::Fixture;

#[test]
fn layer_zero_upward_edge_is_rejected() {
    let meta = json!({
        "packages": [
            {
                "name": "gateway-platform",
                "dependencies": [{"name": "gateway"}]
            },
            {
                "name": "gateway",
                "dependencies": [{"name": "gateway-platform"}]
            }
        ]
    });
    let problems = verify_metadata(&meta);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("`gateway-platform` depends on `gateway`"),
        "{problems:?}"
    );
}

#[test]
fn unlisted_workspace_crate_is_rejected() {
    let meta = json!({
        "packages": [
            {
                "name": "gateway-mystery",
                "dependencies": []
            }
        ]
    });
    let problems = verify_metadata(&meta);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("`gateway-mystery` is not listed"),
        "{problems:?}"
    );
}

#[test]
fn conformance_depending_on_gateway_platform_is_rejected() {
    let meta = json!({
        "packages": [
            {
                "name": "gateway-platform",
                "dependencies": []
            },
            {
                "name": "gateway-conformance",
                "dependencies": [{"name": "gateway-platform"}]
            }
        ]
    });
    let problems = verify_metadata(&meta);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("`gateway-conformance` depends on `gateway-platform`"),
        "{problems:?}"
    );
}

#[test]
fn valid_layered_workspace_passes_cargo_metadata_check() {
    let fixture = Fixture::new("dag-valid");
    fixture
        .write(
            "Cargo.toml",
            "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
        )
        .write(
            "crates/gateway-platform/Cargo.toml",
            "[package]\nname = \"gateway-platform\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .write("crates/gateway-platform/src/lib.rs", "")
        .write(
            "crates/gateway/Cargo.toml",
            "[package]\nname = \"gateway\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\ngateway-platform = { path = \"../gateway-platform\" }\n",
        )
        .write("crates/gateway/src/lib.rs", "");
    let status = std::process::Command::new(env!("CARGO"))
        .args(["generate-lockfile", "--offline", "--quiet"])
        .current_dir(fixture.root())
        .status()
        .unwrap();
    assert!(status.success());
    assert!(check(fixture.root()).is_empty());
}
