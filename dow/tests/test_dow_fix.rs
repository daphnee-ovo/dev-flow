// tests/test_dow_fix.rs -- regression coverage for GitHub issues #12 and #13

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn default_branch(dir: &Path) -> String {
    let output = Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn setup_env(dir: &Path) -> PathBuf {
    Command::new("git")
        .args(["init"])
        .current_dir(dir)
        .output()
        .unwrap();
    let branch = default_branch(dir);
    let doc = dir.join(".dev-doc").join(branch);
    fs::create_dir_all(doc.join("issue")).unwrap();
    fs::create_dir_all(doc.join("task")).unwrap();
    fs::write(
        doc.join("STATUS.yaml"),
        "name: test\nphase: DEV\nmode: quick\nupdated: 2026-06-23 10:00\nstarted: 2026-06-20 09:00\n",
    )
    .unwrap();
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    doc
}

fn run_fix(dir: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["doctor", "--fix", "-v"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "failed to parse fix output: {:?}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

#[test]
fn test_fix_renumbers_task_id_references_together() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let task = |id: &str, title: &str, depends_on: &str, refs: &str, done_when: &str| {
        format!(
            "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] {id}: {title}\n  - type: feat\n  - priority: P1\n  - refs: [{refs}]\n  - files:\n      create: []\n      modify: [src/lib.rs]\n  - test:\n  - depends_on: [{depends_on}]\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - {done_when}\n"
        )
    };
    fs::write(
        doc.join("task/task_2026-06-16.md"),
        task(
            "TASK-T004",
            "reference holder",
            "TASK-T001",
            "\"TASK-T001\"",
            "Requires TASK-T001",
        ),
    )
    .unwrap();
    for (date, id, title) in [
        ("2026-06-17", "TASK-T001", "duplicate one"),
        ("2026-06-18", "TASK-T001", "duplicate two"),
        ("2026-06-19", "TASK-T002", "third"),
        ("2026-06-20", "TASK-T003", "fourth"),
    ] {
        fs::write(
            doc.join(format!("task/task_{date}.md")),
            task(id, title, "", "\"user-request\"", "done"),
        )
        .unwrap();
    }

    run_fix(dir.path());

    let holder = fs::read_to_string(doc.join("task/task_2026-06-16.md")).unwrap();
    assert!(
        holder.contains("depends_on: [TASK-T002, TASK-T003]"),
        "{holder}"
    );
    assert!(
        holder.contains("refs: [\"TASK-T002, TASK-T003\"]"),
        "{holder}"
    );
    assert!(holder.contains("Requires TASK-T002, TASK-T003"), "{holder}");
    let duplicate_one = fs::read_to_string(doc.join("task/task_2026-06-17.md")).unwrap();
    let duplicate_two = fs::read_to_string(doc.join("task/task_2026-06-18.md")).unwrap();
    assert!(
        duplicate_one.contains("TASK-T002: duplicate one"),
        "{duplicate_one}"
    );
    assert!(
        duplicate_two.contains("TASK-T003: duplicate two"),
        "{duplicate_two}"
    );
}

#[test]
fn test_fix_leaves_checked_issue_file_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：fixed\n  - type: other\n  - severity: P1\n  - location：a.rs:1\n  - description：done\n  - reproduce：\n  - fix：patched\n",
    )
    .unwrap();

    let result = run_fix(dir.path());
    let fixed = result["fixed"].as_array().unwrap();
    assert!(
        !fixed
            .iter()
            .any(|item| item.as_str().unwrap().contains("closed_")),
        "fixed: {:?}",
        fixed
    );
    assert!(doc.join("issue/issue_2026-06-20.md").exists());
    assert!(!doc.join("issue/closed_issue_2026-06-20.md").exists());
}

#[test]
fn test_fix_renumbers_duplicate_issue_ids_across_files() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    for (date, location, title) in [
        ("2026-06-17", "a.rs:1", "old one"),
        ("2026-06-18", "b.rs:1", "old two"),
    ] {
        fs::write(
            doc.join(format!("issue/issue_{}.md", date)),
            format!(
                "---\nnums: 1\n---\n\n- [x] ISSUE-I001：{}\n  - type: other\n  - severity: P1\n  - location：{}\n  - description：done\n  - reproduce：\n  - fix：patched\n",
                title, location
            ),
        )
        .unwrap();
    }

    let result = run_fix(dir.path());
    let fixed = result["fixed"].as_array().unwrap();
    assert!(fixed
        .iter()
        .any(|item| item.as_str().unwrap().contains("renumbering")));

    let first = fs::read_to_string(doc.join("issue/issue_2026-06-17.md")).unwrap();
    let second = fs::read_to_string(doc.join("issue/issue_2026-06-18.md")).unwrap();
    assert!(first.contains("ISSUE-I001"));
    assert!(second.contains("ISSUE-I002"));
}
