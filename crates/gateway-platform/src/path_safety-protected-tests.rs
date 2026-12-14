use super::credential_folder;
use super::is_private;
use super::never_walked;
use super::private_problem;
#[cfg(windows)]
use super::system_folder;
#[cfg(windows)]
use std::ffi::OsString;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[test]
fn s2_19_a_part_named_as_a_private_folder_is_refused_any_case() {
    for text in [
        "C:/Users/someone/.unsloth",
        "C:/Users/someone/.UNSLOTH/models",
        "/home/someone/.Unsloth/llama.cpp",
        "~/.unsloth",
        ".unsloth",
        "D:/data/.unsloth/studio/model.gguf",
    ] {
        assert!(is_private(Path::new(text)), "{text}");
    }
    for text in [
        "C:/Users/someone/unsloth",
        "C:/Users/someone/.unsloth-old",
        "C:/models/my.unsloth",
        "C:/Users/someone/.cache/huggingface/hub",
        "C:/Users/someone/.studio_links",
    ] {
        assert!(!is_private(Path::new(text)), "{text}");
    }
    // Windows drops a part's trailing dots and spaces, so such a part leads
    // into the folder all the same.
    #[cfg(windows)]
    for text in [
        r"C:\Users\someone\.unsloth.\models",
        r"C:\Users\someone\.unsloth  ",
    ] {
        assert!(is_private(Path::new(text)), "{text}");
    }
    // Nor does a stream name after `:`, which Windows opens all the same.
    #[cfg(windows)]
    for text in [
        "C:/Users/me/.unsloth::$INDEX_ALLOCATION/models",
        r"C:\Users\me\.unsloth:stream",
        r"C:\Users\me\.UNSLOTH.:x\models",
        r"\\?\C:\Users\me\.unsloth::$INDEX_ALLOCATION",
    ] {
        assert!(is_private(Path::new(text)), "{text}");
    }
    assert_eq!(
        private_problem("local.cache_dir", "C:/x/.unsloth"),
        "local.cache_dir (C:/x/.unsloth) is inside another app's private folder, which the Gateway never reads or writes."
    );
}

#[test]
fn s2_19_dot_dot_is_worked_out_before_judging() {
    for text in ["C:/x/.unsloth/../models", "C:/x/./.unsloth/./../models"] {
        assert!(!is_private(Path::new(text)), "{text}");
    }
    for text in [
        "C:/x/models/../.unsloth",
        "C:/x/./.unsloth/sub/..",
        "../../.unsloth/models",
        "C:/x/a/b/../../.unsloth/c",
    ] {
        assert!(is_private(Path::new(text)), "{text}");
    }
}

#[test]
fn s2_19_a_resolved_path_leading_into_one_is_refused() {
    // Where a path leads once the disk has resolved it (links followed) is
    // judged by the same check. The resolved text is passed in: no such
    // folder is ever made (PLAN-22.md question 3).
    assert!(is_private(Path::new("/home/someone/.unsloth/studio")));
    #[cfg(windows)]
    {
        assert!(is_private(Path::new(
            r"\\?\C:\Users\someone\.unsloth\llama.cpp"
        )));
        assert!(!is_private(Path::new(r"\\?\C:\Users\someone\models")));
    }
}

#[cfg(windows)]
#[test]
fn s2_19_system_folders_on_windows() {
    let var = |name: &str| match name {
        "SystemRoot" => Some(OsString::from(r"D:\WinNT")),
        "ProgramFiles" => Some(OsString::from(r"D:\Apps")),
        _ => None,
    };
    let win = Some(PathBuf::from(r"D:\WinNT"));
    // Equal or inside, letter case ignored, `..` and the long-path form
    // worked out.
    assert_eq!(system_folder(Path::new(r"d:\winnt"), &var), win);
    assert_eq!(system_folder(Path::new(r"D:\WINNT\System32\m"), &var), win);
    assert_eq!(system_folder(Path::new(r"D:\m\..\WinNT\x"), &var), win);
    assert_eq!(system_folder(Path::new(r"\\?\D:\WinNT\x"), &var), win);
    assert_eq!(
        system_folder(Path::new(r"D:\Apps\Tool"), &var),
        Some(PathBuf::from(r"D:\Apps"))
    );
    // `%ProgramFiles(x86)%` not set: its usual place.
    assert_eq!(
        system_folder(Path::new(r"C:\Program Files (x86)\Steam"), &var),
        Some(PathBuf::from(r"C:\Program Files (x86)"))
    );
    for text in [r"D:\WinNT2\x", r"C:\Windows\x", r"D:\models", r"D:\"] {
        assert_eq!(system_folder(Path::new(text), &var), None, "{text}");
    }
    // `%SystemRoot%` not set: `C:\Windows`.
    let none = |_: &str| None;
    assert_eq!(
        system_folder(Path::new(r"c:\windows\temp"), &none),
        Some(PathBuf::from(r"C:\Windows"))
    );
    assert_eq!(
        system_folder(Path::new(r"C:\Program Files\x"), &none),
        Some(PathBuf::from(r"C:\Program Files"))
    );
}

#[test]
fn s2_19_credential_folder_names() {
    for name in [
        ".aws",
        ".azure",
        ".config",
        ".docker",
        ".gcloud",
        ".huggingface",
        ".kaggle",
        ".kube",
        ".local",
        ".modelscope",
        ".ngc",
        ".gnupg",
        ".pki",
        ".ssh",
        "keychains",
        "keyrings",
        ".1password",
        "1password",
        ".bitwarden",
        "bitwarden",
        ".password-store",
        ".mozilla",
        "mozilla",
        ".thunderbird",
        "thunderbird",
    ] {
        let inside = format!("C:/Users/x/{name}/models");
        assert!(credential_folder(Path::new(&inside)), "{inside}");
        let upper = format!("C:/Users/x/{}", name.to_uppercase());
        assert!(credential_folder(Path::new(&upper)), "{upper}");
    }
    for text in [
        "C:/Users/x/.cache/huggingface/hub",
        "C:/Users/x/AppData/Local/models",
        "C:/Users/x/ssh",
        "C:/Users/x/.ssh-models",
        "C:/models/my.aws",
        "C:/Users/x/.ssh/../models",
    ] {
        assert!(!credential_folder(Path::new(text)), "{text}");
    }
}

#[test]
fn r56_link_folders_and_private_folders_are_never_walked() {
    let links = Path::new("C:/h/.runvil/runtime/ollama-links");
    for text in [
        "D:/models/.studio_links",
        "D:/models/.Studio_Links/x",
        "C:/h/.runvil/runtime/ollama-links",
        "C:/h/.runvil/runtime/ollama-links/0123456789abcdef",
        "C:/h/.runvil/runtime/x/../ollama-links",
        "D:/x/.unsloth",
    ] {
        assert!(never_walked(Path::new(text), links), "{text}");
    }
    #[cfg(windows)]
    assert!(never_walked(
        Path::new(r"c:\H\.RUNVIL\runtime\Ollama-Links\abc"),
        links
    ));
    for text in [
        "C:/h/.runvil/runtime",
        "C:/h/.runvil/runtime/ollama-links-old",
        "D:/models/studio_links",
        "D:/models",
    ] {
        assert!(!never_walked(Path::new(text), links), "{text}");
    }
}
