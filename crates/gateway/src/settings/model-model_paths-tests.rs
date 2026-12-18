use super::TemplateFile;
use super::refused_now as refused_at;
use crate::settings::LocalModel;
use crate::settings::SettingsError;
use crate::settings::parse;
#[cfg(windows)]
use gateway_platform::test_support::FakeDrives as Fake;
use std::path::Path;
/// The home folder the tests' loads are given.
const HOME: &str = r"C:\home";

/// [`super::refused_now`] with the home folder [`HOME`].
fn refused_now(model: &LocalModel) -> Option<String> {
    refused_at(model, Path::new(HOME))
}

/// A settings file with one `[[local_model]]` entry `m`, written `lines`
/// after its name and source.
fn file(lines: &str) -> String {
    format!(
        "config-version = 0\n[server]\napi_key = \"k\"\n\
         [[local_model]]\nname = \"m\"\nsource = \"C:/m.gguf\"\n{lines}"
    )
}

/// The entry `m` of [`file`]`(lines)`, read and checked.
fn entry(lines: &str) -> LocalModel {
    parse(Path::new("s.toml"), &file(lines))
        .unwrap()
        .local_models
        .remove(0)
}

/// The problems of [`file`]`(lines)`, which must be refused.
fn problems(lines: &str) -> Vec<String> {
    match parse(Path::new("s.toml"), &file(lines)) {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        other => panic!("not refused: {other:?}"),
    }
}

/// `chat_template_file = "<path>"`, with `\` written so TOML keeps it.
fn template(path: &str) -> String {
    format!("chat_template_file = '{path}'\n")
}

#[test]
fn s11_19_blank_is_not_set() {
    for lines in [
        "",
        "chat_template_file = \"\"\n",
        "chat_template_file = \"  \"\n",
    ] {
        let model = entry(lines);
        assert_eq!(model.template_file(), TemplateFile::NotSet, "{lines:?}");
        assert_eq!(refused_now(&model), None, "{lines:?}");
    }
    let settings = parse(Path::new("s.toml"), &file("chat_template_file = \"\"\n")).unwrap();
    assert!(settings.notes.is_empty(), "{:?}", settings.notes);
    assert!(settings.template_files(Path::new(HOME)).is_empty());
}

#[test]
fn s11_19_builtin_is_accepted_logged_once_not_passed() {
    let settings = parse(
        Path::new("s.toml"),
        &file("chat_template_file = \"builtin:chatml\"\n"),
    )
    .unwrap();
    let model = &settings.local_models[0];
    assert_eq!(model.template_file(), TemplateFile::Builtin);
    // One log line for the model, in S-2.5's words.
    let line = "local_model \"m\".chat_template_file is accepted but has no effect in this Gateway";
    assert_eq!(
        settings.notes.iter().filter(|note| *note == line).count(),
        1,
        "{:?}",
        settings.notes
    );
    // Not a file: nothing for the safeguard, nothing refused at a load.
    assert!(settings.template_files(Path::new(HOME)).is_empty());
    assert_eq!(refused_now(model), None);
}

#[test]
fn s11_19_not_text_is_a_problem() {
    for value in ["5", "true", "[\"a.jinja\"]"] {
        let found = problems(&format!("chat_template_file = {value}\n"));
        assert_eq!(
            found,
            ["local_model \"m\": `chat_template_file` must be a string"],
            "{value}"
        );
    }
}

#[test]
fn s11_19_a_path_is_kept_as_written() {
    for path in [
        r"C:\templates\chat.jinja",
        "templates/chat.jinja",
        "~/t.jinja",
    ] {
        let model = entry(&template(path));
        assert_eq!(model.template_file(), TemplateFile::Path(path));
    }
}

#[test]
fn s2_18_s11_19_a_network_template_file_is_refused_from_its_text() {
    if !cfg!(windows) {
        return;
    }
    for path in [
        "//server/share/t.jinja",
        r"\\server\share\t.jinja",
        r"\/server/share/t.jinja",
        r"\??\C:\t.jinja",
        r"  \\server\share\t.jinja",
    ] {
        assert_eq!(
            problems(&template(path)),
            [format!(
                "model \"m\": chat_template_file ({path}) is a network or device path; only files and folders on this computer's drives may be named (Windows would contact the computer it names)"
            )],
            "{path}"
        );
    }
}

#[cfg(windows)]
#[test]
fn s2_18_s11_19_a_template_file_on_a_mapped_network_drive_is_refused() {
    // The stand-in table says `Z:` is another computer's; nothing is asked
    // of Windows and nothing is touched.
    let mut fake = Fake::here();
    fake.push_remote(
        'Z',
        r"\Device\LanmanRedirector\;Z:0001\server\share",
        r"Z:\",
    );
    let _stand_in = fake.install();
    let found = problems(&template(r"Z:\t.jinja"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with(
            r#"model "m": chat_template_file (Z:\t.jinja) is a network or device path"#
        ),
        "{found:?}"
    );
}

#[test]
fn s2_19_s11_19_a_template_file_in_a_private_folder_is_refused() {
    // Named only: no such folder is made.
    let mixed_case = if cfg!(windows) {
        r"C:\Users\someone\.UNSLOTH\studio\t.jinja"
    } else {
        "/home/someone/.UNSLOTH/studio/t.jinja"
    };
    for path in [
        "C:/Users/someone/.unsloth/t.jinja",
        mixed_case,
        "~/.unsloth/t.jinja",
        "C:/a/b/../../.unsloth/./t.jinja",
    ] {
        assert_eq!(
            problems(&template(path)),
            [format!(
                "model \"m\": chat_template_file ({path}) is inside another app's private folder, which the Gateway never reads or writes."
            )],
            "{path}"
        );
    }
    // `..` worked out from the text: this one leaves the folder again.
    let model = entry(&template("C:/a/.unsloth/../t.jinja"));
    assert_eq!(
        model.template_file(),
        TemplateFile::Path("C:/a/.unsloth/../t.jinja")
    );
}

#[cfg(windows)]
#[test]
fn s2_18_s11_19_a_template_file_on_a_letter_with_no_device_is_never_handed_on() {
    // A remembered network drive that is not connected now: the model
    // server would make Windows reconnect it (and sign in), so the load
    // fails first, from the text and Windows' own table.
    let fake = Fake::here();
    let letter = fake.no_device_letter();
    let path = format!(r"{letter}:\templates\t.jinja");
    let model = entry(&template(&path));
    let _stand_in = fake.install();
    assert_eq!(
        refused_now(&model),
        Some(format!(
            "model \"m\": chat_template_file ({path}): Path does not exist"
        ))
    );
}

#[cfg(windows)]
#[test]
fn s2_18_s11_19_a_drive_mapped_after_start_up_is_refused_before_a_load() {
    let model = entry(&template(r"Z:\t.jinja"));
    assert_eq!(refused_now(&model), None, "no stand-in: nothing is remote");
    let mut fake = Fake::here();
    fake.push_remote('Z', r"\Device\Mup\;Z:0\server\share", r"Z:\");
    let _stand_in = fake.install();
    let refusal = refused_now(&model).unwrap();
    assert!(
        refusal.starts_with(
            r#"model "m": chat_template_file (Z:\t.jinja) is a network or device path"#
        ),
        "{refusal}"
    );
}

#[cfg(windows)]
fn link_folder(target: &Path, link: &Path) {
    if std::os::windows::fs::symlink_dir(target, link).is_err() {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J failed");
    }
}

#[cfg(windows)]
#[test]
fn s2_18_s2_19_s11_19_a_link_on_the_way_is_judged_before_a_load() {
    use crate::llama::scratch::Scratch;
    let scratch = Scratch::new("template-link");
    let far = scratch.join("far");
    std::fs::create_dir_all(&far).unwrap();
    let text = "{{ messages }}";
    std::fs::write(far.join("t.jinja"), text).unwrap();
    let before = std::fs::metadata(far.join("t.jinja"))
        .unwrap()
        .modified()
        .unwrap();
    link_folder(&far, &scratch.join("link"));
    let through = scratch.join("link").join("t.jinja");
    let written = through.display().to_string();
    let model = entry(&template(&written));
    assert_eq!(
        refused_now(&model),
        None,
        "a link to this computer's folder"
    );
    // Windows makes no junction to a drive that is not there: the stand-in
    // table puts the real local folder `far` on another computer's drive.
    let mut fake = Fake::here();
    fake.push_remote_folder(&far);
    let _stand_in = fake.install();
    assert_eq!(
        refused_now(&model),
        Some(format!(
            "model \"m\": chat_template_file ({written}) is inside another app's private folder, which the Gateway never reads or writes."
        ))
    );
    // Written with surrounding spaces, it is judged as passed and as
    // trimmed: refused either way.
    let spaced = format!("{written}  ");
    assert_eq!(
        refused_now(&entry(&template(&spaced))),
        Some(format!(
            "model \"m\": chat_template_file ({spaced}) is inside another app's private folder, which the Gateway never reads or writes."
        ))
    );
    // The file is the model server's: the Gateway never wrote it.
    let file = far.join("t.jinja");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        before
    );
}

#[cfg(windows)]
#[test]
fn s2_19_s11_19_a_link_into_a_private_folder_is_refused_before_a_load() {
    use crate::llama::scratch::Scratch;
    // A junction inside the test's own folder to an empty folder named as
    // another app's private one: its target is judged from its text, and
    // nothing in it is looked at.
    let scratch = Scratch::new("template-link-private");
    let private = scratch.join(".unsloth");
    std::fs::create_dir_all(&private).unwrap();
    link_folder(&private, &scratch.join("templates"));
    let written = scratch
        .join("templates")
        .join("t.jinja")
        .display()
        .to_string();
    let model = entry(&template(&written));
    assert_eq!(
        refused_now(&model),
        Some(format!(
            "model \"m\": chat_template_file ({written}) is inside another app's private folder, which the Gateway never reads or writes."
        ))
    );
}

#[cfg(windows)]
#[test]
fn s2_18_s11_19_the_path_is_judged_as_passed_and_as_trimmed() {
    use crate::llama::scratch::Scratch;
    // Trimmed, as S-2.18 reads a path: a letter with no device behind the
    // spaces is still caught.
    let fake = Fake::here();
    let letter = fake.no_device_letter();
    let scratch = Scratch::new("template-spaces");
    let fine = scratch.join("t.jinja").display().to_string();
    assert_eq!(refused_now(&entry(&template(&fine))), None);
    let _stand_in = fake.install();
    let spaced = format!(" {letter}:\\t.jinja ");
    assert_eq!(
        refused_now(&entry(&template(&spaced))),
        Some(format!(
            "model \"m\": chat_template_file ({spaced}): Path does not exist"
        ))
    );
    // As passed: with a space before it, the model server would be given a
    // path that leads somewhere else than the trimmed text (a relative
    // folder named " C:"), which cannot be followed: refused.
    let leading = format!(" {fine}");
    assert_eq!(
        refused_now(&entry(&template(&leading))),
        Some(format!(
            "model \"m\": chat_template_file ({leading}) is inside another app's private folder, which the Gateway never reads or writes."
        ))
    );
}

#[cfg(windows)]
#[test]
fn s2_18_s11_19_a_leading_tilde_is_judged_in_the_home_folder() {
    // D-143: the model server gets the path with `~` read as the home
    // folder, so that is the path judged before a load.
    let fake = Fake::here();
    let letter = fake.no_device_letter();
    let _stand_in = fake.install();
    let home = format!(r"{letter}:\Users\someone");
    for written in ["~/t.jinja", " ~/t.jinja "] {
        assert_eq!(
            refused_at(&entry(&template(written)), Path::new(&home)),
            Some(format!(
                "model \"m\": chat_template_file ({written}): Path does not exist"
            )),
            "{written:?}"
        );
    }
    assert_eq!(refused_now(&entry(&template("~/t.jinja"))), None);
}

#[test]
fn r41_3_s11_19_the_template_files_are_listed_as_the_model_server_gets_them() {
    let text = format!(
        "config-version = 0\n[server]\napi_key = \"k\"\n\
         [[local_model]]\nname = \"a\"\nsource = \"C:/a.gguf\"\n{}\
         [[local_model]]\nname = \"b\"\nsource = \"C:/b.gguf\"\nchat_template_file = \"builtin:x\"\n\
         [[local_model]]\nname = \"c\"\nsource = \"C:/c.gguf\"\n{}",
        template("t/a.jinja"),
        template("~/c.jinja")
    );
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(
        settings.template_files(Path::new(HOME)),
        [
            Path::new("t/a.jinja").to_path_buf(),
            Path::new(HOME).join("c.jinja")
        ]
    );
}
