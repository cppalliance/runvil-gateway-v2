use super::answer;
use crate::settings::stage::review::Change;
use crate::settings::view::entries::Applies;
fn change(path: &str, applies: Applies) -> Change {
    Change::new(
        path,
        (serde_json::Value::Null, serde_json::Value::Null),
        applies,
        false,
    )
}

#[test]
fn s2_9_reloaded_and_restart_required_follow_the_rows() {
    assert_eq!(answer(&[]), (false, false));
    let at_once = change("local_model.n", Applies::Apply);
    let next_load = change("local_model.m.context", Applies::NextLoad);
    let next_start = change("profile.default.models", Applies::NextStart);
    let not_yet = change("hf.cache_dir", Applies::NextStart);
    assert_eq!(answer(std::slice::from_ref(&at_once)), (true, false));
    assert_eq!(answer(&[next_load]), (true, false));
    assert_eq!(answer(std::slice::from_ref(&next_start)), (false, true));
    assert_eq!(answer(&[not_yet]), (false, true));
    assert_eq!(answer(&[at_once, next_start]), (true, true));
}

#[test]
fn s2_25_s2_2_after_an_apply_the_token_is_the_file_s_then_hf_token_then_the_saved_one() {
    use std::path::Path;

    use super::own_hf_token;
    use crate::llama::scratch::Scratch;
    use gateway_secrets::{HF_TOKEN, SecretStore as Store};

    let scratch = Scratch::new("effects-own-hf-token");
    std::fs::create_dir_all(scratch.join("state")).unwrap();
    let store = Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("state").join("secret.key"),
    );
    store.save(HF_TOKEN, "hf_saved_after_apply").unwrap();
    let path = Path::new("gateway.toml");
    let with_file = "config-version = 0\n[hf]\ntoken = \"hf_file_after_apply\"\n";
    let mut in_file = crate::settings::parse(path, with_file).unwrap();
    in_file.saved = store.read();
    let mut no_file = crate::settings::parse(path, "config-version = 0\n").unwrap();
    no_file.saved = store.read();
    let variable =
        |name: &str| (name == "HF_TOKEN").then(|| " hf_variable_after_apply ".to_owned());
    let unset = |_: &str| None;
    let blank = |_: &str| Some("  ".to_owned());
    assert_eq!(
        own_hf_token(&in_file, &variable).as_deref(),
        Some("hf_file_after_apply")
    );
    assert_eq!(
        own_hf_token(&no_file, &variable).as_deref(),
        Some("hf_variable_after_apply")
    );
    assert_eq!(
        own_hf_token(&no_file, &unset).as_deref(),
        Some("hf_saved_after_apply")
    );
    assert_eq!(
        own_hf_token(&no_file, &blank).as_deref(),
        Some("hf_saved_after_apply")
    );
    let mut nothing = crate::settings::parse(path, "config-version = 0\n").unwrap();
    nothing.saved = gateway_secrets::Saved::default();
    assert_eq!(own_hf_token(&nothing, &unset), None);
    drop(scratch);
}

#[tokio::test]
async fn s2_23_stats_interval_seconds_read_and_changed_at_once_by_an_apply() {
    use crate::settings::apply::take_effect;
    use crate::settings::live::Live;
    let read = |text: &str| crate::settings::parse(std::path::Path::new("g.toml"), text).unwrap();
    let head = "config-version = 0\n[server]\napi_key = \"the-key\"\n";
    let default = read(head);
    assert_eq!(default.stats_interval_seconds, 10);
    let off = read(&format!("{head}[local]\nstats_interval_seconds = 0\n"));
    assert_eq!(off.stats_interval_seconds, 0);
    let gate = crate::http::tests::gate(true);
    assert_eq!(gate.speed.seconds(), 10);
    let live = Live::new(default);
    take_effect(&gate, &live, off, &gateway_platform::Secrets::default());
    assert_eq!(gate.speed.seconds(), 0);
    let three = read(&format!(
        "{head}max_request_mb = 32\n[local]\nstats_interval_seconds = 3\n"
    ));
    take_effect(&gate, &live, three, &gateway_platform::Secrets::default());
    assert_eq!(gate.speed.seconds(), 3);
    assert_eq!(gate.request_limit(), 32 * 1024 * 1024);
}
