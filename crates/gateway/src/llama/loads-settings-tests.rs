use crate::settings::Loading;
use crate::settings::apply::take_effect;
use crate::settings::live::CoResidency;
use crate::settings::live::Live;
/// The settings `[local]` writes, from a file with the key.
fn read(local: &str) -> crate::settings::Settings {
    let text = format!("config-version = 0\n[server]\napi_key = \"the-key\"\n[local]\n{local}");
    crate::settings::parse(std::path::Path::new("g.toml"), &text).unwrap()
}

#[test]
fn s2_23_s10_11_the_loading_keys_are_read_at_start_and_taken_at_apply() {
    let gate = crate::http::tests::gate(true);
    // Before anything is told: the defaults.
    assert_eq!(gate.loads.loading(), Loading::default());
    let first = read("max_loaded_models = 2\nload_on_request = true\n");
    gate.loads.set_loading(first.loading);
    let loading = gate.loads.loading();
    assert_eq!(loading.max_loaded_models, 2);
    assert!(loading.load_on_request);
    // An apply replaces them.
    let live = Live::new(first);
    let later = read("max_loaded_models = 0\nco_residency = \"fit\"\n");
    take_effect(&gate, &live, later, &gateway_platform::Secrets::default());
    let loading = gate.loads.loading();
    assert_eq!(loading.max_loaded_models, 0);
    assert_eq!(loading.co_residency, CoResidency::Fit);
    assert!(!loading.load_on_request);
}
