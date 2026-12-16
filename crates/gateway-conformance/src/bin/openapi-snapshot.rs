//! Fetches the Gateway's OpenAPI document and settings schema
//! for `cargo xtask docs`, which keeps the committed copies
//! `docs/openapi.json` and `docs/config.schema.json`.
//!
//! Usage: `openapi-snapshot <document file> <schema file>`. It starts the
//! test build of the Gateway in a [`TestHome`] of its own, exactly as the
//! conformance tests do, asks `GET /openapi.json` and `GET /admin/schema`
//! with the key, stops the Gateway by its handle, removes the test folder
//! and checks it is gone, then writes each answer's body to its file as
//! it came. On any failure it prints the
//! reason to standard error and exits with failure, still stopping the
//! Gateway and removing the folder.

use std::process::ExitCode;

use gateway_conformance::discovery::start_live;
use gateway_conformance::http::{PAGE_FILE_LIMIT, request_within};
use gateway_conformance::{GatewayCommand, HarnessError, TestHome};

/// The paths fetched, in the order of the files they are written to.
const PATHS: [&str; 2] = ["/openapi.json", "/admin/schema"];

/// Each path's body, fetched from a Gateway of its own.
fn fetch() -> Result<Vec<Vec<u8>>, String> {
    let home = TestHome::new("openapi-snapshot").map_err(|error| error.to_string())?;
    let started = start_live(&home, GatewayCommand::new(&home));
    let answer = match started {
        Ok((gateway, found)) => {
            let answers: Result<Vec<_>, HarnessError> = PATHS
                .iter()
                .map(|path| {
                    request_within(found.port, "GET", path, &[&found.bearer()], PAGE_FILE_LIMIT)
                })
                .collect();
            let stopped = gateway.kill().map(|_| ());
            answers.and_then(|answers| stopped.map(|()| answers))
        }
        Err(error) => Err(error),
    };
    let removed = home.remove();
    let answers = answer.map_err(|error: HarnessError| error.to_string())?;
    removed.map_err(|error| error.to_string())?;
    let mut bodies = Vec::new();
    for (path, answer) in PATHS.iter().zip(answers) {
        if answer.status != 200 {
            return Err(format!(
                "GET {path} answered {}: {}",
                answer.status,
                answer.text()
            ));
        }
        bodies.push(answer.body);
    }
    Ok(bodies)
}

fn main() -> ExitCode {
    let files: Vec<_> = std::env::args_os().skip(1).collect();
    if files.len() != PATHS.len() {
        eprintln!("usage: openapi-snapshot <document file> <schema file>");
        return ExitCode::FAILURE;
    }
    let written = fetch().and_then(|bodies| {
        files.iter().zip(bodies).try_for_each(|(file, body)| {
            std::fs::write(file, body).map_err(|error| {
                format!(
                    "cannot write {}: {error}",
                    std::path::Path::new(file).display()
                )
            })
        })
    });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}
