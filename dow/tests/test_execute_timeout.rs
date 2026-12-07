// tests/
// ├── test_execute_timeout.rs  -- wall-clock timeout for non-exempt dow commands

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn slow_stdin_pipe_is_killed_after_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .arg("task")
        .arg("create")
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Keep stdin open without writing. The command must count this blocked
    // read against the global timeout and terminate without waiting for EOF.
    let stdin = child.stdin.take().unwrap();
    let started = std::time::Instant::now();
    let mut status_code: Option<i32> = None;
    loop {
        match child.try_wait().expect("child status should be readable") {
            Some(status) => {
                status_code = status.code();
                break;
            }
            None if started.elapsed() <= std::time::Duration::from_secs(15) => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            None => break,
        }
    }
    let elapsed_at_status = started.elapsed();

    drop(stdin);
    if status_code.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }

    assert!(
        elapsed_at_status < std::time::Duration::from_secs(15),
        "child did not exit within 15s of the 5s budget"
    );
    assert!(elapsed_at_status >= std::time::Duration::from_secs(5));
    assert_eq!(status_code, Some(1));
}

fn setup_slow_task(dir: &Path) {
    common::git_init_with_commit(dir);
    let branch = common::default_branch(dir);
    let doc = dir.join(".dev-doc").join(branch);
    fs::create_dir_all(doc.join("task")).unwrap();
    fs::create_dir_all(doc.join("issue")).unwrap();
    fs::write(
        doc.join("STATUS.yaml"),
        "name: timeout-test\nphase: DEV\nmode: fast\nupdated: 2026-12-08 10:00\nstarted: 2026-12-08 09:00\n",
    )
    .unwrap();
    fs::write(
        doc.join("task/task_2026-12-08.md"),
        "---\ntitle: TASK - timeout\nnums: 1\n---\n\n- [ ] TASK-T001: slow test\n  - type: test\n  - priority: P1\n  - refs: [\"timeout exemption test\"]\n  - files:\n      create: []\n      modify: [dummy.txt]\n  - test:\n      - sleep 6\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - slow test completes\n",
    )
    .unwrap();
}

#[test]
fn test_command_is_exempt_from_global_timeout() {
    let dir = tempfile::tempdir().unwrap();
    setup_slow_task(dir.path());

    let started = std::time::Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["test", "T001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let elapsed = started.elapsed();

    assert!(
        output.status.success(),
        "slow Task test failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        elapsed >= std::time::Duration::from_millis(5500),
        "exempt command exited too quickly: {elapsed:?}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(15),
        "controlled six-second test took too long: {elapsed:?}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("timed out"),
        "exempt command must not report a timeout, got: {stderr}"
    );
}
