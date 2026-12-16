use super::Facts;
use super::report;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use serde_json::json;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
fn places(home: &str) -> Places {
    Places::from_env(|name| (name == HOME_VARIABLE).then(|| OsString::from(home))).unwrap()
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn s1_27_the_report_names_each_place_in_the_spec_order() {
    let places = places("h");
    let there = [places.settings_file.clone(), places.rotated_log(2)];
    let exists = |path: &Path| there.iter().any(|known| known == path);
    let running = |file: &Path| file == places.discovery_file;
    let facts = Facts {
        places: Some(&places),
        config_without_home: Some(PathBuf::from("ignored.toml")),
        exists: &exists,
        running: &running,
    };
    let rotated = |n: usize| json!({"path": text(&places.rotated_log(n)), "exists": n == 2});
    let value = serde_json::to_value(report(&facts)).unwrap();
    assert_eq!(
        value,
        json!({
            "state_dir": text(&places.state_dir),
            "config": {"path": text(&places.settings_file), "exists": true},
            "logs": {
                "current": {"path": text(&places.log_file), "exists": false},
                "retained": [rotated(1), rotated(2), rotated(3), rotated(4), rotated(5)],
            },
            "connection_file": {"path": text(&places.discovery_file), "exists": false},
            "running": true,
            "version": env!("CARGO_PKG_VERSION"),
        })
    );
    let keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    assert_eq!(
        keys,
        [
            "state_dir",
            "config",
            "logs",
            "connection_file",
            "running",
            "version"
        ]
    );
}

#[test]
fn s1_27_with_no_home_folder_every_place_under_it_is_null() {
    let asked = std::cell::Cell::new(false);
    let running = |_: &Path| {
        asked.set(true);
        true
    };
    let nowhere = json!({"path": null, "exists": false});
    for (config, expected) in [
        (None, nowhere.clone()),
        (
            Some(PathBuf::from("found.toml")),
            json!({"path": "found.toml", "exists": true}),
        ),
    ] {
        let facts = Facts {
            places: None,
            config_without_home: config,
            exists: &|_| true,
            running: &running,
        };
        assert_eq!(
            serde_json::to_value(report(&facts)).unwrap(),
            json!({
                "state_dir": null,
                "config": expected,
                "logs": {"current": nowhere, "retained": [nowhere, nowhere, nowhere, nowhere, nowhere]},
                "connection_file": nowhere,
                "running": false,
                "version": env!("CARGO_PKG_VERSION"),
            })
        );
    }
    assert!(!asked.get(), "no discovery file to look at");
}

#[test]
#[cfg(windows)]
fn s1_27_s2_18_a_place_on_another_computer_or_a_device_is_never_looked_at() {
    let file =
        std::env::temp_dir().join(format!("rgw-unit-diagnostics-{}.toml", std::process::id()));
    std::fs::write(&file, "").unwrap();
    assert!(super::there(&file));
    // A device path to the same file: judged from its text, never looked at.
    assert!(!super::there(Path::new(&format!(
        r"\??\{}",
        file.display()
    ))));
    std::fs::remove_file(&file).unwrap();
    assert!(!file.exists());
}
