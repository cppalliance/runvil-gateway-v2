use super::decided;
use super::hop_allowed;
use reqwest::Url;
use std::ffi::OsString;
#[test]
fn e1_23_c14_1_the_variable_decides_only_with_usable_text() {
    let given = |text: &str| decided(Some(OsString::from(text)));
    assert_eq!(
        given("http://127.0.0.1:9/s.json").as_deref(),
        Some("http://127.0.0.1:9/s.json")
    );
    assert_eq!(
        given("  https://a.example/s.json "),
        Some("https://a.example/s.json".to_owned())
    );
    assert_eq!(given(""), None);
    assert_eq!(given("   "), None);
    assert_eq!(decided(None), None);
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        // A lone surrogate is not text.
        assert_eq!(decided(Some(OsString::from_wide(&[0xd800]))), None);
    }
}

#[test]
fn s16_29_e1_23_d439_each_redirect_hop_is_https_and_passes_the_address_checks() {
    let url = |text: &str| Url::parse(text).unwrap();
    let start = url("https://github.com/cppalliance/x.json");
    assert!(hop_allowed(&start, &url("https://objects.example.com/x")));
    // Plain http elsewhere is refused (E-1.23).
    assert!(!hop_allowed(&start, &url("http://objects.example.com/x")));
    // Metadata and nearby addresses (S-16.24, decision 439).
    for refused in [
        "https://169.254.169.254/latest",
        "https://metadata.google.internal/x",
        "https://192.168.1.10/x",
        "https://localhost/x",
        "https://[::1]/x",
    ] {
        assert!(!hop_allowed(&start, &url(refused)), "{refused}");
    }
    // A hop on the start address's own server stays allowed (a local
    // stand-in named by the variable).
    let local = url("http://127.0.0.1:4000/sheet.json");
    assert!(hop_allowed(
        &local,
        &url("http://127.0.0.1:4000/other.json")
    ));
    assert!(!hop_allowed(
        &local,
        &url("http://127.0.0.1:4001/other.json")
    ));
    assert!(!hop_allowed(
        &local,
        &url("https://127.0.0.1:4000/other.json")
    ));
}

#[test]
fn s16_29_the_route_tests_sheet_is_local_and_in_the_temporary_folder() {
    let sheets = super::Sheets::for_tests();
    assert_eq!(
        sheets.address(),
        "http://127.0.0.1:9/cloud-provider-models.json"
    );
    assert!(sheets.copy.starts_with(std::env::temp_dir()));
    assert!(!sheets.copy.parent().unwrap().exists());
}
