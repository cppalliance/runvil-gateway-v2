use super::INSTALL_STT;
use super::INSTALLER_KEY;
use super::RUN_KEY;
use super::RUN_VALUE;
use super::Registry;
use super::StandIn;
use super::Value;
use super::installer_speech;
use super::launches_at_login;
use super::login_entry;
use super::set_launch_at_login;
use crate::settings::Speech;
use std::io;
use std::path::Path;
const PROGRAM: &str = r"C:\Program Files\Runvil\runvil-gateway.exe";

#[test]
fn c3_10_the_login_entry_is_the_contracts_key_value_and_command_line() {
    assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    assert_eq!(RUN_VALUE, "RunvilGateway");
    assert_eq!(
        login_entry(Path::new(PROGRAM)),
        r#""C:\Program Files\Runvil\runvil-gateway.exe" --login"#
    );
}

#[test]
fn c3_10_ticking_writes_the_entry_and_unticking_removes_it() {
    let registry = StandIn::default();
    assert!(!launches_at_login(&registry));
    set_launch_at_login(&registry, Path::new(PROGRAM), true).unwrap();
    assert!(launches_at_login(&registry));
    assert_eq!(
        registry.get(RUN_KEY, RUN_VALUE).unwrap(),
        Some(Value::Text(login_entry(Path::new(PROGRAM))))
    );
    // Ticking again writes the same entry.
    set_launch_at_login(&registry, Path::new(PROGRAM), true).unwrap();
    assert_eq!(registry.len(), 1);
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
    assert!(!launches_at_login(&registry));
    assert_eq!(registry.get(RUN_KEY, RUN_VALUE).unwrap(), None);
    assert_eq!(registry.len(), 0);
    // Unticking with no entry is fine.
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
}

#[test]
fn c3_10_the_tick_reads_the_entry_from_the_registry_only() {
    let registry = StandIn::default();
    // An entry written by someone else (an older Gateway, by hand) counts.
    registry
        .set_text(RUN_KEY, RUN_VALUE, r#""D:\old\runvil-gateway.exe" --login"#)
        .unwrap();
    assert!(launches_at_login(&registry));
    // Unticking removes it by its name, as the uninstaller does.
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
    assert!(!launches_at_login(&registry));
    // Another program's entry is not the Gateway's.
    registry.set_text(RUN_KEY, "SomethingElse", "x").unwrap();
    assert!(!launches_at_login(&registry));
}

/// A registry that cannot be read or written.
struct Broken;

impl Registry for Broken {
    fn get(&self, _: &str, _: &str) -> io::Result<Option<Value>> {
        Err(io::Error::other("access denied"))
    }
    fn set_text(&self, _: &str, _: &str, _: &str) -> io::Result<()> {
        Err(io::Error::other("access denied"))
    }
    fn remove(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::Error::other("access denied"))
    }
}

#[test]
fn c3_10_c3_11_a_registry_that_cannot_be_read_counts_as_no_entry() {
    assert!(!launches_at_login(&Broken));
    assert!(set_launch_at_login(&Broken, Path::new(PROGRAM), true).is_err());
    assert!(set_launch_at_login(&Broken, Path::new(PROGRAM), false).is_err());
    assert_eq!(installer_speech(&Broken), Speech::Included);
}

#[test]
fn c3_11_the_installers_speech_choice_is_read_from_its_value() {
    assert_eq!(INSTALLER_KEY, r"Software\Runvil\Runvil");
    assert_eq!(INSTALL_STT, "InstallSTT");
    let registry = StandIn::default();
    // Absent: speech is included (and runs outside the installer).
    assert_eq!(installer_speech(&registry), Speech::Included);
    registry.set(INSTALLER_KEY, INSTALL_STT, Value::Number(0));
    assert_eq!(installer_speech(&registry), Speech::Declined);
    // Only DWORD 0 declines.
    for other in [Value::Number(1), Value::Text("0".to_owned()), Value::Other] {
        registry.set(INSTALLER_KEY, INSTALL_STT, other.clone());
        assert_eq!(installer_speech(&registry), Speech::Included, "{other:?}");
    }
}
