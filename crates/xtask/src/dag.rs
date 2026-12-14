//! Workspace crate dependency DAG check: enforces strict layering across
//! workspace members so Layer 0 foundation crates never gain upward edges and
//! black-box test/tooling crates never depend on internal Gateway crates.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Allowed workspace-crate dependencies `(crate_name, allowed_workspace_deps)`.
pub(crate) const ALLOWED_EDGES: &[(&str, &[&str])] = &[
    // Layer 0 foundation crates: zero workspace dependencies.
    ("gateway-platform", &[]),
    ("gateway-providers", &[]),
    // Layer 1 domain crates: depend only on `gateway-platform`.
    ("gateway-secrets", &["gateway-platform"]),
    ("gateway-speech", &["gateway-platform"]),
    ("gateway-hf", &["gateway-platform"]),
    ("gateway-llama", &["gateway-platform"]),
    // Layer 2 domain crate: depends only on `gateway-platform` and `gateway-hf`.
    ("gateway-library", &["gateway-platform", "gateway-hf"]),
    // Binary shell: wires domain crates, never depends on test/tooling crates.
    (
        "gateway",
        &[
            "gateway-platform",
            "gateway-providers",
            "gateway-secrets",
            "gateway-speech",
            "gateway-hf",
            "gateway-llama",
            "gateway-library",
        ],
    ),
    // Outside black-box conformance and fake crates.
    ("gateway-fakes", &[]),
    ("gateway-conformance", &["gateway-fakes"]),
    // Standalone installer and build-check tooling.
    ("swap-installer", &[]),
    ("xtask", &["swap-installer"]),
];

/// Verifies every workspace crate's direct normal, dev, and build dependencies
/// against [`ALLOWED_EDGES`].
pub(crate) fn check(root: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO"))
        .arg("metadata")
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .args([
            "--no-deps",
            "--format-version",
            "1",
            "--locked",
            "--offline",
        ])
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => return vec![format!("cannot run cargo metadata: {error}")],
    };
    if !output.status.success() {
        return vec![format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )];
    }
    let metadata: Value = match serde_json::from_slice(&output.stdout) {
        Ok(value) => value,
        Err(error) => return vec![format!("cannot parse cargo metadata JSON: {error}")],
    };
    verify_metadata(&metadata)
}

pub(crate) fn verify_metadata(metadata: &Value) -> Vec<String> {
    let Some(packages) = metadata.get("packages").and_then(Value::as_array) else {
        return vec!["cargo metadata JSON has no `packages` array".to_owned()];
    };
    let rules: BTreeMap<&str, &[&str]> = ALLOWED_EDGES.iter().copied().collect();
    let members: BTreeSet<&str> = packages
        .iter()
        .filter_map(|pkg| pkg.get("name").and_then(Value::as_str))
        .collect();

    let mut problems = Vec::new();
    for package in packages {
        let Some(name) = package.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(allowed) = rules.get(name) else {
            problems.push(format!(
                "workspace crate `{name}` is not listed in xtask's crate DAG (`crates/xtask/src/dag.rs`): assign its layer and allowed workspace dependencies"
            ));
            continue;
        };
        let deps = package
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        let mut seen_forbidden = BTreeSet::new();
        for dep in deps {
            let Some(dep_name) = dep.get("name").and_then(Value::as_str) else {
                continue;
            };
            if members.contains(dep_name)
                && !allowed.contains(&dep_name)
                && seen_forbidden.insert(dep_name)
            {
                problems.push(format!(
                    "workspace crate `{name}` depends on `{dep_name}`, which violates the crate layer DAG (allowed workspace dependencies for `{name}`: [{}])",
                    allowed.join(", ")
                ));
            }
        }
    }
    problems
}

#[cfg(test)]
#[path = "dag-tests.rs"]
mod tests;
