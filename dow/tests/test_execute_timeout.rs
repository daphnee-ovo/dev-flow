// tests/
// ├── test_execute_timeout.rs  -- wall-clock timeout for non-exempt dow commands

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn slow_stdin_pipe_is_killed_after_timeout() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .arg("task")
        .arg("create")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Keep stdin open without writing anything: the command blocks reading
    // stdin, which is an in-command wait and must count against the timeout.
    // The writer thread outlives the command on purpose; wait_with_output
    // would otherwise block until the pipe closes.
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(30));
        drop(stdin);
    });

    let started = std::time::Instant::now();
    let mut status_code: Option<i32> = None;
    loop {
        match child.try_wait().expect("child status should be readable") {
            Some(status) => {
                status_code = status.code();
                break;
            }
            None => {
                if started.elapsed() > std::time::Duration::from_secs(15) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    let elapsed_at_status = started.elapsed();

    writer.join().unwrap();

    assert!(
        elapsed_at_status < std::time::Duration::from_secs(15),
        "child did not exit within 15s of the 5s budget"
    );
    assert!(elapsed_at_status >= std::time::Duration::from_secs(5));
    assert_eq!(status_code, Some(1));
}

#[test]
fn exempt_command_waits_for_slow_stdin_eof() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .arg("test")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    stdin.flush().unwrap();
    drop(std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(7));
        drop(stdin);
    }));

    let started = std::time::Instant::now();
    let output = child.wait_with_output().unwrap();
    let elapsed = started.elapsed();

    // `dow test` is exempt: it must wait past the 5s budget instead of being
    // killed, and exit through its own precondition path, not the timeout.
    assert!(elapsed >= std::time::Duration::from_secs(6));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("timed out"),
        "exempt command must not report a timeout, got: {stderr}"
    );
}
