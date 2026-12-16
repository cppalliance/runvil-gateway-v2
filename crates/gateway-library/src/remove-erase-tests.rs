use super::Refused;
use super::delete_entry_inside;
use super::delete_inside;
use super::is_inside;
use super::measure_entry_inside;
use super::measure_inside;
use super::resolved;
use crate::scratch::Scratch;
use std::fs;
use std::path::Path;
/// Makes `link` lead to the folder `target`: a symbolic link where allowed,
/// otherwise (Windows without the privilege) a junction.
pub(crate) fn link_folder(target: &Path, link: &Path) {
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_err() {
            let status = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J failed");
        }
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// Keeps nothing.
fn nothing(_: &Path) -> bool {
    false
}

/// A models folder and a folder beside it, outside it, each made.
fn folders(scratch: &Scratch) -> (std::path::PathBuf, std::path::PathBuf) {
    let models = scratch.join("models");
    let outside = scratch.join("outside");
    fs::create_dir_all(&models).unwrap();
    fs::create_dir_all(&outside).unwrap();
    (resolved(&models).unwrap(), outside)
}

#[test]
fn s19_24_a_file_inside_the_models_folder_is_deleted_with_its_size() {
    let scratch = Scratch::new("erase-inside");
    let (models, _) = folders(&scratch);
    let file = models.join("acme").join("Tiny").join("Tiny-Q8_0.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"weights").unwrap();
    assert_eq!(delete_inside(&models, &nothing, &file).unwrap(), Some(7));
    assert!(!file.exists());
    // Gone already: nothing to delete, no error.
    assert_eq!(delete_inside(&models, &nothing, &file).unwrap(), None);
}

#[test]
fn s19_26_a_path_climbing_out_of_the_models_folder_deletes_nothing() {
    let scratch = Scratch::new("erase-climb");
    let (models, outside) = folders(&scratch);
    let victim = outside.join("keep.gguf");
    fs::write(&victim, b"not yours").unwrap();
    let climbing = models.join("..").join("outside").join("keep.gguf");
    let refused = delete_inside(&models, &nothing, &climbing).unwrap_err();
    assert!(matches!(refused, Refused::Outside(_)), "{refused:?}");
    assert_eq!(fs::read(&victim).unwrap(), b"not yours");
}

#[test]
fn s19_26_a_link_or_junction_leading_out_of_the_models_folder_deletes_nothing() {
    let scratch = Scratch::new("erase-junction");
    let (models, outside) = folders(&scratch);
    // A fake Hugging Face cache, outside the models folder.
    let cache = outside
        .join("hub")
        .join("models--acme--Tiny")
        .join("snapshots");
    fs::create_dir_all(&cache).unwrap();
    let victim = cache.join("Tiny-Q8_0.gguf");
    fs::write(&victim, b"cached").unwrap();
    let acme = models.join("acme");
    fs::create_dir_all(&acme).unwrap();
    link_folder(&cache, &acme.join("Tiny"));
    let through = acme.join("Tiny").join("Tiny-Q8_0.gguf");
    assert!(through.exists());
    let refused = delete_inside(&models, &nothing, &through).unwrap_err();
    assert!(matches!(refused, Refused::Outside(_)), "{refused:?}");
    assert_eq!(fs::read(&victim).unwrap(), b"cached");
}

#[test]
fn s19_25_s19_26_a_hard_link_into_the_cache_deletes_only_the_models_folder_s_name_and_frees_nothing()
 {
    let scratch = Scratch::new("erase-hard-link");
    let (models, outside) = folders(&scratch);
    let victim = outside.join("blob");
    fs::write(&victim, b"cached bytes").unwrap();
    let name = models.join("linked.gguf");
    fs::hard_link(&victim, &name).unwrap();
    // Another name keeps the bytes: removing this one frees no space.
    assert_eq!(measure_inside(&models, &nothing, &name).unwrap(), Some(0));
    assert_eq!(delete_inside(&models, &nothing, &name).unwrap(), Some(0));
    assert!(!name.exists());
    assert_eq!(fs::read(&victim).unwrap(), b"cached bytes");
}

#[test]
fn s19_24_a_folder_is_never_deleted() {
    let scratch = Scratch::new("erase-folder");
    let (models, _) = folders(&scratch);
    let folder = models.join("acme");
    fs::create_dir_all(&folder).unwrap();
    let refused = delete_inside(&models, &nothing, &folder).unwrap_err();
    assert!(matches!(refused, Refused::Failed(..)), "{refused:?}");
    assert!(folder.is_dir());
    // Nor the models folder itself.
    assert!(delete_inside(&models, &nothing, &models).is_err());
    assert!(models.is_dir());
}

#[test]
fn s19_26_inside_means_strictly_below_the_folder() {
    let folder = Path::new(if cfg!(windows) {
        r"C:\m\models"
    } else {
        "/m/models"
    });
    let sep = std::path::MAIN_SEPARATOR;
    let child = format!("{}{sep}a.gguf", folder.display());
    assert!(is_inside(folder, Path::new(&child)));
    assert!(!is_inside(folder, folder));
    let sibling = format!("{}2{sep}a.gguf", folder.display());
    assert!(!is_inside(folder, Path::new(&sibling)));
    if cfg!(windows) {
        assert!(is_inside(folder, Path::new(r"c:\M\MODELS\x.gguf")));
    }
}

#[test]
fn s19_26_a_file_link_is_only_a_link_its_target_is_never_touched() {
    let scratch = Scratch::new("erase-file-link");
    let (models, outside) = folders(&scratch);
    let victim = outside.join("ollama-blob");
    fs::write(&victim, b"another app's bytes").unwrap();
    let link = models.join("linked.gguf");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&victim, &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&victim, &link);
    if let Err(error) = made {
        // Windows without Developer Mode cannot make file links at all.
        assert_eq!(error.raw_os_error(), Some(1314), "{error}");
        eprintln!("skipped: this account may not make file links ({error})");
        return;
    }
    assert_eq!(measure_inside(&models, &nothing, &link).unwrap(), Some(0));
    assert_eq!(delete_inside(&models, &nothing, &link).unwrap(), Some(0));
    assert!(fs::symlink_metadata(&link).is_err(), "the link is gone");
    assert_eq!(fs::read(&victim).unwrap(), b"another app's bytes");
}

#[test]
fn s19_26_a_junction_at_the_end_of_a_path_is_never_followed() {
    let scratch = Scratch::new("erase-final-junction");
    let (models, outside) = folders(&scratch);
    fs::write(outside.join("keep.gguf"), b"not yours").unwrap();
    let junction = models.join("looks-like.gguf");
    link_folder(&outside, &junction);
    #[cfg(windows)]
    {
        assert!(delete_inside(&models, &nothing, &junction).is_err());
        assert!(measure_inside(&models, &nothing, &junction).is_err());
        assert!(fs::symlink_metadata(&junction).is_ok(), "left as it is");
    }
    #[cfg(unix)]
    {
        assert_eq!(
            measure_inside(&models, &nothing, &junction).unwrap(),
            Some(0)
        );
        assert_eq!(
            delete_inside(&models, &nothing, &junction).unwrap(),
            Some(0)
        );
        assert!(
            fs::symlink_metadata(&junction).is_err(),
            "only the link is removed"
        );
    }
    assert_eq!(fs::read(outside.join("keep.gguf")).unwrap(), b"not yours");
}

#[test]
fn s19_38_erase_removes_a_folder_link_as_the_link() {
    let scratch = Scratch::new("erase-entry-junction");
    let (models, outside) = folders(&scratch);
    fs::write(outside.join("keep.gguf"), b"not yours").unwrap();
    let junction = models.join("leads-out");
    link_folder(&outside, &junction);
    // Measured as a link: it frees nothing.
    assert_eq!(
        measure_entry_inside(&models, &nothing, &junction)
            .unwrap()
            .map(|gone| gone.frees),
        Some(0)
    );
    assert_eq!(
        delete_entry_inside(&models, &nothing, &junction)
            .unwrap()
            .map(|gone| gone.frees),
        Some(0)
    );
    assert!(fs::symlink_metadata(&junction).is_err(), "the link is gone");
    assert_eq!(fs::read(outside.join("keep.gguf")).unwrap(), b"not yours");
}

#[test]
fn s19_38_an_empty_folder_is_deleted_through_its_handle_a_full_one_kept() {
    let scratch = Scratch::new("erase-entry-folder");
    let (models, _) = folders(&scratch);
    let empty = models.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let full = models.join("full");
    fs::create_dir_all(&full).unwrap();
    fs::write(full.join("a.gguf"), b"a").unwrap();
    assert_eq!(
        delete_entry_inside(&models, &nothing, &empty)
            .unwrap()
            .map(|gone| gone.frees),
        Some(0)
    );
    assert!(!empty.exists());
    match delete_entry_inside(&models, &nothing, &full) {
        Err(Refused::Failed(_, error)) => {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::DirectoryNotEmpty,
                "{error}"
            );
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(full.join("a.gguf")).unwrap(), b"a");
    // A file goes as before.
    assert_eq!(
        delete_entry_inside(&models, &nothing, &full.join("a.gguf"))
            .unwrap()
            .map(|gone| gone.frees),
        Some(1)
    );
    // Never the folder itself, nor a folder its keeper keeps or outside it.
    assert!(delete_entry_inside(&models, &nothing, &models).is_err());
    let kept = |_: &Path| true;
    assert!(matches!(
        delete_entry_inside(&models, &kept, &full),
        Err(Refused::Kept(_))
    ));
    let climbing = models.join("..").join("outside");
    assert!(matches!(
        delete_entry_inside(&models, &nothing, &climbing),
        Err(Refused::Outside(_))
    ));
    assert!(full.is_dir() && scratch.join("outside").is_dir());
}
