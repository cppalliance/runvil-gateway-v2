//! E-1.6, E-1.8: a write's own refusals.

use super::disk_error;
#[test]
fn e1_8_e1_6_models_on_disk_that_cannot_be_read_are_config_read_error() {
    let error = disk_error(
        "acme/Big-GGUF:Q4_K_M",
        "the models folder did not answer in time",
    );
    assert_eq!(error.status().as_u16(), 500);
    assert_eq!(error.code(), "config_read_error");
    let object = error.object();
    assert_eq!(object["type"], "server_error");
    assert!(!object["message"].as_str().unwrap().contains("in time"));
}
