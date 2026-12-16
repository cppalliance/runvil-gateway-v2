//! Checks the built executable, so Cargo prepares the same binary used by conformance.

#[cfg(test)]
#[path = "../../gateway-platform/src/scratch-tests.rs"]
mod scratch;

#[test]
fn r41_3_version_checks_the_safeguard_before_reading_settings() {
    use std::process::Command;
    use std::time::Duration;

    let home = scratch::Scratch::new("version_checks_the_safeguard");
    let temp = home.join("temp");
    std::fs::create_dir(&temp).unwrap();
    for (profile, accepted) in [(home.join("outside"), false), (temp.join("home"), true)] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_runvil-gateway"));
        command
            .env_clear()
            .current_dir(home.path())
            .arg("--version");
        for name in ["SystemRoot", "SystemDrive", "windir"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        for name in ["HOME", "USERPROFILE"] {
            command.env(name, &profile);
        }
        for name in ["TMPDIR", "TMP", "TEMP"] {
            command.env(name, &temp);
        }
        let (status, output) = gateway_platform::run_with_limit(
            command,
            Duration::from_secs(5),
            Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(status.success(), accepted, "{output}");
        assert_eq!(output.contains("test safeguard"), !accepted, "{output}");
        assert!(!profile.exists(), "--version must not create a profile");
    }
}
