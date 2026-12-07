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
