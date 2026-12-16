//! The outside-only rule: `gateway-conformance` tests the Gateway only from
//! outside, and `gateway-fakes` stands in for the outside world, so neither
//! may depend on the `gateway` crate, directly or through another crate, as
//! a normal, dev or build dependency.

use std::path::Path;
use std::process::Command;

/// The crates that must stay outside.
pub(crate) const OUTSIDE: &[&str] = &["gateway-conformance", "gateway-fakes"];

/// The crate they must not depend on.
pub(crate) const GATEWAY: &str = "gateway";

/// Checks the workspace at `root` with `cargo tree`.
pub(crate) fn outside_only(root: &Path) -> Vec<String> {
    OUTSIDE
        .iter()
        .filter_map(|name| stays_outside(root, name))
        .collect()
}

/// Checks whether `pkg` is an internal Gateway binary or library crate that
/// black-box crates (`gateway-conformance` and `gateway-fakes`) must never
/// depend on, directly or transitively.
fn is_internal_gateway_crate(pkg: &str) -> bool {
    pkg == GATEWAY || (pkg.starts_with("gateway-") && !OUTSIDE.contains(&pkg))
}

/// The problem with the crate `name`, if it depends on the Gateway or
/// cannot be read.
fn stays_outside(root: &Path, name: &str) -> Option<String> {
    let output = Command::new(env!("CARGO"))
        .arg("tree")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .args(["--package", name])
        .args(["--edges", "normal,dev,build"])
        .args(["--target", "all", "--all-features", "--prefix", "none"])
        .args(["--locked", "--offline"])
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => return Some(format!("cannot run cargo tree: {error}")),
    };
    if !output.status.success() {
        return Some(format!(
            "cargo tree for {name} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let tree = String::from_utf8_lossy(&output.stdout);
    let forbidden = tree.lines().find_map(|line| {
        let pkg = line.split_whitespace().next()?;
        is_internal_gateway_crate(pkg).then_some(pkg)
    });
    forbidden.map(|pkg| {
        format!(
            "{name} depends on the {pkg} crate (directly or through another crate); it must stay outside the Gateway"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::outside_only;
    use crate::fixture::Fixture;

    fn workspace(fixture: &Fixture, middle_deps: &str, conformance_deps: &str) {
        workspace_with_fakes(fixture, middle_deps, conformance_deps, "");
    }

    fn manifest(name: &str, deps: &str) -> String {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{deps}")
    }

    fn workspace_with_fakes(
        fixture: &Fixture,
        middle_deps: &str,
        conformance_deps: &str,
        fakes_deps: &str,
    ) {
        fixture
            .write(
                "Cargo.toml",
                "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
            )
            .write("crates/gateway/Cargo.toml", &manifest("gateway", ""))
            .write("crates/gateway/src/lib.rs", "")
            .write("crates/middle/Cargo.toml", &manifest("middle", middle_deps))
            .write("crates/middle/src/lib.rs", "")
            .write(
                "crates/gateway-conformance/Cargo.toml",
                &manifest("gateway-conformance", conformance_deps),
            )
            .write("crates/gateway-conformance/src/lib.rs", "")
            .write(
                "crates/gateway-fakes/Cargo.toml",
                &manifest("gateway-fakes", fakes_deps),
            )
            .write("crates/gateway-fakes/src/lib.rs", "");
        let status = std::process::Command::new(env!("CARGO"))
            .args(["generate-lockfile", "--offline", "--quiet"])
            .current_dir(fixture.root())
            .status()
            .unwrap();
        assert!(status.success(), "cargo generate-lockfile failed");
    }

    const ON_GATEWAY: &str = "gateway = { path = \"../gateway\" }\n";
    const ON_MIDDLE: &str = "middle = { path = \"../middle\" }\n";

    #[test]
    fn fails_when_the_lock_file_is_out_of_date() {
        let fixture = Fixture::new("outside-stale");
        workspace(&fixture, "", "");
        fixture.write(
            "crates/gateway-conformance/Cargo.toml",
            &manifest(
                "gateway-conformance",
                &format!("[dependencies]\n{ON_MIDDLE}"),
            ),
        );
        let problems = outside_only(fixture.root());
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            problems[0].contains("cargo tree for gateway-conformance failed"),
            "{problems:?}"
        );
        assert!(
            problems[1].contains("cargo tree for gateway-fakes failed"),
            "{problems:?}"
        );
    }

    #[test]
    fn passes_without_the_gateway() {
        let fixture = Fixture::new("outside-clean");
        workspace(&fixture, "", &format!("[dependencies]\n{ON_MIDDLE}"));
        assert!(outside_only(fixture.root()).is_empty());
    }

    #[test]
    fn fails_on_each_kind_of_dependency() {
        for (middle, conformance) in [
            (String::new(), format!("[dependencies]\n{ON_GATEWAY}")),
            (String::new(), format!("[dev-dependencies]\n{ON_GATEWAY}")),
            (String::new(), format!("[build-dependencies]\n{ON_GATEWAY}")),
            (
                format!("[dependencies]\n{ON_GATEWAY}"),
                format!("[dev-dependencies]\n{ON_MIDDLE}"),
            ),
            (
                format!("[target.'cfg(unix)'.dependencies]\n{ON_GATEWAY}"),
                format!("[dependencies]\n{ON_MIDDLE}"),
            ),
        ] {
            let fixture = Fixture::new("outside-bad");
            workspace(&fixture, &middle, &conformance);
            let problems = outside_only(fixture.root());
            assert_eq!(problems.len(), 1, "{middle} / {conformance}: {problems:?}");
            assert!(
                problems[0].contains("gateway-conformance depends on the gateway crate"),
                "{problems:?}"
            );
        }
    }

    #[test]
    fn fails_when_the_fakes_depend_on_the_gateway() {
        for (middle, fakes) in [
            (String::new(), format!("[dependencies]\n{ON_GATEWAY}")),
            (String::new(), format!("[dev-dependencies]\n{ON_GATEWAY}")),
            (
                format!("[dependencies]\n{ON_GATEWAY}"),
                format!("[build-dependencies]\n{ON_MIDDLE}"),
            ),
        ] {
            let fixture = Fixture::new("outside-fakes");
            workspace_with_fakes(&fixture, &middle, "", &fakes);
            let problems = outside_only(fixture.root());
            assert_eq!(problems.len(), 1, "{middle} / {fakes}: {problems:?}");
            assert!(
                problems[0].contains("gateway-fakes depends on the gateway crate"),
                "{problems:?}"
            );
        }
    }

    #[test]
    fn passes_when_the_conformance_crate_uses_the_fakes() {
        let fixture = Fixture::new("outside-uses-fakes");
        workspace(
            &fixture,
            "",
            "[dev-dependencies]\ngateway-fakes = { path = \"../gateway-fakes\" }\n",
        );
        assert!(outside_only(fixture.root()).is_empty());
    }

    #[test]
    fn fails_on_transitive_dependency_to_extracted_gateway_library_crate() {
        let fixture = Fixture::new("outside-transitive-lib");
        fixture
            .write("crates/gateway-hf/Cargo.toml", &manifest("gateway-hf", ""))
            .write("crates/gateway-hf/src/lib.rs", "");
        workspace(
            &fixture,
            "[dependencies]\ngateway-hf = { path = \"../gateway-hf\" }\n",
            &format!("[dependencies]\n{ON_MIDDLE}"),
        );
        let problems = outside_only(fixture.root());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0].contains("gateway-conformance depends on the gateway-hf crate"),
            "{problems:?}"
        );
    }

    #[test]
    fn fails_when_the_outside_crates_are_missing() {
        let fixture = Fixture::new("outside-missing");
        fixture.write("Cargo.toml", &manifest("alone", ""));
        fixture.write("src/lib.rs", "");
        let problems = outside_only(fixture.root());
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            problems[0].contains("cargo tree for gateway-conformance failed"),
            "{problems:?}"
        );
        assert!(
            problems[1].contains("cargo tree for gateway-fakes failed"),
            "{problems:?}"
        );
    }
}
