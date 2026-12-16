//! Debug-build test safeguard: refuses paths outside the system
//! temporary directory or inside the real `~/.runvil` / Hugging Face cache.

use crate::path_safety::PathPolicy;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub(crate) const SAFEGUARD_MESSAGE_START: &str = "test safeguard";

/// Named path inspected by the debug-build test safeguard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeguardPlace {
    /// Human-readable description of the path's role.
    pub name: &'static str,
    /// Path to verify.
    pub path: PathBuf,
}

/// System directories against which [`SafeguardPlace`]s are judged.
#[derive(Debug, Clone)]
pub struct SafeguardSystem {
    /// System temporary directory.
    pub temp_dir: PathBuf,
    /// User's real OS profile directory, independent of environment overrides.
    pub real_home: Option<PathBuf>,
    /// Current working directory for resolving relative paths.
    pub cwd: PathBuf,
}

impl SafeguardSystem {
    /// Queries the current process's temporary folder, real home, and working
    /// folder.
    ///
    /// # Errors
    /// Returns [`SafeguardRefusal`] if the working directory cannot be read.
    pub fn current() -> Result<Self, SafeguardRefusal> {
        let cwd = std::env::current_dir().map_err(|error| {
            SafeguardRefusal::one(format!("the working folder cannot be read: {error}"))
        })?;
        Ok(Self {
            temp_dir: std::env::temp_dir(),
            real_home: os_real_home(),
            cwd,
        })
    }
}

#[cfg(unix)]
fn os_real_home() -> Option<PathBuf> {
    // Failure must refuse the run: HOME may be redirected by the test.
    unix_real_home().filter(|home| home.is_absolute())
}

#[cfg(not(unix))]
fn os_real_home() -> Option<PathBuf> {
    dirs::home_dir()
}

#[cfg(unix)]
fn unix_real_home() -> Option<PathBuf> {
    let uid = real_uid()?;
    if let Ok(passwd) = fs::read_to_string("/etc/passwd")
        && let Some(home) = posix_passwd_home(&passwd, &uid)
    {
        return Some(home);
    }
    for program in ["/usr/bin/getent", "/bin/getent"] {
        if let Some(out) = run_clean(program, &["passwd", &uid])
            && let Some(home) = posix_passwd_home(&out, &uid)
        {
            return Some(home);
        }
    }
    if let Some(out) = run_clean("/usr/bin/id", &["-P", &uid])
        && let Some(home) = bsd_passwd_home(&out, &uid)
    {
        return Some(home);
    }
    if let Some(user) = run_clean("/usr/bin/id", &["-run"]) {
        let user = user.trim();
        if !user.is_empty()
            && !user.contains('/')
            && let Some(out) = run_clean(
                "/usr/bin/dscl",
                &[".", "-read", &format!("/Users/{user}"), "NFSHomeDirectory"],
            )
            && let Some(home) = dscl_home(&out)
        {
            return Some(home);
        }
    }
    None
}

#[cfg(unix)]
fn real_uid() -> Option<String> {
    if let Ok(status) = fs::read_to_string("/proc/self/status")
        && let Some(uid) = uid_from_proc_status(&status)
    {
        return Some(uid);
    }
    for program in ["/usr/bin/id", "/bin/id"] {
        if let Some(out) = run_clean(program, &["-ru"]) {
            let uid = out.trim();
            if !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()) {
                return Some(uid.to_owned());
            }
        }
    }
    None
}

#[cfg(any(unix, test))]
fn uid_from_proc_status(status: &str) -> Option<String> {
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?;
    (!uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit())).then(|| uid.to_owned())
}

#[cfg(any(unix, test))]
fn posix_passwd_home(passwd: &str, uid: &str) -> Option<PathBuf> {
    for line in passwd.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let (Some(_name), Some(_pw), Some(entry_uid), Some(_gid), Some(_gecos), Some(home)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        if entry_uid == uid && !home.is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    None
}

#[cfg(any(unix, test))]
fn bsd_passwd_home(record: &str, uid: &str) -> Option<PathBuf> {
    for line in record.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let (
            Some(_name),
            Some(_pw),
            Some(entry_uid),
            Some(_gid),
            Some(_class),
            Some(_change),
            Some(_expire),
            Some(_gecos),
            Some(home),
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            continue;
        };
        if entry_uid == uid && !home.is_empty() {
            return Some(PathBuf::from(home));
        }
    }
    None
}

#[cfg(any(unix, test))]
fn dscl_home(output: &str) -> Option<PathBuf> {
    for line in output.lines() {
        if let Some(rest) = line.trim().strip_prefix("NFSHomeDirectory:") {
            let inline = rest.trim();
            if !inline.is_empty() {
                return Some(PathBuf::from(inline));
            }
        } else {
            let trimmed = line.trim();
            if trimmed.starts_with('/') {
                return Some(PathBuf::from(trimmed));
            }
        }
    }
    None
}

#[cfg(unix)]
fn run_clean(program: &str, args: &[&str]) -> Option<String> {
    use std::process::Command;
    use std::time::Duration;

    if !Path::new(program).is_file() {
        return None;
    }
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .args(args);
    let (status, out) =
        crate::process::run_with_limit(command, Duration::from_secs(2), Duration::from_secs(1))
            .ok()?;
    status.success().then_some(out)
}

/// Multi-line test-safeguard refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeguardRefusal {
    lines: Vec<String>,
}

impl SafeguardRefusal {
    fn one(line: String) -> Self {
        Self { lines: vec![line] }
    }
}

impl fmt::Display for SafeguardRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, line) in self.lines.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{SAFEGUARD_MESSAGE_START}: {line}")?;
        }
        Ok(())
    }
}

/// Checks whether `folder` (described by `name`) passes the debug-build test
/// safeguard. Always returns `true` in release builds without
/// `debug_assertions`.
#[must_use]
pub fn safeguard_allows_path(name: &'static str, folder: &Path) -> bool {
    #[cfg(debug_assertions)]
    {
        let place = SafeguardPlace {
            name,
            path: folder.to_path_buf(),
        };
        match SafeguardSystem::current().and_then(|system| check_safeguard(&[place], &system)) {
            Ok(()) => true,
            Err(refusal) => {
                tracing::warn!("{refusal}; it is not read");
                false
            }
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (name, folder);
        true
    }
}

/// Checks every [`SafeguardPlace`] at once.
///
/// # Errors
/// Returns [`SafeguardRefusal`] listing every place outside `system.temp_dir`
/// or inside a guarded real profile path.
pub fn check_safeguard(
    places: &[SafeguardPlace],
    system: &SafeguardSystem,
) -> Result<(), SafeguardRefusal> {
    let (home, guards, labels) = guards(system)?;
    let temp_named = format!("the temporary folder {}", system.temp_dir.display());
    let temp = match safeguard_judge(&system.temp_dir, &system.cwd, &guards) {
        SafeguardJudged::At(temp) => temp,
        SafeguardJudged::Guarded(index) => {
            let label = labels.get(index).map_or("a guarded place", String::as_str);
            return Err(SafeguardRefusal::one(format!("{temp_named} is in {label}")));
        }
        SafeguardJudged::Unclear(why) => {
            return Err(SafeguardRefusal::one(format!(
                "{temp_named} cannot be judged: {why}"
            )));
        }
    };
    if home.is_at_or_inside(&temp) {
        return Err(SafeguardRefusal::one(format!(
            "{temp_named} holds the real home folder {}",
            home.path.display()
        )));
    }
    let temp_as_written = safeguard_lexical(&system.temp_dir, &system.cwd)
        .map_or_else(|_| temp.clone(), |path| SafeguardLocated::lexical(&path));
    let judging = Judging {
        cwd: &system.cwd,
        home,
        temp,
        temp_as_written,
        guards,
        labels,
    };
    let lines: Vec<String> = places
        .iter()
        .filter_map(|place| judging.refused(place))
        .collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(SafeguardRefusal { lines })
    }
}

const RUNVIL_GUARD: usize = 0;
const HUGGING_FACE_GUARD: usize = 1;

fn guards(
    system: &SafeguardSystem,
) -> Result<(SafeguardLocated, Vec<SafeguardLocated>, Vec<String>), SafeguardRefusal> {
    let unknown = |why: &str| {
        SafeguardRefusal::one(format!(
            "cannot work out the real home folder ({why}), so it cannot keep tests away from the real ~/.runvil"
        ))
    };
    let real_home = system
        .real_home
        .as_deref()
        .ok_or_else(|| unknown("the operating system does not report it"))?;
    let home = match safeguard_judge(real_home, &system.cwd, &[]) {
        SafeguardJudged::At(home) => home,
        SafeguardJudged::Guarded(_) => return Err(unknown("it is guarded")),
        SafeguardJudged::Unclear(why) => return Err(unknown(&why)),
    };
    let as_written = safeguard_lexical(real_home, &system.cwd)
        .map_or_else(|_| home.clone(), |path| SafeguardLocated::lexical(&path));
    let mut guards = Vec::new();
    let mut labels = Vec::new();
    for base in [&home, &as_written] {
        let runvil = base.join(".runvil");
        let hugging_face = base.join(".cache").join("huggingface");
        labels.push(format!("the real ~/.runvil ({})", runvil.path.display()));
        labels.push(format!(
            "the real Hugging Face cache ({})",
            hugging_face.path.display()
        ));
        guards.extend([runvil, hugging_face]);
    }
    Ok((home, guards, labels))
}

fn may_look(place: &Path) -> bool {
    !PathPolicy::is_network_path(&place.to_string_lossy()) && !PathPolicy::without_device(place)
}

fn is_named(part: Component<'_>, name: &str) -> bool {
    let text = part.as_os_str();
    if cfg!(windows) {
        text.eq_ignore_ascii_case(name)
    } else {
        text == name
    }
}

struct Judging<'a> {
    cwd: &'a Path,
    home: SafeguardLocated,
    temp: SafeguardLocated,
    temp_as_written: SafeguardLocated,
    guards: Vec<SafeguardLocated>,
    labels: Vec<String>,
}

impl Judging<'_> {
    fn label(&self, index: usize) -> &str {
        self.labels
            .get(index)
            .map_or("a guarded place", String::as_str)
    }

    fn guard_through_home(&self, written: &SafeguardLocated) -> Option<usize> {
        let parts: Vec<Component<'_>> = written.path.components().collect();
        let mut base = PathBuf::new();
        for (at, part) in parts.iter().enumerate() {
            base.push(part);
            let next = |ahead: usize, name: &str| {
                parts
                    .get(at + ahead)
                    .is_some_and(|part| is_named(*part, name))
            };
            let guard = if next(1, ".runvil") {
                RUNVIL_GUARD
            } else if next(1, ".cache") && next(2, "huggingface") {
                HUGGING_FACE_GUARD
            } else {
                continue;
            };
            if !may_look(&base) {
                return None;
            }
            if let SafeguardJudged::At(located) = safeguard_judge(&base, self.cwd, &[])
                && located.is_at_or_inside(&self.home)
                && self.home.is_at_or_inside(&located)
            {
                return Some(guard);
            }
        }
        None
    }

    fn refused(&self, place: &SafeguardPlace) -> Option<String> {
        let named = format!("the {} {}", place.name, place.path.display());
        let temp = self.temp.path.display();
        let outside = || format!("{named} is not inside the temporary folder {temp}");
        let guarded = |index| {
            let label = self.label(index);
            format!("{named} is in {label}, not inside the temporary folder {temp}")
        };
        let written = match safeguard_lexical(&place.path, self.cwd) {
            Ok(path) => SafeguardLocated::lexical(&path),
            Err(why) => return Some(format!("{named} cannot be judged: {why}")),
        };
        let text_guard = self
            .guards
            .iter()
            .position(|guard| written.is_at_or_inside(guard));
        if let Some(index) = text_guard.or_else(|| self.guard_through_home(&written)) {
            return Some(guarded(index));
        }
        if !written.is_inside(&self.temp) && !written.is_inside(&self.temp_as_written) {
            return Some(outside());
        }
        match safeguard_judge(&place.path, self.cwd, &self.guards) {
            SafeguardJudged::At(located) if located.is_inside(&self.temp) => None,
            SafeguardJudged::At(_) => Some(outside()),
            SafeguardJudged::Guarded(index) => Some(guarded(index)),
            SafeguardJudged::Unclear(why) => Some(format!("{named} cannot be judged: {why}")),
        }
    }
}

const MAX_LINKS: usize = 40;

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeguardLocated {
    pub path: PathBuf,
    key: Vec<String>,
}

#[cfg(not(any(test, feature = "test-support")))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SafeguardLocated {
    pub(crate) path: PathBuf,
    key: Vec<String>,
}

impl SafeguardLocated {
    pub(crate) fn lexical(path: &Path) -> Self {
        let key = path
            .components()
            .map(|part| {
                let text = part.as_os_str().to_string_lossy();
                if cfg!(windows) {
                    text.to_lowercase()
                } else {
                    text.into_owned()
                }
            })
            .collect();
        Self {
            path: path.to_path_buf(),
            key,
        }
    }

    pub(crate) fn join(&self, part: &str) -> Self {
        Self::lexical(&self.path.join(part))
    }

    pub(crate) fn is_at_or_inside(&self, other: &Self) -> bool {
        self.key.starts_with(&other.key)
    }

    pub(crate) fn is_inside(&self, other: &Self) -> bool {
        self.key.len() > other.key.len() && self.is_at_or_inside(other)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafeguardJudged {
    At(SafeguardLocated),
    Guarded(usize),
    Unclear(String),
}

#[cfg(not(any(test, feature = "test-support")))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SafeguardJudged {
    At(SafeguardLocated),
    Guarded(usize),
    Unclear(String),
}

fn without_long_prefix(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    for long in [r"\\?\", r"\??\"] {
        if let Some(rest) = text.strip_prefix(long) {
            if let Some(share) = rest.strip_prefix(r"UNC\") {
                return PathBuf::from(format!(r"\\{share}"));
            }
            let bytes = rest.as_bytes();
            if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
                return PathBuf::from(rest);
            }
        }
    }
    path.to_path_buf()
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn safeguard_lexical(path: &Path, cwd: &Path) -> Result<PathBuf, String> {
    safeguard_lexical_inner(path, cwd)
}

#[cfg(not(any(test, feature = "test-support")))]
pub(crate) fn safeguard_lexical(path: &Path, cwd: &Path) -> Result<PathBuf, String> {
    safeguard_lexical_inner(path, cwd)
}

fn safeguard_lexical_inner(path: &Path, cwd: &Path) -> Result<PathBuf, String> {
    let path = without_long_prefix(path);
    let absolute = if path.is_absolute() {
        path
    } else {
        without_long_prefix(cwd).join(path)
    };
    if !absolute.is_absolute() {
        return Err(format!("{} is not an absolute path", absolute.display()));
    }
    let mut folded = PathBuf::new();
    for part in absolute.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                folded.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => folded.push(part),
        }
    }
    Ok(folded)
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[must_use]
pub fn safeguard_judge(path: &Path, cwd: &Path, guards: &[SafeguardLocated]) -> SafeguardJudged {
    match walk(path, cwd, guards) {
        Ok(judged) => judged,
        Err(why) => SafeguardJudged::Unclear(why),
    }
}

#[cfg(not(any(test, feature = "test-support")))]
pub(crate) fn safeguard_judge(
    path: &Path,
    cwd: &Path,
    guards: &[SafeguardLocated],
) -> SafeguardJudged {
    match walk(path, cwd, guards) {
        Ok(judged) => judged,
        Err(why) => SafeguardJudged::Unclear(why),
    }
}

fn split(path: &Path) -> (PathBuf, Vec<PathBuf>) {
    let mut base = PathBuf::new();
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => base.push(part),
            Component::CurDir | Component::ParentDir | Component::Normal(_) => {
                parts.push(PathBuf::from(part.as_os_str()));
            }
        }
    }
    parts.reverse();
    (base, parts)
}

fn walk(path: &Path, cwd: &Path, guards: &[SafeguardLocated]) -> Result<SafeguardJudged, String> {
    let (mut here, mut pending) = split(&safeguard_lexical(path, cwd)?);
    let mut links = 0;
    let mut on_disk = true;
    while let Some(part) = pending.pop() {
        if part.as_os_str() == ".." {
            here.pop();
            continue;
        }
        if part.as_os_str() == "." {
            continue;
        }
        here.push(&part);
        let located = SafeguardLocated::lexical(&here);
        if let Some(index) = guards
            .iter()
            .position(|guard| located.is_at_or_inside(guard))
        {
            return Ok(SafeguardJudged::Guarded(index));
        }
        if !on_disk {
            continue;
        }
        let kind = match fs::symlink_metadata(&here) {
            Ok(meta) => meta.file_type(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                on_disk = false;
                continue;
            }
            Err(error) => return Err(format!("{} cannot be read: {error}", here.display())),
        };
        if kind.is_symlink() {
            links += 1;
            if links > MAX_LINKS {
                return Err(format!("more than {MAX_LINKS} links at {}", here.display()));
            }
            let target = fs::read_link(&here)
                .map_err(|error| format!("link {} cannot be read: {error}", here.display()))?;
            here.pop();
            let (base, parts) = split(&safeguard_lexical(&target, &here)?);
            here = base;
            pending.extend(parts);
        } else {
            let real = fs::canonicalize(&here)
                .map_err(|error| format!("{} cannot be resolved: {error}", here.display()))?;
            here = without_long_prefix(&real);
        }
    }
    Ok(SafeguardJudged::At(SafeguardLocated::lexical(&here)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_home_parsers_handle_posix_bsd_and_dscl_records() {
        assert_eq!(
            uid_from_proc_status("Name:\tgateway\nUid:\t1000\t1000\t1000\t1000\n").as_deref(),
            Some("1000")
        );
        let passwd = "# system accounts\n\nmalformed_line\nroot:x:0:0:root:/root:/bin/sh\nandrew:x:1000:1000:Andrew:/home/andrew:/bin/zsh\n";
        assert_eq!(
            posix_passwd_home(passwd, "1000"),
            Some(PathBuf::from("/home/andrew"))
        );
        assert_eq!(posix_passwd_home(passwd, "9999"), None);

        let bsd = "# OpenDirectory\nandrew:*:501:20::0:0:Andrew:/Users/andrew:/bin/zsh\n";
        assert_eq!(
            bsd_passwd_home(bsd, "501"),
            Some(PathBuf::from("/Users/andrew"))
        );
        assert_eq!(bsd_passwd_home(bsd, "502"), None);

        assert_eq!(
            dscl_home("NFSHomeDirectory: /Users/andrew\n"),
            Some(PathBuf::from("/Users/andrew"))
        );
        assert_eq!(
            dscl_home("NFSHomeDirectory:\n /Users/space home\n"),
            Some(PathBuf::from("/Users/space home"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_real_home_resolves_current_account_without_home_env() {
        let home = unix_real_home().unwrap();
        assert!(home.is_absolute(), "{home:?}");
    }
}
