use super::Disk;
use super::Drives;
use super::locate;
use super::reading;
use crate::llama::scratch::Scratch;
use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
/// Drives by folder-name prefix: each `(prefix, mount, total, free)`.
struct Fake {
    drives: Vec<(PathBuf, &'static str, u64, u64)>,
    asked: RefCell<Vec<String>>,
}

impl Drives for Fake {
    fn mount_point(&self, folder: &Path) -> Option<String> {
        self.drives
            .iter()
            .find(|(prefix, ..)| folder.starts_with(prefix))
            .map(|(_, mount, ..)| (*mount).to_owned())
    }

    fn space(&self, mount_point: &str) -> Option<(u64, u64)> {
        self.asked.borrow_mut().push(mount_point.to_owned());
        self.drives
            .iter()
            .find(|(_, mount, ..)| *mount == mount_point)
            .map(|(_, _, total, free)| (*total, *free))
    }
}

const G: u64 = 1_000_000_000;

#[test]
fn s12_10_a_missing_folder_is_located_at_its_nearest_existing_parent() {
    let scratch = Scratch::new("system-disk-locate");
    let deep = scratch.path().join("not").join("there").join("yet");
    assert_eq!(locate(&deep).unwrap(), scratch.path());
    assert!(!scratch.path().join("not").exists(), "nothing is created");
    assert_eq!(locate(scratch.path()).unwrap(), scratch.path());
}

#[test]
fn s12_10_the_drive_with_the_least_free_space_is_shown_one_reading_per_drive() {
    let scratch = Scratch::new("system-disk-least");
    let a = scratch.path().join("a");
    let b = scratch.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let fake = Fake {
        drives: vec![
            (a.clone(), "A:\\", 500 * G, 200 * G),
            (b.clone(), "B:\\", 1000 * G, 123_456_789_012),
        ],
        asked: RefCell::new(Vec::new()),
    };
    let folders = [a.join("models"), a.join("x"), b.join("logs"), b.clone()];
    let disk = reading(&folders, &fake);
    assert_eq!(
        disk,
        Disk {
            path: Some(b.to_string_lossy().into_owned()),
            total_gb: Some(1000.0),
            free_gb: Some(123.46),
            percent_used: Some(87.7),
        }
    );
    assert_eq!(*fake.asked.borrow(), ["A:\\", "B:\\"]);
    assert_eq!(
        disk.without_path().path.as_deref(),
        Some(""),
        "key holders get an empty path (S-3.9)"
    );
}

#[test]
fn s12_10_a_tie_in_gb_to_two_places_goes_to_the_first_drive() {
    let scratch = Scratch::new("system-disk-tie");
    let a = scratch.path().join("a");
    let b = scratch.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let fake = Fake {
        drives: vec![
            (a.clone(), "A:\\", 0, 0),
            (b.clone(), "B:\\", 10 * G, 1_000_000),
        ],
        asked: RefCell::new(Vec::new()),
    };
    let disk = reading(&[a.clone(), b], &fake);
    assert_eq!(disk.path, Some(a.to_string_lossy().into_owned()));
    assert_eq!(disk.percent_used, Some(0.0), "0 for a total of 0");
}

#[test]
fn s12_10_no_drive_for_a_folder_makes_every_field_null() {
    let scratch = Scratch::new("system-disk-none");
    let fake = Fake {
        drives: vec![],
        asked: RefCell::new(Vec::new()),
    };
    assert_eq!(
        reading(&[scratch.path().to_path_buf()], &fake),
        Disk::UNKNOWN
    );
    assert_eq!(
        serde_json::to_value(Disk::UNKNOWN).unwrap(),
        serde_json::json!({"path": null, "total_gb": null, "free_gb": null, "percent_used": null})
    );
}
