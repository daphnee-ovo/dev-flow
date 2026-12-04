#[path = "../src/core/file_snapshot.rs"]
mod file_snapshot;

use file_snapshot::{FileChanges, FileSnapshot};
use std::fs;

#[test]
fn rollback_restores_only_explicit_targets_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("existing.md");
    let deleted = dir.path().join("deleted.md");
    let created = dir.path().join("created.md");
    let unrelated = dir.path().join("unrelated.bin");
    let new_unrelated = dir.path().join("new-unrelated.bin");
    let bytes = b"\xff\x00 non-ASCII: \xe4\xbd\xa0\xe5\xa5\xbd\r\n";
    fs::write(&existing, bytes).unwrap();
    fs::write(&deleted, "original\r\n").unwrap();
    fs::write(&unrelated, "outside before").unwrap();
    let changes = FileChanges::from([
        (existing.clone(), Some(b"modified".to_vec())),
        (deleted.clone(), None),
        (created.clone(), Some(b"new".to_vec())),
    ]);
    let snapshot = FileSnapshot::take(changes.keys()).unwrap();
    file_snapshot::apply(&changes).unwrap();
    // External changes outside the target set must survive rollback.
    fs::write(&unrelated, "outside after").unwrap();
    fs::write(&new_unrelated, "external creation").unwrap();
    assert!(snapshot.restore().is_empty());
    assert_eq!(fs::read(&existing).unwrap(), bytes);
    assert_eq!(fs::read(&deleted).unwrap(), b"original\r\n");
    assert!(!created.exists());
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "outside after");
    assert_eq!(
        fs::read_to_string(new_unrelated).unwrap(),
        "external creation"
    );
}

#[test]
fn snapshot_read_errors_are_not_replaced_with_empty_content() {
    let dir = tempfile::tempdir().unwrap();
    let unreadable = dir.path().join("not-a-file.md");
    fs::create_dir(&unreadable).unwrap();
    let changes = FileChanges::from([(unreadable.clone(), Some(Vec::new()))]);
    let error = FileSnapshot::take(changes.keys()).err().unwrap();
    assert!(error.contains("file cannot be read"));
    assert!(error.contains("not-a-file.md"));
    assert!(unreadable.is_dir());
}

#[cfg(unix)]
#[test]
fn dangling_symlink_is_not_treated_as_a_new_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dangling.md");
    std::os::unix::fs::symlink(dir.path().join("missing"), &path).unwrap();
    assert!(FileSnapshot::take([&path]).is_err());
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_symlink());
}
