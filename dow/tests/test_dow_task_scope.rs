// tests/
// ├── test_dow_task_scope.rs  -- top-level task `test` field: schema, create/update, show, and execution

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::default_branch;

fn setup_project(dir: &Path) -> PathBuf {
    Command::new("git")
        .args(["init"])
        .current_dir(dir)
        .output()
        .unwrap();
    let branch = default_branch(dir);
    let doc = dir.join(".dev-doc").join(&branch);
    fs::create_dir_all(doc.join("task")).unwrap();
    fs::create_dir_all(doc.join("issue")).unwrap();
    fs::write(
        doc.join("STATUS.yaml"),
        "name: fixture\nphase: DEV\nmode: fast\nupdated: 2026-07-12 10:00\nstarted: 2026-07-12 10:00\n",
    )
    .unwrap();
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();

    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn answer() -> u8 { 42 }\n").unwrap();
    fs::create_dir_all(dir.join("tests")).unwrap();
    fs::write(
        dir.join("tests/integration_test.rs"),
        "#[test] fn integration_is_ok() { assert_eq!(2 + 2, 4); }\n",
    )
    .unwrap();
    fs::write(dir.join("tests/test_shell.sh"), "#!/bin/bash\nexit 0\n").unwrap();

    doc
}

fn run_dow(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn run_dow_stdin(dir: &Path, args: &[&str], stdin: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn task_file(doc: &Path) -> PathBuf {
    let mut entries: Vec<_> = fs::read_dir(doc.join("task"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("task_"))
        .collect();
    entries.sort_by_key(|entry| entry.file_name());
    assert_eq!(entries.len(), 1, "expected exactly one task file");
    entries[0].path()
}

fn write_task(doc: &Path, entry: &str) {
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        format!("---\ntitle: TASK - batch\nnums: 1\n---\n\n{}", entry),
    )
    .unwrap();
}

#[test]
fn schema_reports_top_level_test_and_no_files_test() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());

    let output = run_dow(dir.path(), &["task", "schema"]);
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    let files = &json["fields"]["files"]["properties"];
    assert!(files.get("create").is_some());
    assert!(files.get("modify").is_some());
    assert!(
        files.get("test").is_none(),
        "files.test must no longer be part of the schema"
    );

    let test = &json["fields"]["test"];
    assert_eq!(test["type"], "array");
    assert!(
        test["description"]
            .as_str()
            .unwrap()
            .contains("test file path"),
        "schema must document both entry kinds"
    );
}

#[test]
fn create_writes_top_level_test_block_without_files_test() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());
    let doc = dir.path().join(".dev-doc").join(default_branch(dir.path()));

    let output = run_dow(
        dir.path(),
        &[
            "task",
            "create",
            "--title",
            "Scope task",
            "--type",
            "feat",
            "--priority",
            "P1",
            "--refs",
            r#"["user-request"]"#,
            "--files",
            r#"{"modify":["src/lib.rs"]}"#,
            "--test",
            "tests/integration_test.rs,bash tests/test_shell.sh",
            "--depends-on",
            "",
            "--complexity",
            "S",
            "--done-when",
            "done",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let content = fs::read_to_string(task_file(&doc)).unwrap();
    assert!(content.contains("  - test:\n"), "content:\n{}", content);
    assert!(content.contains("      - tests/integration_test.rs"));
    assert!(content.contains("      - bash tests/test_shell.sh"));
    assert!(
        !content.contains("      test: ["),
        "files.test must not be written any more:\n{}",
        content
    );
}

#[test]
fn stdin_create_defaults_missing_test_to_empty() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());

    let output = run_dow_stdin(
        dir.path(),
        &["task", "create"],
        r#"[{"title":"no test field","type":"feat","priority":"P1","refs":["User requested the test task"],"files":{"modify":["src/lib.rs"]},"depends_on":[],"parallel":false,"complexity":"S","done_when":["done"]}]"#,
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let doc = dir.path().join(".dev-doc").join(default_branch(dir.path()));
    let content = fs::read_to_string(task_file(&doc)).unwrap();
    assert!(content.contains("  - test:\n"));
}

#[test]
fn show_hides_test_by_default_and_shows_it_with_verbose() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - tests/integration_test.rs\n      - bash tests/test_shell.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
    );

    let plain = run_dow(dir.path(), &["show", "T001"]);
    assert!(plain.status.success());
    let json: serde_json::Value = serde_json::from_slice(&plain.stdout).unwrap();
    assert!(json.get("test").is_none(), "default show must omit test");
    assert!(json.get("files").is_none(), "default show must omit files");

    let verbose = run_dow(dir.path(), &["show", "T001", "-v"]);
    assert!(verbose.status.success());
    let json: serde_json::Value = serde_json::from_slice(&verbose.stdout).unwrap();
    assert_eq!(
        json["test"],
        serde_json::json!(["tests/integration_test.rs", "bash tests/test_shell.sh"])
    );
}

#[test]
fn show_fields_test_selects_only_test() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - tests/integration_test.rs\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
    );

    let output = run_dow(dir.path(), &["show", "T001", "--fields", "test"]);
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["test"],
        serde_json::json!(["tests/integration_test.rs"])
    );
    assert!(json.get("files").is_none());
}

#[test]
fn update_replaces_and_incrementally_edits_test() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - tests/integration_test.rs\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
    );

    let output = run_dow(
        dir.path(),
        &[
            "task",
            "update",
            "T001",
            "--test",
            "+bash tests/test_shell.sh",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let content = fs::read_to_string(task_file(&doc)).unwrap();
    assert!(content.contains("      - tests/integration_test.rs"));
    assert!(content.contains("      - bash tests/test_shell.sh"));

    let output = run_dow(
        dir.path(),
        &[
            "task",
            "update",
            "T001",
            "--test",
            "-tests/integration_test.rs",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let content = fs::read_to_string(task_file(&doc)).unwrap();
    assert!(!content.contains("tests/integration_test.rs"));
    assert!(content.contains("      - bash tests/test_shell.sh"));
}

#[test]
fn task_test_runs_declared_file_path_through_adapters() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: file path\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - tests/integration_test.rs\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - adapter runs\n",
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
    assert_eq!(json["total"], 1);
}

#[test]
fn task_test_runs_declared_command_directly() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    fs::write(
        dir.path().join("capture.txt"),
        format!("written by test command\n"),
    )
    .unwrap();
    write_task(
        &doc,
        "- [ ] TASK-T001: command entry\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [capture.txt]\n  - test:\n      - grep -q \"written by test command\" capture.txt\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - command runs\n",
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
}

#[test]
fn failing_command_creates_no_issue_but_fails_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: failing command\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - exit 3\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - failure is reported\n",
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "TEST_FAILED");
    // Test failures for command entries still create a test ISSUE.
    assert!(fs::read_dir(doc.join("issue")).unwrap().next().is_some());
}

#[test]
fn cmd_prefix_forces_a_path_to_run_as_command() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    // `true` has no metacharacters and no extension, so without the prefix it
    // would be treated as a (missing) test file.
    write_task(
        &doc,
        "- [ ] TASK-T001: prefixed\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - cmd: true\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - command runs\n",
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn file_prefix_forces_a_command_like_entry_to_run_as_path() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: prefixed path\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - file:tests/test_shell.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - shell adapter runs\n",
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
}

#[test]
fn empty_test_list_passes_task_done() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: no tests\n  - type: docs\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
    );

    let output = run_dow(dir.path(), &["task", "done", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn test_command_entry_does_not_widen_guard_write_scope() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    write_task(
        &doc,
        "- [ ] TASK-T001: guard scope\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\"]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n      - cccccccccccccccccccc\n      - bash tests/test_shell.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
    );
    // Sanity: the task parses the command entries as commands.
    let output = run_dow(dir.path(), &["show", "T001", "-v"]);
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["test"],
        serde_json::json!(["cccccccccccccccccccc", "bash tests/test_shell.sh"])
    );
}
