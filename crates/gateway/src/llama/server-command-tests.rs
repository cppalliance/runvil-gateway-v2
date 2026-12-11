use super::command;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Path;
#[test]
fn s1_7_s11_6_the_key_and_the_loads_environment_are_set() {
    let env = [(OsString::from("CUDA_VISIBLE_DEVICES"), OsString::from("-1"))];
    let args = [OsString::from("--metrics")];
    let built = command(
        Path::new("llama-server"),
        &args,
        "k".repeat(64).as_str(),
        (&[], &env),
    );
    let set: Vec<(&OsStr, Option<&OsStr>)> = built.get_envs().collect();
    let key = "k".repeat(64);
    assert!(
        set.contains(&(OsStr::new("LLAMA_API_KEY"), Some(OsStr::new(&key)))),
        "{set:?}"
    );
    assert!(
        set.contains(&(OsStr::new("CUDA_VISIBLE_DEVICES"), Some(OsStr::new("-1")))),
        "{set:?}"
    );
    assert_eq!(set.len(), 2, "{set:?}");
    let given: Vec<&OsStr> = built.get_args().collect();
    assert_eq!(given, [OsStr::new("--metrics")]);
    // Without a load environment, only the key.
    let built = command(Path::new("llama-server"), &args, "k", (&[], &[]));
    assert_eq!(built.get_envs().count(), 1);
}

#[test]
fn s9_9_s1_7_the_model_server_is_started_with_the_public_name() {
    let file = r"C:\Users\someone\.runvil\models\Hand-Q4_K_M.gguf";
    let given = super::arguments(file, Path::new(file), 8123, &[]);
    let at = given.iter().position(|arg| arg == "--alias").unwrap();
    assert_eq!(given[at + 1], "Hand-Q4_K_M");
    assert!(
        !given
            .iter()
            .skip(at + 1)
            .any(|arg| arg.to_string_lossy().contains("someone")),
        "{given:?}"
    );
    // Other names are their own public names.
    for name in ["m:Q4", "acme/Tiny-GGUF:Q4_K_M"] {
        let given = super::arguments(name, Path::new("C:/m.gguf"), 1, &[]);
        assert_eq!(given[7], name);
        assert_eq!(super::server_name(name), name);
    }
    assert_eq!(super::server_name(file), "Hand-Q4_K_M");
}

#[test]
fn s1_7_s11_23_the_models_env_comes_after_the_key_and_may_replace_it() {
    let env = [
        (OsString::from("LLAMA_API_KEY"), OsString::from("own")),
        (OsString::from("RGW_A"), OsString::from("one")),
    ];
    let built = command(Path::new("llama-server"), &[], "k", (&[], &env));
    let set: Vec<(&OsStr, Option<&OsStr>)> = built.get_envs().collect();
    assert!(
        set.contains(&(OsStr::new("LLAMA_API_KEY"), Some(OsStr::new("own")))),
        "{set:?}"
    );
    assert!(
        set.contains(&(OsStr::new("RGW_A"), Some(OsStr::new("one")))),
        "{set:?}"
    );
    assert_eq!(set.len(), 2, "{set:?}");
}

#[test]
fn s11_10_s11_23_inherited_memory_variables_are_removed_and_env_may_set_them_again() {
    let removed = [
        OsString::from("LLAMA_ARG_MLOCK"),
        OsString::from("LLAMA_ARG_MMAP"),
    ];
    let env = [(OsString::from("LLAMA_ARG_MMAP"), OsString::from("1"))];
    let built = command(Path::new("llama-server"), &[], "k", (&removed, &env));
    let set: Vec<(&OsStr, Option<&OsStr>)> = built.get_envs().collect();
    assert!(
        set.contains(&(OsStr::new("LLAMA_ARG_MLOCK"), None)),
        "{set:?}"
    );
    assert!(
        set.contains(&(OsStr::new("LLAMA_ARG_MMAP"), Some(OsStr::new("1")))),
        "{set:?}"
    );
    assert_eq!(set.len(), 3, "{set:?}");
}
