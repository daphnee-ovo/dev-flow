// tests/
// ├── test_cli_contract.rs  -- CLI surface stays derived from the reference contracts

mod common;

use std::process::Command;

fn setup_env(dir: &std::path::Path) -> std::path::PathBuf {
    common::git_init_with_commit(dir);
    let branch = common::default_branch(dir);
    let doc = dir.join(".dev-doc").join(&branch);
    std::fs::create_dir_all(doc.join("task")).unwrap();
    std::fs::create_dir_all(doc.join("issue")).unwrap();
    std::fs::write(
        doc.join("STATUS.yaml"),
        "name: test\nphase: DEV\nmode: fast\nupdated: 2026-11-09 10:00\nstarted: 2026-11-09 09:00\n",
    )
    .unwrap();
    doc
}

fn help(dir: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn create_flags_follow_contract_field_names() {
    let dir = tempfile::tempdir().unwrap();
    setup_env(dir.path());

    let issue_help = help(dir.path(), &["issue", "create", "--help"]);
    for flag in ["--title", "--type", "--severity", "--location", "--desc", "--reproduce", "--files"] {
        assert!(issue_help.contains(flag), "missing {} in:\n{}", flag, issue_help);
    }
    assert!(
        !issue_help.contains("--file "),
        "singular --file must not exist:\n{}",
        issue_help
    );
    assert!(
        !issue_help.contains("--source"),
        "source was replaced by type:\n{}",
        issue_help
    );

    let task_help = help(dir.path(), &["task", "create", "--help"]);
    for flag in [
        "--title",
        "--type",
        "--priority",
        "--refs",
        "--files",
        "--test",
        "--depends-on",
        "--complexity",
        "--done-when",
    ] {
        assert!(task_help.contains(flag), "missing {} in:\n{}", flag, task_help);
    }
    assert!(
        !task_help.contains("--task-type"),
        "task-type must be renamed to --type:\n{}",
        task_help
    );
}

#[test]
fn update_flags_exclude_create_only_fields() {
    let dir = tempfile::tempdir().unwrap();
    setup_env(dir.path());

    let issue_update = help(dir.path(), &["issue", "update", "--help"]);
    assert!(issue_update.contains("--fix"), "issue update needs --fix");
    assert!(
        !issue_update.contains("--type"),
        "issue type is immutable after creation:\n{}",
        issue_update
    );
}
