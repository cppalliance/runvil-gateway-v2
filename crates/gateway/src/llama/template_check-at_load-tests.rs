use super::allowed;
use super::before_load;
use crate::library::Library;
use crate::llama::loads::Loads;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::settings::LocalModel;
use axum::http::StatusCode;
use std::sync::Arc;
use std::time::Duration;
/// The refusal of the `include` statement in S-11.20's words.
const INCLUDE: &str = "Line 1: 'include' can't be used: llama-server's template engine doesn't support it (only set, if, for, macro, call, filter, break, continue, and generation).";

/// The entry `m` written `lines` after its name and source.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

#[test]
fn s11_21_the_template_a_load_would_use_is_checked() {
    let bad = entry("chat_template = '''{% include 'x' %}'''\n");
    assert_eq!(
        before_load(&bad),
        Err(format!(
            "The chat template given for 'm' can't be used: {INCLUDE}"
        ))
    );
    assert_eq!(before_load(&entry("")), Ok(()));
    assert_eq!(before_load(&entry("chat_template = \"   \"\n")), Ok(()));
    assert_eq!(
        before_load(&entry("chat_template = '''{{ messages }}'''\n")),
        Ok(())
    );
    // Not used, so not checked: a template named in `extra_args` wins; a
    // template file is the model server's to read.
    assert_eq!(
        before_load(&entry(
            "chat_template = '''{% include 'x' %}'''\nextra_args = [\"--chat-template-file\", \"t\"]\n"
        )),
        Ok(())
    );
    assert_eq!(
        before_load(&entry("chat_template_file = \"C:/t/bad.jinja\"\n")),
        Ok(())
    );
}

#[tokio::test]
async fn s11_21_a_refusal_is_400_invalid_chat_template() {
    let refused = allowed(&entry("chat_template = '''{% endif %}'''\n"))
        .await
        .unwrap_err();
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let object = refused.object();
    assert_eq!(object["type"], "invalid_request_error");
    assert_eq!(object["code"], "invalid_chat_template");
    assert_eq!(
        object["message"],
        "The chat template given for 'm' can't be used: Line 1: syntax error: unknown statement endif"
    );
    assert!(allowed(&entry("")).await.is_ok());
}

#[tokio::test]
async fn s11_21_s10_28_a_load_is_refused_before_anything_else_and_changes_no_state() {
    let scratch = crate::llama::scratch::Scratch::new("template-before-load");
    let model = LocalModel {
        source: scratch.join("m.gguf").display().to_string(),
        ..entry("chat_template = '''{% include 'x' %}'''\n")
    };
    std::fs::write(scratch.join("m.gguf"), b"GGUF").unwrap();
    let models = Models::new(["m".to_owned()], 0);
    let library =
        Arc::new(Library::new(scratch.join("models"), vec![model], models.clone()).unwrap());
    // No model server program is known yet: a load that went past the
    // check would wait for start-up to look for one.
    let loads = Arc::new(Loads::for_tests(models.clone(), library));
    let load = loads.load_noting("m", (false, crate::hf::Whose::Nobody), &|| {});
    let refused = tokio::time::timeout(Duration::from_secs(10), load)
        .await
        .expect("the check comes first")
        .unwrap_err();
    assert_eq!(refused.object()["code"], "invalid_chat_template");
    assert_eq!(models.state("m"), Some((State::Unloaded, None)));
}
