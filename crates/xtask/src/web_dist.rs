//! `dist/` is fresh (`web-check`
//! committed"): the build (`node build.ts`) is run into a new temporary
//! folder, which is compared file by file with `web/dist`, then removed and
//! checked to be gone. `web/dist` itself is never written.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::web::files_ending;

/// Every file under `dir`, by its path relative to `dir` with `/`
/// separators, with its bytes.
pub(crate) fn tree(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut found = BTreeMap::new();
    for path in files_ending(dir, "")? {
        let relative = path
            .strip_prefix(dir)
            .map_err(|_| format!("{} is outside {}", path.display(), dir.display()))?
            .to_string_lossy()
            .replace('\\', "/");
        let bytes =
            fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        found.insert(relative, bytes);
    }
    Ok(found)
}

/// What differs between the committed `dist` and a fresh build.
pub(crate) fn differences(
    committed: &BTreeMap<String, Vec<u8>>,
    fresh: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let advice = "run `npm run build` in web and commit web/dist";
    let mut problems = Vec::new();
    for (name, bytes) in fresh {
        match committed.get(name) {
            None => problems.push(format!("web/dist/{name} is missing: {advice}")),
            Some(old) if old != bytes => problems.push(format!(
                "web/dist/{name} differs from a fresh build: {advice}"
            )),
            Some(_) => {}
        }
    }
    for name in committed.keys().filter(|name| !fresh.contains_key(*name)) {
        problems.push(format!(
            "web/dist/{name} is not made by the build: {advice}"
        ));
    }
    problems
}

/// A temporary folder for one fresh build, removed and checked gone when
/// dropped (and reported by [`Scratch::remove`]).
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("rgw-web-check-{}", std::process::id()));
        fs::create_dir(&path)
            .map_err(|error| format!("cannot make {}: {error}", path.display()))?;
        Ok(Self { path })
    }

    fn remove(self) -> Result<(), String> {
        let path = self.path.clone();
        drop(self);
        if path.exists() {
            Err(format!("{} was not removed", path.display()))
        } else {
            Ok(())
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Builds the page into `out` with `node build.ts --outdir <out>`.
fn build_into(web: &Path, out: &Path) -> Result<(), String> {
    if !web.join("node_modules").join("esbuild").is_dir() {
        return Err("web/node_modules has no esbuild: run `npm ci` in web first".to_owned());
    }
    let output = Command::new("node")
        .arg("build.ts")
        .arg("--outdir")
        .arg(out)
        .current_dir(web)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot run node (Node.js): {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "the build failed ({}): {}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

/// Builds the page afresh and compares it with `web/dist`.
pub(crate) fn check(root: &Path) -> Vec<String> {
    let web = root.join("web");
    let scratch = match Scratch::new() {
        Ok(scratch) => scratch,
        Err(problem) => return vec![problem],
    };
    let out = scratch.path.join("dist");
    let mut problems =
        match build_into(&web, &out).and_then(|()| Ok((tree(&web.join("dist"))?, tree(&out)?))) {
            Ok((committed, fresh)) => differences(&committed, &fresh),
            Err(problem) => vec![problem],
        };
    if let Err(problem) = scratch.remove() {
        problems.push(problem);
    }
    problems
}

#[cfg(test)]
#[path = "web_dist-tests.rs"]
mod tests;
