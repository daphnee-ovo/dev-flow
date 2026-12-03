// tests/
// ├── test_dow_rollback.rs  -- dow rollback restores archived items into today's files

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

fn run_dow(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn setup_rollback_env(dir: &Path) -> std::path::PathBuf {
    common::git_init_with_commit(dir);

    let branch = common::default_branch(dir);
    let doc = dir.join(".dev-doc").join(&branch);
    fs::create_dir_all(doc.join("task")).unwrap();
    fs::create_dir_all(doc.join("issue")).unwrap();

    fs::write(
        doc.join("STATUS.yaml"),
        "name: test\nphase: DEV\nmode: fast\nupdated: 2026-07-23 10:00\nstarted: 2026-07-23 09:00\n",
    )
    .unwrap();

    fs::write(
        doc.join("task/task_2026-07-22.md"),
        "---\ntitle: TASK - batch 2026-07-22\nnums: 1\n---\n\n- [x] TASK-T001: archived task\n  - type: feat\n  - priority: P1\n  - refs: [\"user-request\",\"Preserve commas, punctuation: and requirements\"]\n  - files:\n      create: []\n      modify: [src/a.rs]\n  - test:\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - ok\n",
    )
    .unwrap();

    fs::write(
        doc.join("issue/issue_2026-07-22.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：archived issue\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：d\n  - fix：patched\n",
    )
    .unwrap();

    fs::write(
        doc.join("CHANGELOG.md"),
        "# Changelog\n- rollback iteration\n",
    )
    .unwrap();
    fs::write(dir.join("VERSION"), format!("({})0.1.0\n", branch)).unwrap();
    fs::write(dir.join(".gitignore"), "tmp/\n").unwrap();

    Command::new("git")
        .args(["add", "-A"])
        .current_dir(dir)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "setup"])
        .current_dir(dir)
        .output()
        .unwrap();

    doc
}

fn iterate_and_archive(dir: &Path) {
    let preview = run_dow(dir, &["iterate", "--topic", "rollback", "--type", "patch"]);
    assert!(
        preview.status.success(),
        "preview failed: {}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let stdout = String::from_utf8_lossy(&preview.stdout);
    let json_start = stdout.find('{').expect("no JSON in preview output");
    let json: serde_json::Value = serde_json::from_str(&stdout[json_start..]).unwrap();
    let token = json["token"].as_str().unwrap().to_string();
    let confirm = run_dow(
        dir,
        &[
            "iterate",
            "--topic",
            "rollback",
            "--type",
            "patch",
            "--confirm",
            &token,
        ],
    );
    assert!(
        confirm.status.success(),
        "confirm failed: {}",
        String::from_utf8_lossy(&confirm.stderr)
    );
}

#[test]
fn rollback_restores_into_today_and_renumbers_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_rollback_env(dir.path());

    iterate_and_archive(dir.path());

    // New work occupies T001/I001 after the iteration.
    let output = run_dow(
        dir.path(),
        &[
            "task",
            "create",
            "--title",
            "new task",
            "--type",
            "feat",
            "--priority",
            "P1",
            "--refs",
            r#"["User requested the test task"]"#,
            "--files",
            r#"{"modify":["src/b.rs"]}"#,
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
        "task create failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = run_dow(
        dir.path(),
        &[
            "issue",
            "create",
            "--title",
            "new issue",
            "--severity",
            "P1",
            "--location",
            "b.rs:1",
            "--desc",
            "d",
            "--reproduce",
            "r",
            "--type",
            "other",
            "--files",
            r#"{"modify":["b.rs"]}"#,
        ],
    );
    assert!(
        output.status.success(),
        "issue create failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let rollback = run_dow(dir.path(), &["rollback", "--version", "0.1.0"]);
    assert!(
        rollback.status.success(),
        "rollback failed: {}",
        String::from_utf8_lossy(&rollback.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&rollback.stdout).unwrap();
    assert_eq!(json["restored_tasks"], 1);
    assert_eq!(json["restored_issues"], 1);

    let remapped = json["remapped_ids"].as_array().unwrap();
    assert!(
        remapped
            .iter()
            .any(|entry| entry["from"] == "TASK-T001" && entry["to"] == "TASK-T002"),
        "remapped: {:?}",
        remapped
    );
    assert!(
        remapped
            .iter()
            .any(|entry| entry["from"] == "ISSUE-I001" && entry["to"] == "ISSUE-I002"),
        "remapped: {:?}",
        remapped
    );

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let task_content = fs::read_to_string(doc.join(format!("task/task_{}.md", today))).unwrap();
    assert!(task_content.contains("TASK-T001: new task"));
    assert!(task_content.contains("TASK-T002: archived task"));
    let restored = run_dow(dir.path(), &["show", "T002", "-v"]);
    assert!(restored.status.success());
    let restored: serde_json::Value = serde_json::from_slice(&restored.stdout).unwrap();
    assert_eq!(
        restored["refs"],
        serde_json::json!([
            "user-request",
            "Preserve commas, punctuation: and requirements"
        ])
    );
    assert!(!task_content.contains("done_task_"));

    let issue_content = fs::read_to_string(doc.join(format!("issue/issue_{}.md", today))).unwrap();
    assert!(
        issue_content.contains("ISSUE-I001"),
        "content: {}",
        issue_content
    );
    assert!(
        issue_content.contains("new issue"),
        "content: {}",
        issue_content
    );
    assert!(
        issue_content.contains("ISSUE-I002") && issue_content.contains("archived issue"),
        "content: {}",
        issue_content
    );
    assert!(issue_content.contains("- type: test"));
    assert!(!issue_content.contains("source:"));
    assert!(!issue_content.contains("closed_issue_"));
}
