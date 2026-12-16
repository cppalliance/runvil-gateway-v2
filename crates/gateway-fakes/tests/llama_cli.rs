//! Exercises the real fake executable and makes Cargo prepare fixture binaries.

#[test]
fn version_records_the_probe_without_starting_a_model() {
    let dir = gateway_fakes::TestDir::new("version_records_the_probe").unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_fake-llama-server"));
    command.env_clear();
    for name in ["SystemRoot", "SystemDrive", "windir"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command
        .arg("--version")
        .current_dir(dir.path())
        .env(gateway_fakes::llama::STATE_DIR_VARIABLE, dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("version: 1 (fake)"));
    let starts = std::fs::read_to_string(dir.join(gateway_fakes::llama::RUNS_FILE)).unwrap();
    let rows: Vec<serde_json::Value> = starts
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    assert!(rows[0]["api_key"].is_null());
    assert!(
        rows[0]["start"].is_null(),
        "a version probe must not serve a model"
    );
    dir.remove().unwrap();
}
