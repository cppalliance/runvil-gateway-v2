//! Architecture checks for the workspace (R-20), and the route registry's
//! rules (R-25, [`registry`]).
//!
//! The checks run as ordinary tests (`cargo test -p xtask`), and
//! `cargo xtask tidy` prints the same report. `cargo xtask init-not-yet-built`
//! writes the first `not-yet-built.txt` and refuses to replace one.
//! `cargo xtask harness-tests` runs the Harness client's own tests at the
//! pinned commit in a temporary checkout ([`harness`]); it is not one of the
//! checks before a push. `cargo xtask web-check` runs the page's checks
//! ([`web`]), which need Node.js and `npm ci` in `web` for the build.
//! `cargo xtask docs` refreshes the committed OpenAPI document and settings
//! schema (`docs/openapi.json`, `docs/config.schema.json`) from a test
//! Gateway and the page's types made from the document ([`openapi_check`],
//! [`ts_gen`]). `cargo xtask swap-installer` makes the one file for the owner
//! to try, `target\swap\Swap-In-New-Gateway.exe` ([`swap_installer`]).
//! `cargo xtask get-file <Drive link>` makes the share kit's one
//! download-and-swap file ([`get_file`]).

mod checks;
mod coverage;
mod dag;
#[cfg(test)]
mod fixture;
mod get_file;
mod harness;
mod ids;
mod lexer;
mod openapi_check;
mod outside_only;
mod ownership;
mod registry;
mod share_kit;
mod swap_installer;
mod swap_scripts;
mod ts;
mod ts_gen;
mod web;
mod web_cleanup;
mod web_dist;
mod web_licenses;
mod web_loose;
mod web_replies;
mod web_specs;
mod workspace;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// One check's result.
#[derive(Debug)]
struct Outcome {
    /// What the check is.
    name: &'static str,
    /// What it found wrong; empty when it passes.
    problems: Vec<String>,
}

/// The workspace root (two folders above this crate).
fn root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

/// Runs a check that needs every crate and its files.
fn with_sources(
    root: &Path,
    run: impl Fn(&[workspace::Crate], &[checks::SourceFile]) -> Vec<String>,
) -> Vec<String> {
    let crates = match workspace::crates(root) {
        Ok(crates) => crates,
        Err(problem) => return vec![problem],
    };
    match checks::source_files(&crates) {
        Ok(files) => run(&crates, &files),
        Err(problem) => vec![problem],
    }
}

/// The lints, doctest and `unsafe` checks.
fn code_checks(root: &Path) -> Vec<Outcome> {
    let outcome = |name, problems| Outcome { name, problems };
    vec![
        outcome(
            "every crate inherits the workspace lints",
            with_sources(root, |crates, _| checks::lints_inherited(crates)),
        ),
        outcome(
            "no doctests",
            with_sources(root, |crates, _| checks::doctests_off(crates)),
        ),
        outcome(
            "unsafe only in allowlisted crates and files",
            with_sources(root, |_, files| {
                checks::unsafe_only_where_allowed(root, files, checks::UNSAFE_ALLOWED)
            }),
        ),
        outcome(
            "library crates expose narrow flat facades with no stateful pub fields",
            with_sources(root, |_, files| checks::library_public_surface(root, files)),
        ),
    ]
}

/// Every check, in report order.
fn all_checks(root: &Path) -> Vec<Outcome> {
    let mut outcomes = code_checks(root);
    outcomes.push(Outcome {
        name: "workspace crate dependency DAG has no upward or forbidden edges",
        problems: dag::check(root),
    });
    outcomes.push(Outcome {
        name: "gateway-conformance and gateway-fakes do not depend on gateway",
        problems: outside_only::outside_only(root),
    });
    outcomes.push(Outcome {
        name: "each area signs up its own routes (R-25)",
        problems: registry::check(root),
    });
    outcomes.push(Outcome {
        name: "every documented operation has its name, words, examples and marks (E-2.2)",
        problems: openapi_check::committed(root).map_or_else(
            |problem| vec![problem],
            |document| openapi_check::operations(&document),
        ),
    });
    outcomes.push(Outcome {
        name: "the page's types are made from docs/openapi.json (E-2.5)",
        problems: openapi_check::page_types(root),
    });
    outcomes.push(Outcome {
        name: "STATE-OWNERSHIP.md lists every Gate field and every file the Gateway writes",
        problems: ownership::check(root),
    });
    outcomes.push(Outcome {
        name: "every spec ID is tested or not yet built",
        problems: coverage::check(root),
    });
    outcomes
}

/// The page's checks (`cargo xtask web-check`): those that need no Node.js,
/// then a fresh build compared with `web/dist`.
fn web_checks(root: &Path) -> Vec<Outcome> {
    let mut outcomes: Vec<Outcome> = web::static_checks(root)
        .into_iter()
        .map(|(name, problems)| Outcome { name, problems })
        .collect();
    outcomes.push(Outcome {
        name: "web/dist is what the build makes",
        problems: web_dist::check(root),
    });
    outcomes
}

/// Prints `outcomes` and says whether they all passed.
fn finish(outcomes: &[Outcome]) -> ExitCode {
    print!("{}", report(outcomes));
    if outcomes.iter().all(|outcome| outcome.problems.is_empty()) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The report `cargo xtask tidy` prints.
fn report(outcomes: &[Outcome]) -> String {
    let mut lines = Vec::new();
    for outcome in outcomes {
        let verdict = if outcome.problems.is_empty() {
            "ok"
        } else {
            "FAILED"
        };
        lines.push(format!("{verdict:>6}  {}\n", outcome.name));
        for problem in &outcome.problems {
            lines.push(format!("        - {problem}\n"));
        }
    }
    lines.concat()
}

/// Program entry point: `tidy` (the default), `web-check`, `docs`,
/// `init-not-yet-built` or `harness-tests`.
fn main() -> ExitCode {
    let root = root();
    match std::env::args().nth(1).as_deref() {
        None | Some("tidy") => finish(&all_checks(&root)),
        Some("web-check") => finish(&web_checks(&root)),
        Some("init-not-yet-built") => match coverage::init(&root) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        },
        Some("docs") => {
            let result = if std::env::args().nth(2).as_deref() == Some("--types-only") {
                openapi_check::write_types(&root)
            } else {
                openapi_check::refresh(&root)
            };
            match result {
                Ok(done) => {
                    println!("{done}");
                    ExitCode::SUCCESS
                }
                Err(problem) => {
                    eprintln!("{problem}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("harness-tests") => match harness::run(&root) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        },
        Some("swap-installer") => match swap_installer::run(&root) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        },
        Some("share-kit") => match share_kit::run(&root) {
            Ok(done) => {
                println!("{done}");
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        },
        Some("get-file") => {
            let made = match std::env::args().nth(2) {
                Some(link) => get_file::run(&root, &link),
                None => {
                    Err("give the Google Drive file link: cargo xtask get-file <link>".to_owned())
                }
            };
            match made {
                Ok(done) => {
                    println!("{done}");
                    ExitCode::SUCCESS
                }
                Err(problem) => {
                    eprintln!("{problem}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(other) => {
            eprintln!(
                "unknown command {other:?}; use `tidy`, `web-check`, `docs`, `init-not-yet-built`, `harness-tests`, `swap-installer`, `share-kit` or `get-file`"
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    //! The checks on this workspace; each fails with the problems it found.

    use super::{Outcome, code_checks, outside_only, report, root};

    fn assert_passes(outcome: &Outcome) {
        assert!(
            outcome.problems.is_empty(),
            "{}",
            report(std::slice::from_ref(outcome))
        );
    }

    #[test]
    fn workspace_inherits_lints() {
        assert_passes(&code_checks(&root())[0]);
    }

    #[test]
    fn workspace_has_no_doctests() {
        assert_passes(&code_checks(&root())[1]);
    }

    #[test]
    fn workspace_has_unsafe_only_in_allowlisted_crates() {
        assert_passes(&code_checks(&root())[2]);
    }

    #[test]
    fn workspace_library_crates_expose_narrow_public_surface() {
        assert_passes(&code_checks(&root())[3]);
    }

    #[test]
    fn workspace_crate_dag_has_no_upward_edges() {
        assert_passes(&Outcome {
            name: "crate DAG",
            problems: super::dag::check(&root()),
        });
    }

    #[test]
    fn workspace_keeps_conformance_outside() {
        assert_passes(&Outcome {
            name: "outside-only",
            problems: outside_only::outside_only(&root()),
        });
    }

    #[test]
    fn workspace_signs_up_routes_only_in_their_areas() {
        assert_passes(&Outcome {
            name: "route registry",
            problems: super::registry::check(&root()),
        });
    }

    #[test]
    fn workspace_tests_or_lists_every_spec_id() {
        assert_passes(&Outcome {
            name: "ID check",
            problems: super::coverage::check(&root()),
        });
    }

    #[test]
    fn workspace_state_ownership_lists_match_the_code() {
        assert_passes(&Outcome {
            name: "state ownership",
            problems: super::ownership::check(&root()),
        });
    }

    #[test]
    fn e2_2_every_documented_operation_has_its_words_examples_and_marks() {
        let document = super::openapi_check::committed(&root()).unwrap();
        assert_passes(&Outcome {
            name: "E-2.2",
            problems: super::openapi_check::operations(&document),
        });
    }

    #[test]
    fn e2_5_the_page_types_are_made_from_the_committed_document() {
        assert_passes(&Outcome {
            name: "page types",
            problems: super::openapi_check::page_types(&root()),
        });
    }
    #[test]
    fn workspace_web_page_passes_its_static_checks() {
        for (name, problems) in super::web::static_checks(&root()) {
            assert_passes(&Outcome { name, problems });
        }
    }

    #[test]
    fn report_lists_every_check_and_problem() {
        let outcomes = [
            Outcome {
                name: "passing",
                problems: Vec::new(),
            },
            Outcome {
                name: "failing",
                problems: vec!["one".to_owned()],
            },
        ];
        assert_eq!(
            report(&outcomes),
            "    ok  passing\nFAILED  failing\n        - one\n"
        );
    }
}
