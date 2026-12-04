mod common;
#[path = "../src/error.rs"]
mod error;
#[path = "../src/core/repair_lock.rs"]
mod repair_lock;

use std::fs;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn locks_block_writes_but_allow_reads_at_both_levels() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let base = dir.path().join(".dev-doc");
    let doc = base.join(common::default_branch(dir.path()));
    let status = fs::read(doc.join("STATUS.yaml")).unwrap();
    for scope in [&doc, &base] {
        let lock = repair_lock::acquire(scope, &base).unwrap();
        for args in [
            vec!["status", "set", "--name", "blocked"],
            vec!["claim", "T001"],
            vec!["task", "create"],
            vec!["issue", "create"],
            vec!["hooks", "post-write", "--file", ".dev-doc/task.md"],
            vec!["hooks", "session-stop"],
            vec!["doctor", "--fix"],
        ] {
            let output = run(dir.path(), &args);
            assert_eq!(
                output.status.code(),
                Some(2),
                "{args:?}: {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        for args in [
            vec!["status"],
            vec!["task", "list"],
            vec!["issue", "list"],
            vec!["task", "schema"],
        ] {
            assert!(run(dir.path(), &args).status.success(), "{args:?}");
        }
        assert_eq!(fs::read(doc.join("STATUS.yaml")).unwrap(), status);
        drop(lock);
        assert!(!scope.join(".lock").exists());
    }
}

#[test]
fn lock_ownership_is_exclusive_and_released_during_unwind() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let doc = base.join("feature/topic");
    fs::create_dir_all(&doc).unwrap();
    let lock = repair_lock::acquire(&doc, base).unwrap();
    assert!(repair_lock::acquire(&doc, base).is_err());
    assert!(repair_lock::acquire(base, base).is_err());
    assert!(!base.join(".lock").exists());
    assert!(doc.join(".lock").exists());
    drop(lock);
    let other = base.join("other");
    fs::create_dir_all(&other).unwrap();
    let lock = repair_lock::acquire(&doc, base).unwrap();
    assert!(repair_lock::blocked_reason(&other, base).is_none());
    drop(lock);
    let panic = std::panic::catch_unwind(|| {
        let _lock = repair_lock::acquire(base, base).unwrap();
        assert!(repair_lock::blocked_reason(&doc, base).is_some());
        panic!("simulated repair failure");
    });
    assert!(panic.is_err());
    assert!(!base.join(".lock").exists());
}

#[test]
fn global_lock_does_not_initialize_a_new_nested_branch() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let base = dir.path().join(".dev-doc");
    let _lock = repair_lock::acquire(&base, &base).unwrap();
    Command::new("git")
        .args(["checkout", "-b", "feature/topic"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(
        run(dir.path(), &["status", "set", "--name", "blocked"])
            .status
            .code(),
        Some(2)
    );
    let _ = run(dir.path(), &["status"]);
    assert!(!base.join("feature").exists());
}

#[test]
fn doctor_releases_locks_on_success_and_migration_gate() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let base = dir.path().join(".dev-doc");
    let doc = base.join(common::default_branch(dir.path()));
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    for args in [vec!["doctor", "--fix"], vec!["doctor", "--fix", "--global"]] {
        let output = run(dir.path(), &args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(!base.join(".lock").exists());
        assert!(!doc.join(".lock").exists());
    }
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: legacy\nnums: 0\n---\n",
    )
    .unwrap();
    assert_eq!(run(dir.path(), &["doctor", "--fix"]).status.code(), Some(2));
    assert!(!doc.join(".lock").exists());
}
