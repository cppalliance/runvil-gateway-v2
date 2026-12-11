use super::schema;
use serde_json::Value;
use std::path::Path;
/// The committed schema file, beside the docs.
const COMMITTED: &str = "../../docs/sheet.schema.json";

fn committed_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(COMMITTED)
}

#[test]
fn c14_2_r69_the_sheet_schema_defs_equal_the_publisher_s() {
    let publisher: Value =
        serde_json::from_str(include_str!("sheet/publisher-schema.json")).unwrap();
    let ours = schema();
    assert_eq!(ours["$defs"], publisher["$defs"]);
}

#[test]
fn c14_2_r69_the_committed_schema_file_is_current() {
    let made = format!("{}\n", serde_json::to_string_pretty(&schema()).unwrap());
    if std::env::var_os("RUNVIL_BLESS_SHEET_SCHEMA").is_some() {
        std::fs::write(committed_path(), &made).unwrap();
    }
    let committed = std::fs::read_to_string(committed_path()).unwrap_or_default();
    assert_eq!(
        committed.replace("\r\n", "\n"),
        made,
        "docs/sheet.schema.json is out of date: run this test with RUNVIL_BLESS_SHEET_SCHEMA=1"
    );
}
