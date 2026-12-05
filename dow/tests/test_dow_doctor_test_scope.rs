// Doctor checks, migrations, safety gates, and repair rollback.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn setup_project(dir: &Path) -> PathBuf {
    common::git_init_with_commit(dir);
    common::setup_dev_doc(dir, "DEV", "fast");
    let doc = dir.join(".dev-doc").join(common::default_branch(dir));
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    fs::write(dir.join(".gitignore"), ".dev-doc/**/claim.lock\n").unwrap();
    doc
}

/// Add another branch directory under `.dev-doc` with a legacy task file.
fn add_legacy_branch(doc: &Path, branch: &str) {
    let root = doc.parent().unwrap().join(branch);
    fs::create_dir_all(root.join("task")).unwrap();
    fs::create_dir_all(root.join("issue")).unwrap();
    fs::write(
        root.join("STATUS.yaml"),
        "name: test\nphase: DEV\nmode: fast\nupdated: 2026-07-12 10:00\nstarted: 2026-07-12 10:00\n",
    )
    .unwrap();
    fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    fs::write(
        root.join("task/task_2026-07-12.md"),
        "---\ntitle: TASK - other branch\nnums: 1\n---\n\n- [ ] TASK-T001: other branch\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n      test: [tests/a.rs]\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - migrated\n",
    )
    .unwrap();
}

fn run_dow(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn write_legacy_task(doc: &Path) {
    fs::write(
        doc.join("task/task_2026-07-12.md"),
        "---\ntitle: TASK - legacy\nnums: 1\n---\n\n- [ ] TASK-T001: legacy scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n      test: [tests/a.rs, bash tests/run.sh]\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - legacy migrated\n",
    )
    .unwrap();
}

fn write_current_task(doc: &Path) {
    fs::write(
        doc.join("task/task_2026-07-12.md"),
        "---\ntitle: TASK - current\nnums: 1\n---\n\n- [ ] TASK-T001: current scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - tests/a.rs\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - current layout\n",
    )
    .unwrap();
}

fn warnings(result: &serde_json::Value) -> Vec<String> {
    result["warnings"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect()
}

#[test]
fn doctor_checks_spec_according_to_mode_and_phase() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    for (mode, phase, expected) in [
        ("fast", "TASK", false),
        ("fast", "DEV", false),
        ("fast", "TEST", false),
        ("fast", "DONE", false),
        ("fast", "SPEC", true),
        ("full", "TASK", true),
        ("quick", "DEV", true),
        ("mvp", "DONE", true),
    ] {
        fs::write(
            doc.join("STATUS.yaml"),
            format!("name: test\nphase: {phase}\nmode: {mode}\nupdated: 2026-07-12 10:00\nstarted: 2026-07-12 10:00\n"),
        )
        .unwrap();
        let output = run_dow(dir.path(), &["doctor"]);
        let text = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            text.contains("SPEC.md is missing"),
            expected,
            "mode={mode}, phase={phase}, output={text}"
        );
    }
}

#[test]
fn doctor_warns_on_legacy_files_test_layout() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);

    let output = run_dow(dir.path(), &["doctor"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = warnings(&result);
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("tests declared under files")),
        "warnings: {:?}",
        warnings
    );

    // Checking must not rewrite the file.
    let content = fs::read_to_string(doc.join("task/task_2026-07-12.md")).unwrap();
    assert!(content.contains("      test: [tests/a.rs, bash tests/run.sh]"));
}

#[test]
fn doctor_fix_migrates_legacy_files_test_to_top_level_block() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);

    // Migration is global-only: a plain --fix is blocked while the legacy
    // layout is pending, and must not rewrite the file.
    let plain = run_dow(dir.path(), &["doctor", "--fix"]);
    assert_eq!(plain.status.code(), Some(2));
    let plain_text = String::from_utf8_lossy(&plain.stdout);
    let plain_result: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert!(
        plain_result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item
                .as_str()
                .unwrap()
                .contains("cross-version migration is pending")),
        "errors: {:?}",
        plain_result["errors"]
    );
    assert!(
        plain_text.contains("dow doctor --fix --global")
            && plain_text.contains("dow doctor --fix --force"),
        "stdout: {plain_text}"
    );
    let content = fs::read_to_string(doc.join("task/task_2026-07-12.md")).unwrap();
    assert!(content.contains("      test: [tests/a.rs, bash tests/run.sh]"));

    // --force opts out of the migration and runs only normal fixes.
    let forced = run_dow(dir.path(), &["doctor", "--fix", "--force"]);
    assert!(forced.status.success());
    let forced_result: serde_json::Value = serde_json::from_slice(&forced.stdout).unwrap();
    assert!(
        warnings(&forced_result)
            .iter()
            .any(|warning| warning.contains("cross-version migration still pending")),
        "warnings: {:?}",
        warnings(&forced_result)
    );
    let content = fs::read_to_string(doc.join("task/task_2026-07-12.md")).unwrap();
    assert!(content.contains("      test: [tests/a.rs, bash tests/run.sh]"));

    let output = run_dow(dir.path(), &["doctor", "--fix", "--global", "-v"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["fixed"].as_array().unwrap().iter().any(|item| item
            .as_str()
            .unwrap()
            .contains("moved tests from files to a top-level test list")),
        "fixed: {:?}",
        result["fixed"]
    );
    assert!(
        !warnings(&result)
            .iter()
            .any(|warning| warning.contains("tests declared under files")),
        "warnings after fix: {:?}",
        warnings(&result)
    );

    let content = fs::read_to_string(doc.join("task/task_2026-07-12.md")).unwrap();
    assert!(!content.contains("      test: ["), "content:\n{}", content);
    assert!(content.contains("  - test:\n"), "content:\n{}", content);
    assert!(content.contains("      - tests/a.rs"));
    assert!(content.contains("      - bash tests/run.sh"));

    // The migrated entries stay readable and executable.
    let show = run_dow(dir.path(), &["show", "T001", "-v"]);
    assert!(show.status.success());
    let json: serde_json::Value = serde_json::from_slice(&show.stdout).unwrap();
    assert_eq!(
        json["test"],
        serde_json::json!(["tests/a.rs", "bash tests/run.sh"])
    );
}

#[test]
fn doctor_accepts_current_layout_without_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_current_task(&doc);

    let output = run_dow(dir.path(), &["doctor"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !warnings(&result)
            .iter()
            .any(|warning| warning.contains("tests declared under files")),
        "warnings: {:?}",
        warnings(&result)
    );
}

#[test]
fn unreadable_documents_abort_checks_and_all_fix_modes_before_any_writes() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);
    let target = doc.join("task/task_2026-07-12.md");
    let before = fs::read(&target).unwrap();
    let unreadable = doc.join("SPEC.md");
    fs::write(&unreadable, [0xff, 0xfe]).unwrap();
    let gitignore = fs::read(dir.path().join(".gitignore")).unwrap();
    for args in [
        vec!["doctor"],
        vec!["doctor", "--fix"],
        vec!["doctor", "--fix", "--force"],
        vec!["doctor", "--fix", "--global"],
    ] {
        let output = run_dow(dir.path(), &args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["pass"], false);
        let errors = result["errors"].to_string();
        assert!(
            errors.contains("SPEC.md") && errors.contains("file cannot be read"),
            "{errors}"
        );
        assert_eq!(fs::read(&target).unwrap(), before);
        assert_eq!(fs::read(&unreadable).unwrap(), [0xff, 0xfe]);
        assert_eq!(fs::read(dir.path().join(".gitignore")).unwrap(), gitignore);
        assert!(!doc.join(".lock").exists());
        assert!(!doc.parent().unwrap().join(".lock").exists());
    }
}

#[cfg(unix)]
#[test]
fn unreadable_managed_file_is_reported_with_its_path() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);
    let task = doc.join("task/task_2026-07-12.md");
    let before = fs::read(&task).unwrap();
    fs::set_permissions(&task, fs::Permissions::from_mode(0o000)).unwrap();
    // A dangling managed file also makes this test deterministic under root.
    symlink(doc.join("missing"), doc.join("TEST.md")).unwrap();
    let output = run_dow(dir.path(), &["doctor", "--fix", "--global"]);
    fs::set_permissions(&task, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(result["errors"].to_string().contains("file cannot be read"));
    assert_eq!(fs::read(&task).unwrap(), before);
    assert!(fs::symlink_metadata(doc.join("TEST.md"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn global_fix_covers_nested_branch_roots() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    add_legacy_branch(&doc, "feature/nested");
    let nested = doc
        .parent()
        .unwrap()
        .join("feature/nested/task/task_2026-07-12.md");
    let output = run_dow(dir.path(), &["doctor", "--fix", "--global"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(fs::read_to_string(nested).unwrap().contains("  - test:\n"));
}

fn create_legacy_archive(dir: &Path) {
    let conn = rusqlite::Connection::open(dir.join(".dev-doc/archive.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            version TEXT NOT NULL,
            source_file TEXT NOT NULL,
            file_title TEXT,
            task_id TEXT NOT NULL,
            title TEXT NOT NULL,
            completed INTEGER NOT NULL DEFAULT 1,
            priority TEXT,
            refs TEXT,
            files_create TEXT,
            files_modify TEXT,
            files_test TEXT,
            depends_on TEXT,
            complexity TEXT,
            done_when TEXT
        );
        INSERT INTO tasks (version, source_file, file_title, task_id, title, completed, priority, refs, files_create, files_modify, files_test, depends_on, complexity, done_when)
        VALUES ('0.0.1', 'task_2026-07-01_1.md', 'TASK - old', 'TASK-T001', 'old task', 1, 'P1', '', '[]', '[\"src/lib.rs\"]', '[\"tests/a.rs\"]', '[]', 'S', '[\"ok\"]');",
    )
    .unwrap();
}

#[test]
fn failed_archive_step_restores_bytes_after_schema_initialization() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);
    create_legacy_archive(dir.path());
    let path = dir.path().join(".dev-doc/archive.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("UPDATE tasks SET refs='user-request'; CREATE TRIGGER fail_refs BEFORE UPDATE OF refs ON tasks BEGIN SELECT RAISE(ABORT, 'forced refs failure'); END;").unwrap();
    }
    let before = fs::read(&path).unwrap();
    let output = run_dow(dir.path(), &["doctor", "--fix", "--global", "-v"]);
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["errors"].to_string().contains("forced refs failure"),
        "{result}"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(result["fixed"]
        .to_string()
        .contains("moved tests from files"));
    assert!(!result["fixed"].to_string().contains("archive.db"));
    assert!(fs::read_to_string(doc.join("task/task_2026-07-12.md"))
        .unwrap()
        .contains("  - test:\n"));
    assert!(!path.with_file_name("archive.db-journal").exists());
    assert!(!path.with_file_name(".lock").exists());
}

#[test]
fn late_archive_failure_preserves_earlier_committed_migrations() {
    let dir = tempfile::tempdir().unwrap();
    setup_project(dir.path());
    create_legacy_archive(dir.path());
    let path = dir.path().join(".dev-doc/archive.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("UPDATE tasks SET refs='user-request'; CREATE TRIGGER fail_source BEFORE UPDATE OF source_file ON tasks BEGIN SELECT RAISE(ABORT, 'forced source failure'); END;").unwrap();
    }
    let output = run_dow(dir.path(), &["doctor", "--fix", "--global", "-v"]);
    assert_eq!(output.status.code(), Some(1));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["errors"]
            .to_string()
            .contains("forced source failure"),
        "{result}"
    );
    assert!(result["fixed"]
        .to_string()
        .contains("archive.db: migrated refs"));
    assert!(result["fixed"].to_string().contains("renamed files_test"));
    assert!(!result["fixed"].to_string().contains("normalized"));
    let conn = rusqlite::Connection::open(path).unwrap();
    let (refs, source): (String, String) = conn
        .query_row("SELECT refs, source_file FROM tasks", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(refs, "[\"user-request\"]");
    assert_eq!(source, "task_2026-07-01_1.md");
    assert!(archive_columns(dir.path()).contains(&"test".to_string()));
}

#[test]
fn archive_checks_and_migration_gate_leave_database_bytes_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    setup_project(dir.path());
    create_legacy_archive(dir.path());
    let path = dir.path().join(".dev-doc/archive.db");
    let before = fs::read(&path).unwrap();
    run_dow(dir.path(), &["doctor"]);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        run_dow(dir.path(), &["doctor", "--fix"]).status.code(),
        Some(2)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

fn archive_columns(dir: &Path) -> Vec<String> {
    let conn = rusqlite::Connection::open(dir.join(".dev-doc/archive.db")).unwrap();
    let mut stmt = conn.prepare("PRAGMA table_info(tasks)").unwrap();
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    names
}

#[test]
fn doctor_warns_on_legacy_archive_column() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());
    create_legacy_archive(dir.path());

    let output = run_dow(dir.path(), &["doctor"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        warnings(&result)
            .iter()
            .any(|warning| warning.contains("legacy files_test column")),
        "warnings: {:?}",
        warnings(&result)
    );
    assert!(archive_columns(dir.path())
        .iter()
        .any(|column| column == "files_test"));
}

#[test]
fn doctor_fix_renames_archive_column_and_keeps_rows() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());
    create_legacy_archive(dir.path());

    let output = run_dow(dir.path(), &["doctor", "--fix", "--global", "-v"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["fixed"].as_array().unwrap().iter().any(|item| item
            .as_str()
            .unwrap()
            .contains("renamed files_test column to test")),
        "fixed: {:?}",
        result["fixed"]
    );

    let columns = archive_columns(dir.path());
    assert!(columns.iter().any(|column| column == "test"));
    assert!(!columns.iter().any(|column| column == "files_test"));

    let conn = rusqlite::Connection::open(dir.path().join(".dev-doc/archive.db")).unwrap();
    let value: String = conn
        .query_row(
            "SELECT test FROM tasks WHERE task_id = 'TASK-T001'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "[\"tests/a.rs\"]");
}

#[test]
fn doctor_without_global_skips_other_branches() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    add_legacy_branch(&doc, "other-branch");

    let output = run_dow(dir.path(), &["doctor"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !warnings(&result)
            .iter()
            .any(|warning| warning.contains("tests declared under files")),
        "warnings: {:?}",
        warnings(&result)
    );
}

#[test]
fn doctor_global_scans_status_directories_named_task_issue_and_archive() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    for branch in ["task", "issue", "archive"] {
        add_legacy_branch(&doc, branch);
    }

    let output = run_dow(dir.path(), &["doctor", "--global"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let found = warnings(&result);
    for branch in ["task", "issue", "archive"] {
        assert!(
            found.iter().any(|warning| warning.contains(&format!("{branch}: "))),
            "expected warning from {branch} branch, got: {found:?}"
        );
    }
}

#[test]
fn doctor_global_detects_and_fixes_other_branches() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    add_legacy_branch(&doc, "other-branch");
    let other_task = dir
        .path()
        .join(".dev-doc/other-branch/task/task_2026-07-12.md");

    let output = run_dow(dir.path(), &["doctor", "--global"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        warnings(&result)
            .iter()
            .any(|warning| warning.contains("other-branch: ") && warning.contains("legacy layout")),
        "warnings: {:?}",
        warnings(&result)
    );

    let output = run_dow(dir.path(), &["doctor", "--global", "--fix", "-v"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["fixed"].as_array().unwrap().iter().any(|item| item
            .as_str()
            .unwrap()
            .contains("other-branch: ")
            && item.as_str().unwrap().contains("moved tests from files")),
        "fixed: {:?}",
        result["fixed"]
    );

    let content = fs::read_to_string(&other_task).unwrap();
    assert!(!content.contains("      test: ["), "content:\n{}", content);
    assert!(content.contains("  - test:\n"));
}

#[test]
fn doctor_fix_blocked_by_pending_migration_names_the_culprit() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);

    let output = run_dow(dir.path(), &["doctor", "--fix"]);
    assert_eq!(output.status.code(), Some(2));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors: Vec<String> = result["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    assert_eq!(errors.len(), 1);
    let message = &errors[0];
    assert!(
        message.contains("cross-version migration is pending"),
        "{message}"
    );
    assert!(message.contains("top-level test list"), "{message}");
    assert!(message.contains("dow doctor --fix --global"), "{message}");
    assert!(message.contains("dow doctor --fix --force"), "{message}");

    // A blocked run stays read-only: the legacy layout survives untouched.
    let content = fs::read_to_string(doc.join("task/task_2026-07-12.md")).unwrap();
    assert!(content.contains("      test: [tests/a.rs, bash tests/run.sh]"));
}

#[test]
fn doctor_fix_passes_when_no_migration_is_pending() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_current_task(&doc);

    // A normal fix on current-layout data runs without the gate firing.
    let output = run_dow(dir.path(), &["doctor", "--fix"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("cross-version migration")),
        "errors: {:?}",
        result["errors"]
    );
}

#[test]
fn doctor_fix_alias_is_blocked_the_same_way() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_legacy_task(&doc);

    let output = run_dow(dir.path(), &["fix"]);
    assert_eq!(output.status.code(), Some(2));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        result["errors"].as_array().unwrap().iter().any(|item| item
            .as_str()
            .unwrap()
            .contains("cross-version migration is pending")),
        "errors: {:?}",
        result["errors"]
    );
}

#[test]
fn doctor_fix_blocked_by_legacy_archive_column() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());
    create_legacy_archive(dir.path());

    let output = run_dow(dir.path(), &["doctor", "--fix"]);
    assert_eq!(output.status.code(), Some(2));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let message = result["errors"][0].as_str().unwrap().to_string();
    assert!(
        message.contains("cross-version migration is pending"),
        "{message}"
    );
    assert!(message.contains("legacy files_test column"), "{message}");

    // `dow fix` is blocked by the same pending migration.
    let output = run_dow(dir.path(), &["fix"]);
    assert_eq!(output.status.code(), Some(2));

    // --force runs normal fixes; the pending migration is reported, not fixed.
    let forced = run_dow(dir.path(), &["doctor", "--fix", "--force"]);
    assert!(forced.status.success());
    let forced_result: serde_json::Value = serde_json::from_slice(&forced.stdout).unwrap();
    assert!(
        warnings(&forced_result)
            .iter()
            .any(|warning| warning.contains("still pending") && warning.contains("files_test")),
        "warnings: {:?}",
        warnings(&forced_result)
    );
    assert!(archive_columns(dir.path())
        .iter()
        .any(|column| column == "files_test"));
}

#[test]
fn doctor_fix_blocked_by_legacy_refs_in_task_file() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    fs::write(
        doc.join("task/task_2026-07-12.md"),
        "---\ntitle: TASK - legacy refs\nnums: 1\n---\n\n- [ ] TASK-T001: legacy refs\n  - type: feat\n  - priority: P1\n  - refs: user-request, SPEC-AC-001\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - migrated\n",
    )
    .unwrap();

    let output = run_dow(dir.path(), &["doctor", "--fix"]);
    assert_eq!(output.status.code(), Some(2));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let message = result["errors"][0].as_str().unwrap().to_string();
    assert!(message.contains("legacy refs"), "{message}");
}

#[test]
fn doctor_fix_rolls_back_a_failed_merge_step_and_keeps_earlier_steps() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    // Current-layout task that step "fix task files" would not touch; a
    // legacy per-batch issue file makes the merge step run. The merged
    // per-day file is made unwritable so the merge fails mechanically.
    write_current_task(&doc);
    fs::write(
        doc.join("issue/issue_2026-07-12_1.md"),
        "---\nsource: bug\nnums: 1\n---\n\n- [ ] ISSUE-I001: legacy batch\n  - severity: P1\n  - location: src/a.rs:1\n  - desc: legacy\n  - reproduce: run\n  - fix: none\n",
    )
    .unwrap();
    let per_day = doc.join("issue/issue_2026-07-12.md");
    fs::write(&per_day, "").unwrap();
    let mut perms = fs::metadata(&per_day).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    perms.set_mode(0o444);
    fs::set_permissions(&per_day, perms).unwrap();

    let output = run_dow(dir.path(), &["doctor", "--fix", "--global"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors: Vec<String> = result["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    assert!(
        errors
            .iter()
            .any(|error| error.contains("fix step") && error.contains("rolled back")),
        "errors: {errors:?}"
    );

    // The failed merge left no half-merged state: the legacy file survives
    // untouched and the per-day file keeps its pre-run content.
    let legacy = fs::read_to_string(doc.join("issue/issue_2026-07-12_1.md")).unwrap();
    assert!(legacy.contains("ISSUE-I001"));
    assert_eq!(fs::read_to_string(&per_day).unwrap(), "");
    let mut perms = fs::metadata(&per_day).unwrap().permissions();
    perms.set_mode(0o644);
    fs::set_permissions(&per_day, perms).unwrap();
}

#[test]
fn doctor_failed_step_drops_its_own_partial_success_messages() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    // A second branch root so the merge step succeeds for one root and then
    // fails mechanically for the next: the partial success messages of the
    // failed step must not appear in `fixed`.
    let other = dir.path().join(".dev-doc").join("feature");
    fs::create_dir_all(other.join("issue")).unwrap();
    fs::write(
        other.join("STATUS.yaml"),
        "name: test\nphase: DEV\nmode: fast\nupdated: 2026-05-26 10:00\nstarted: 2026-05-26 09:00\n",
    )
    .unwrap();

    fs::write(
        doc.join("issue/issue_2026-07-12_1.md"),
        "---\nsource: bug\nnums: 1\n---\n\n- [ ] ISSUE-I001: legacy batch\n  - severity: P1\n  - location: src/a.rs:1\n  - desc: legacy\n  - reproduce: run\n  - fix: none\n",
    )
    .unwrap();
    // The first root sorts before "feature", so the merge for the first root
    // completes (partial success) before the second root's write fails.
    let blocked_per_day = other.join("issue/issue_2026-07-12.md");
    fs::write(
        &blocked_per_day,
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I003: existing\n  - severity: P1\n  - location: src/c.rs:1\n  - desc: kept\n  - reproduce: run\n  - fix: none\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(&blocked_per_day).unwrap().permissions();
    perms.set_mode(0o444);
    fs::set_permissions(&blocked_per_day, perms).unwrap();

    let output = run_dow(dir.path(), &["doctor", "--fix", "--global"]);
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let fixed: Vec<String> = result["fixed"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect();
    assert!(
        fixed.iter().all(|message| !message.contains("merged")),
        "the rolled-back step's success messages must not appear in fixed: {fixed:?}"
    );
    assert!(
        result["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item.as_str().unwrap().contains("rolled back")),
        "errors: {:?}",
        result["errors"]
    );
    // The rollback removed the first root's merged file again: the legacy
    // batch file still exists and the per-day file was never created.
    assert!(doc.join("issue/issue_2026-07-12_1.md").exists());
    assert!(!doc.join("issue/issue_2026-07-12.md").exists());

    let mut perms = fs::metadata(&blocked_per_day).unwrap().permissions();
    perms.set_mode(0o644);
    fs::set_permissions(&blocked_per_day, perms).unwrap();
}
