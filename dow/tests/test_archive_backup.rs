#[path = "../src/core/archive_backup.rs"]
mod archive_backup;
#[path = "../src/core/file_snapshot.rs"]
mod file_snapshot;

use archive_backup::ArchiveBackup;
use rusqlite::Connection;
use std::fs;
use std::path::Path;

fn database(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA journal_mode=DELETE; CREATE TABLE data (value TEXT); INSERT INTO data VALUES ('original');").unwrap();
}

#[test]
fn matching_hash_trusts_transaction_rollback_without_touching_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    database(&path);
    let backup = ArchiveBackup::take(&path).unwrap().unwrap();
    let conn = Connection::open(&path).unwrap();
    let transaction = conn.unchecked_transaction().unwrap();
    transaction
        .execute("UPDATE data SET value='temporary'", [])
        .unwrap();
    transaction.rollback().unwrap();
    drop(conn);
    let bytes = fs::read(&path).unwrap();
    let metadata = fs::metadata(&path).unwrap();
    assert!(!backup.restore_if_changed().unwrap());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(
        fs::metadata(&path).unwrap().modified().unwrap(),
        metadata.modified().unwrap()
    );
}

#[test]
fn mismatched_hash_restores_exact_backup_and_database_contents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    database(&path);
    let before = fs::read(&path).unwrap();
    let backup = ArchiveBackup::take(&path).unwrap().unwrap();
    file_snapshot::apply(&file_snapshot::FileChanges::from([(
        path.clone(),
        Some(b"unexpected corruption".to_vec()),
    )]))
    .unwrap();
    assert!(backup.restore_if_changed().unwrap());
    assert_eq!(fs::read(&path).unwrap(), before);
    let conn = Connection::open(&path).unwrap();
    let value: String = conn
        .query_row("SELECT value FROM data", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, "original");
    assert!(!path.with_file_name("archive.db-journal").exists());
}

#[test]
fn each_step_uses_the_last_successful_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    database(&path);
    let initial_bytes = fs::read(&path).unwrap();
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute("UPDATE data SET value='first step committed'", [])
            .unwrap();
    }
    let second = ArchiveBackup::take(&path).unwrap().unwrap();
    fs::write(&path, b"bad second step").unwrap();
    assert!(second.restore_if_changed().unwrap());
    let conn = Connection::open(&path).unwrap();
    let value: String = conn
        .query_row("SELECT value FROM data", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, "first step committed");
    drop(conn);
    // Restoring a chain-wide backup would discard the first committed step.
    assert_ne!(fs::read(&path).unwrap(), initial_bytes);
}

#[test]
fn verification_failure_requests_manual_intervention_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    database(&path);
    let backup = ArchiveBackup::take(&path).unwrap().unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let error = backup.restore_if_changed().unwrap_err();
    assert!(error.contains("archive.db"), "{error}");
    assert!(error.contains("manual intervention required"), "{error}");
    assert!(path.is_dir());
}

#[cfg(unix)]
#[test]
fn failed_byte_restore_names_the_file_and_recovery_action() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    database(&path);
    let backup = ArchiveBackup::take(&path).unwrap().unwrap();
    fs::write(&path, b"corruption").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let result = backup.restore_if_changed();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    // Root can bypass readonly permissions; the deterministic verification
    // failure above still exercises the manual-intervention contract there.
    if let Err(error) = result {
        assert!(error.contains("could not restore"), "{error}");
        assert!(error.contains("archive.db"), "{error}");
        assert!(error.contains("manual intervention required"), "{error}");
        assert_eq!(fs::read(path).unwrap(), b"corruption");
    }
}

#[test]
fn absent_database_does_not_create_a_backup_or_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.db");
    assert!(ArchiveBackup::take(&path).unwrap().is_none());
    assert!(!path.exists());
}
