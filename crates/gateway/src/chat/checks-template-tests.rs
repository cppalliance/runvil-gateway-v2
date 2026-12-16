//! S-5.12: which template a model that is not running is judged by.

use super::Given;
use super::read;
use super::template_given;
use crate::settings::LocalModel;
use crate::settings::Written;
fn entry(args: &[&str]) -> LocalModel {
    LocalModel {
        extra_args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..LocalModel::default()
    }
}

fn text(template_given: &Given) -> Option<&str> {
    match template_given {
        Given::Text(text) => Some(text),
        _ => None,
    }
}

fn file(template_given: &Given) -> Option<&str> {
    match template_given {
        Given::File(path) => Some(path),
        _ => None,
    }
}

#[test]
fn s5_12_a_model_with_no_template_in_its_settings_is_judged_by_its_header() {
    assert!(matches!(
        template_given(&entry(&["-c", "4096"])),
        Given::Nothing
    ));
}

#[test]
fn s5_12_the_template_text_and_file_of_the_entry_count() {
    let mut model = entry(&[]);
    model.chat_template = Some(Written::Text("{{ tools }} tool".to_owned()));
    assert_eq!(text(&template_given(&model)), Some("{{ tools }} tool"));
    // Blank text is not set.
    model.chat_template = Some(Written::Text("  ".to_owned()));
    assert!(matches!(template_given(&model), Given::Nothing));
    model.chat_template_file = Some(Written::Text("C:/t/x.jinja".to_owned()));
    assert_eq!(file(&template_given(&model)), Some("C:/t/x.jinja"));
    // The text wins over the file; a `builtin:` name and a `~` path are
    // unknown.
    model.chat_template = Some(Written::Text("tool".to_owned()));
    assert_eq!(text(&template_given(&model)), Some("tool"));
    model.chat_template = None;
    model.chat_template_file = Some(Written::Text("builtin:chatml".to_owned()));
    assert!(matches!(template_given(&model), Given::Unknown));
    model.chat_template_file = Some(Written::Text("~/t.jinja".to_owned()));
    assert!(matches!(template_given(&model), Given::Unknown));
}

#[test]
fn s5_12_extra_args_win_and_the_last_template_option_counts() {
    let mut model = entry(&[
        "--chat-template-file",
        "a.jinja",
        "--chat-template",
        "chatml",
    ]);
    model.chat_template = Some(Written::Text("tool".to_owned()));
    // A built-in name counts as unknown.
    assert!(matches!(template_given(&model), Given::Unknown));
    let mut model = entry(&[
        "--chat-template",
        "chatml",
        "--chat-template-file",
        "b.jinja",
    ]);
    model.chat_template = Some(Written::Text("tool".to_owned()));
    assert_eq!(file(&template_given(&model)), Some("b.jinja"));
    // An option with no value after it is unknown.
    assert!(matches!(
        template_given(&entry(&["--chat-template-file"])),
        Given::Unknown
    ));
}

#[tokio::test]
async fn s5_12_a_template_file_is_read_as_text_unless_unreadable_or_too_large() {
    let folder = std::env::temp_dir().join(format!("rgw-s5-12-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let small = folder.join("small.jinja");
    std::fs::write(&small, "{{ tools }} tool").unwrap();
    let large = folder.join("large.jinja");
    std::fs::write(&large, vec![b'a'; 512 * 1024 + 1]).unwrap();
    let binary = folder.join("binary.jinja");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    let (small, large, binary) = (
        small.to_str().unwrap().to_owned(),
        large.to_str().unwrap().to_owned(),
        binary.to_str().unwrap().to_owned(),
    );
    assert_eq!(read(&small).await.as_deref(), Some("{{ tools }} tool"));
    assert_eq!(read(&large).await, None);
    assert_eq!(read(&binary).await, None);
    assert_eq!(read(&format!("{small}.missing")).await, None);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(!folder.exists());
}
