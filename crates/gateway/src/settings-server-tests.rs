use super::parse;
use std::path::Path;
fn read(server: &str) -> super::Settings {
    parse(
        Path::new("s.toml"),
        &format!("config-version = 0\n[server]\napi_key = \"k\"\n{server}"),
    )
    .unwrap()
}

#[test]
fn s2_21_trust_loopback_is_on_unless_turned_off() {
    assert!(read("").trust_loopback);
    assert!(read("trust_loopback = true\n").trust_loopback);
    assert!(!read("trust_loopback = false\n").trust_loopback);
}

#[test]
fn s2_28_home_network_access_is_off_by_default_on_port_8090() {
    let settings = read("");
    assert_eq!(settings.home_network, None);
    assert_eq!(read("lan_port = 9000\n").home_network, None);
    assert_eq!(read("lan_access = true\n").home_network, Some(8090));
    assert_eq!(
        read("lan_access = true\nlan_port = 9000\n").home_network,
        Some(9000)
    );
    assert_eq!(
        read("lan_access = false\nlan_port = 9000\n").home_network,
        None
    );
}

#[test]
fn e1_23_the_log_level_is_read_with_info_by_default() {
    use tracing::level_filters::LevelFilter;
    assert_eq!(read("").log_level, LevelFilter::INFO);
    for (written, level) in [
        ("error", LevelFilter::ERROR),
        ("warn", LevelFilter::WARN),
        ("info", LevelFilter::INFO),
        ("debug", LevelFilter::DEBUG),
        ("trace", LevelFilter::TRACE),
    ] {
        assert_eq!(
            read(&format!("log_level = \"{written}\"\n")).log_level,
            level
        );
    }
}
