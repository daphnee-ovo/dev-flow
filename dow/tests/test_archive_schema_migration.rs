mod common;

use rusqlite::Connection;
use std::path::Path;
use std::process::Command;

fn create_legacy_archive(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE iterations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            version TEXT NOT NULL,
            topic TEXT NOT NULL,
            commit_type TEXT,
            branch TEXT NOT NULL DEFAULT 'main',
            released_at TEXT NOT NULL,
            tag TEXT NOT NULL,
            mode TEXT,
            revoked INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO iterations (version, topic, commit_type, branch, released_at, tag, mode, revoked)
            VALUES ('0.9.0', 'legacy-release', 'fix', 'main', '2026-01-01', 'v0.9.0', 'fast', 0);
        CREATE INDEX idx_iterations_version ON iterations(version);",
    )
    .unwrap();
}

#[test]
fn opening_an_existing_archive_migrates_its_schema_without_losing_release_data() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let archive = dir.path().join(".dev-doc/archive.db");
    create_legacy_archive(&archive);

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["archive", "stats"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let conn = Connection::open(&archive).unwrap();
    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(iterations)")
        .unwrap()
        .query_map([], |row| row.get(1))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!columns.iter().any(|column| column == "mode"));

    let row: (String, String, Option<String>, String, i64) = conn
        .query_row(
            "SELECT version, topic, commit_type, tag, revoked FROM iterations WHERE version = '0.9.0'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "0.9.0".to_string(),
            "legacy-release".to_string(),
            Some("fix".to_string()),
            "v0.9.0".to_string(),
            0,
        )
    );
}
