//! Saving: the .bak rules, restore, --out and dry runs, in memory and on
//! disk; and the settings file.

use std::path::{Path, PathBuf};

use silverfish_core::files::{self, backup_path, Backup, EditRequest, EditSpec, Saved};
use silverfish_core::settings::{self, Settings};
use silverfish_core::storage::{Disk, Memory};
use silverfish_core::{read, Error, Preset};
use silverfish_fixtures::{with_exif, Kind, Order};

fn request(path: &str, spec: EditSpec) -> EditRequest {
    EditRequest {
        path: PathBuf::from(path),
        specs: vec![spec],
        out: None,
        dry_run: false,
        backup: true,
        force: false,
    }
}

fn artist(name: &str) -> EditSpec {
    EditSpec::Set(format!("Artist={name}"))
}

fn artist_of(bytes: &[u8]) -> Option<String> {
    read(bytes)
        .unwrap()
        .entry("TIFF", "Artist")
        .map(|e| e.display.clone())
}

#[test]
fn the_first_save_keeps_the_original_and_later_ones_leave_it_alone() {
    let store = Memory::new();
    let original = with_exif(Kind::Jpeg, Order::Little);
    store.insert("photo.jpg", original.clone());

    let first = files::edit_with(&store, &store, &request("photo.jpg", artist("One"))).unwrap();
    assert_eq!(
        first.saved,
        Saved::InPlace(Backup::Made("photo.jpg.bak".into()))
    );
    assert_eq!(store.get("photo.jpg.bak").unwrap(), original);
    assert_eq!(
        artist_of(&store.get("photo.jpg").unwrap()).as_deref(),
        Some("One")
    );

    let second = files::edit_with(&store, &store, &request("photo.jpg", artist("Two"))).unwrap();
    assert_eq!(
        second.saved,
        Saved::InPlace(Backup::Kept("photo.jpg.bak".into()))
    );
    assert_eq!(
        store.get("photo.jpg.bak").unwrap(),
        original,
        "the .bak is never replaced"
    );
    assert_eq!(
        artist_of(&store.get("photo.jpg").unwrap()).as_deref(),
        Some("Two")
    );

    // Restore undoes both saves at once.
    let bak = files::restore_with(&store, Path::new("photo.jpg")).unwrap();
    assert_eq!(bak, PathBuf::from("photo.jpg.bak"));
    assert_eq!(store.get("photo.jpg").unwrap(), original);
    assert!(store.get("photo.jpg.bak").is_none());
    assert!(matches!(
        files::restore_with(&store, Path::new("photo.jpg")),
        Err(Error::InvalidEdit(why)) if why.contains("no backup")
    ));
}

#[test]
fn with_backups_off_no_copy_is_kept() {
    let store = Memory::new();
    store.insert("photo.jpg", with_exif(Kind::Jpeg, Order::Little));
    let req = EditRequest {
        backup: false,
        ..request("photo.jpg", artist("One"))
    };
    let report = files::edit_with(&store, &store, &req).unwrap();
    assert_eq!(report.saved, Saved::InPlace(Backup::Off));
    assert_eq!(store.paths(), [PathBuf::from("photo.jpg")]);
}

#[test]
fn a_dry_run_or_an_edit_that_changes_nothing_writes_nothing() {
    let store = Memory::new();
    let original = with_exif(Kind::Jpeg, Order::Little);
    store.insert("photo.jpg", original.clone());

    let dry = EditRequest {
        dry_run: true,
        ..request("photo.jpg", EditSpec::Strip(Preset::Gps))
    };
    let report = files::edit_with(&store, &store, &dry).unwrap();
    assert_eq!(report.saved, Saved::DryRun);
    assert_eq!(report.changes.len(), 5);
    assert_eq!(store.paths(), [PathBuf::from("photo.jpg")]);

    let set_same = files::edit_with(
        &store,
        &store,
        &request("photo.jpg", EditSpec::Set("Make=Canon".into())),
    )
    .unwrap();
    assert_eq!(set_same.saved, Saved::Unchanged);
    assert_eq!(store.get("photo.jpg").unwrap(), original);
    assert_eq!(store.paths(), [PathBuf::from("photo.jpg")]);
}

#[test]
fn out_writes_a_copy_and_never_the_original() {
    let store = Memory::new();
    let original = with_exif(Kind::Jpeg, Order::Little);
    store.insert("photo.jpg", original.clone());
    let copy = EditRequest {
        out: Some("copy.jpg".into()),
        ..request("photo.jpg", artist("One"))
    };
    let report = files::edit_with(&store, &store, &copy).unwrap();
    assert_eq!(report.saved, Saved::Copy("copy.jpg".into()));
    assert_eq!(store.get("photo.jpg").unwrap(), original);
    assert!(store.get("photo.jpg.bak").is_none());

    // Not over another file unless asked, and never over the original.
    assert!(matches!(
        files::edit_with(&store, &store, &copy),
        Err(Error::Exists(_))
    ));
    let forced = EditRequest {
        force: true,
        ..copy.clone()
    };
    assert!(files::edit_with(&store, &store, &forced).is_ok());
    let onto_itself = EditRequest {
        out: Some("photo.jpg".into()),
        force: true,
        ..copy
    };
    assert!(matches!(
        files::edit_with(&store, &store, &onto_itself),
        Err(Error::InvalidEdit(why)) if why.contains("the file itself")
    ));
}

#[test]
fn a_failed_write_leaves_the_original() {
    let store = Memory::new();
    let original = with_exif(Kind::Jpeg, Order::Little);
    store.insert("photo.jpg", original.clone());
    store.fail_writes_to("photo.jpg");
    assert!(files::edit_with(&store, &store, &request("photo.jpg", artist("One"))).is_err());
    assert_eq!(store.get("photo.jpg").unwrap(), original);
}

#[test]
fn on_disk_the_backup_is_the_original_and_permissions_survive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    let original = with_exif(Kind::Jpeg, Order::Little);
    std::fs::write(&path, &original).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    }
    let req = EditRequest {
        path: path.clone(),
        ..request("", artist("One"))
    };
    files::edit_file(&req).unwrap();
    assert_eq!(std::fs::read(backup_path(&path)).unwrap(), original);
    assert_eq!(
        artist_of(&std::fs::read(&path).unwrap()).as_deref(),
        Some("One")
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640, "{mode:o}");
    }
    // Nothing left behind but the file and its backup.
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["photo.jpg", "photo.jpg.bak"]);

    files::restore_file(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let _ = Disk;
}

#[test]
fn settings_default_to_backups_on_and_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/settings");
    assert_eq!(settings::load(&path).unwrap(), Settings { backup: true });
    settings::save(&path, &Settings { backup: false }).unwrap();
    assert_eq!(settings::load(&path).unwrap(), Settings { backup: false });

    std::fs::write(&path, "backup = sometimes\n").unwrap();
    assert!(settings::load(&path)
        .unwrap_err()
        .to_string()
        .contains("not on or off"));
    std::fs::write(&path, "# a comment\nbackups = on\n").unwrap();
    assert!(settings::load(&path)
        .unwrap_err()
        .to_string()
        .contains("line 2"));
}
