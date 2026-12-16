use super::hide_written_keys;
use std::path::Path;
#[test]
fn s3_15_toml_errors_never_quote_a_header_or_env_value() {
    // OVERNIGHT-DECISIONS.md 397: header and `env` values are keys too.
    for (text, value) in [
        (
            "config-version = 0\n[[endpoint]]\nid = \"e\"\nheaders = { X-Key = header-secret-1 }\n",
            "header-secret-1",
        ),
        (
            "config-version = 0\n[[endpoint]]\nid = \"e\"\nheaders.X-Key = header-secret-2\n",
            "header-secret-2",
        ),
        (
            "config-version = 0\n[[local_model]]\nname = \"m\"\n[local_model.env]\nVAR = env-secret-3\n",
            "env-secret-3",
        ),
        (
            "config-version = 0\n[[local_model]]\nname = \"m\"\nenv = { VAR = \"ok\", B = env-secret-4 }\n",
            "env-secret-4",
        ),
    ] {
        let error = super::parse(Path::new("s.toml"), text)
            .unwrap_err()
            .to_string();
        assert!(!error.contains(value), "{value} is in {error:?}");
    }
    // Names stay; a value outside those tables is not hidden.
    let text = "[[endpoint]]\nheaders = { X-Key = \"v-1\" }\n[server]\nbind = \"b-2\"\n";
    assert_eq!(
        hide_written_keys("X-Key v-1 b-2", text),
        "X-Key <redacted> b-2"
    );
}
