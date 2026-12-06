mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::default_branch;

fn setup_project(dir: &Path, ci: &str) -> std::path::PathBuf {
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
        "name: test\nphase: DEV\nmode: fast\nupdated: 2026-07-12 10:00\nstarted: 2026-07-12 10:00\n",
    )
    .unwrap();
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    fs::write(dir.join(".dev-doc/test.ci"), ci).unwrap();
    doc
}

#[test]
fn test_full_ci_runs_all_commands() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(
        dir.path(),
        "test:\n  run: printf first\n  run: printf second\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
    assert_eq!(json["total"], 2);
    assert_eq!(json["passed"], 2);
    assert!(json["message"].is_null());
}

#[test]
fn test_task_ci_expands_task_placeholders() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(
        dir.path(),
        "devtest:\n  run: test -n {{task_id}} && test -f {{test_files}}\n",
    );
    fs::create_dir_all(dir.path().join("tests")).unwrap();
    fs::write(dir.path().join("tests/task.sh"), "#!/bin/sh\nexit 0\n").unwrap();
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] TASK-T001: config task\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - tests/task.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - config works\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "TASK-T001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["target"], "TASK-T001");
    assert_eq!(json["outcome"], "PASS");
}

#[test]
fn task_test_aliases_share_canonical_target_and_issue() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path(), "");
    fs::write(
        dir.path().join("fail.sh"),
        "#!/bin/sh\necho alias failure >&2\nexit 1\n",
    )
    .unwrap();
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] TASK-T001: alias task\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - fail.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - accepts aliases\n",
    )
    .unwrap();

    for selector in ["T1", "t001", "task-t1"] {
        let output = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["test", selector])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "selector: {selector}");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["target"], "TASK-T001");
    }

    let issues = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(issues.len(), 1);
    let issue = fs::read_to_string(issues[0].path()).unwrap();
    assert_eq!(issue.matches("Test TASK-T001 fail:").count(), 1);
    assert!(issue.contains("alias failure"));

    fs::write(dir.path().join("fail.sh"), "#!/bin/sh\nexit 0\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "TASK-T001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let issue = fs::read_to_string(issues[0].path()).unwrap();
    assert!(issue.contains("- [x] ISSUE-I001"));
}

#[test]
fn test_rejects_issue_ids_and_avoids_partial_task_id_matches() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path(), "");
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] TASK-T0010: similar task\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - file:tests/task.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - exact match\n",
    )
    .unwrap();

    let issue_selector = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!issue_selector.status.success());
    assert!(String::from_utf8_lossy(&issue_selector.stderr).contains("not a task ID"));

    let partial_match = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "T001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(partial_match.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&partial_match.stdout).contains("not found"),
        "stdout: {}; stderr: {}",
        String::from_utf8_lossy(&partial_match.stdout),
        String::from_utf8_lossy(&partial_match.stderr)
    );
}

#[test]
fn test_empty_task_files_passes() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path(), "");
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] TASK-T001: empty task\n  - type: docs\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - docs work\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "TASK-T001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
    assert_eq!(json["total"], 0);
}

#[test]
fn test_invalid_ci_is_precondition_failure() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path(), "test:\n  invalid: value\n");

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PRECONDITION_FAILED");
    assert_eq!(json["precondition_failed"], 1);
    let issue_files: Vec<_> = fs::read_dir(
        dir.path()
            .join(".dev-doc")
            .join(default_branch(dir.path()))
            .join("issue"),
    )
    .unwrap()
    .flatten()
    .collect();
    assert!(issue_files.is_empty());
}

#[test]
fn test_failed_ci_creates_existing_issue_shape() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(
        dir.path(),
        "test:\n  run: printf 'raw failure' >&2; exit 3\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "TEST_FAILED");
    let issue_file = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with("issue_"))
        .unwrap();
    let issue = fs::read_to_string(issue_file.path()).unwrap();
    assert!(issue.contains("Test TASK-T00 fail:raw failure"));
    assert!(issue.contains("raw failure"));
    assert!(issue.contains("type: test"));
    assert!(json["message"].is_null());
}

#[test]
fn test_full_ci_reuses_latest_issue_closes_on_pass_and_reopens_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path(), "test:\n  run: sh test-run.sh\n");
    let script = dir.path().join("test-run.sh");
    fs::write(&script, "#!/bin/sh\necho first failure >&2\nexit 1\n").unwrap();

    for _ in 0..2 {
        let output = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["test"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
    }
    let issue_path = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with("issue_"))
        .unwrap()
        .path();
    let first_issue = fs::read_to_string(&issue_path).unwrap();
    assert_eq!(first_issue.matches("- [ ] ISSUE-I").count(), 1);
    assert!(first_issue.contains("first failure"));

    fs::write(&script, "#!/bin/sh\necho latest failure >&2\nexit 1\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let issue = fs::read_to_string(&issue_path).unwrap();
    assert_eq!(issue.matches("- [ ] ISSUE-I").count(), 1);
    assert!(issue.contains("latest failure"));
    assert!(!issue.contains("first failure"));

    fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["message"],
        "Tests passed; corresponding issue ISSUE-I001 was automatically closed."
    );
    let issue = fs::read_to_string(&issue_path).unwrap();
    assert!(issue.contains("- [x] ISSUE-I"));
    assert!(issue.contains("The corresponding test issue has been fixed."));

    fs::write(&script, "#!/bin/sh\necho failure after fix >&2\nexit 1\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let issue = fs::read_to_string(&issue_path).unwrap();
    assert_eq!(issue.matches("- [ ] ISSUE-I").count(), 1);
    assert!(issue.contains("failure after fix"));
    assert!(!issue.contains("- [x] ISSUE-I"));

    fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "--human"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout)
        .contains("Tests passed; corresponding issue ISSUE-I001 was automatically closed."));
}
