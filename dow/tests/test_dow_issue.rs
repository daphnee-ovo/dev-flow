// tests/
// ├── test_dow_issue.rs  -- dow issue subcommands integration tests

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use common::default_branch;

fn setup_env(dir: &Path) -> std::path::PathBuf {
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
        "name: test\nphase: DEV\nmode: quick\nupdated: 2026-06-23 10:00\nstarted: 2026-06-20 09:00\n",
    ).unwrap();
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    doc
}

// ─── create tests ────────────────────────────────────────────────────────────

#[test]
fn create_rejects_file_scopes_empty_after_expansion() {
    let dir = tempfile::tempdir().unwrap();
    setup_env(dir.path());
    for files in [r#"{"modify":[""]}"#, r#"{"create":["   "]}"#, r#"{"modify":["{,}"]}"#] {
        let output = Command::new(env!("CARGO_BIN_EXE_dow")).args([
            "issue", "create", "--title", "test", "--severity", "P1", "--location", "a:1",
            "--desc", "d", "--reproduce", "r", "--type", "test", "--files", files,
        ]).current_dir(dir.path()).output().unwrap();
        assert!(!output.status.success(), "files: {files}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("non-empty"));
    }
}

#[test]
fn doctor_fixes_invalid_issue_types_and_preserves_valid_ones() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let path = doc.join("issue/issue_2026-06-20.md");
    fs::write(&path, "---\nnums: 3\n---\n\n- [ ] ISSUE-I001：invalid\n  - type: banana\n  - severity: P1\n  - location：a:1\n  - description：d\n  - reproduce：r\n  - fix：\n- [ ] ISSUE-I002：valid\n  - type: audit\n  - severity: P1\n  - location：b:1\n  - description：d\n  - reproduce：r\n  - fix：\n- [ ] ISSUE-I003：missing\n  - severity: P1\n  - location：c:1\n  - description：d\n  - reproduce：r\n  - fix：\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow")).args(["doctor", "--fix"]).current_dir(dir.path()).output().unwrap();
    assert!(output.status.success(), "stdout: {} stderr: {}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let content = fs::read_to_string(path).unwrap();
    assert!(!content.contains("banana"));
    assert_eq!(content.matches("- type: other").count(), 2);
    assert!(content.contains("- type: audit"));
}

#[test]
fn test_issue_create_with_flags() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "bug in parser",
            "--severity",
            "P0",
            "--location",
            "src/parser.rs:42",
            "--desc",
            "crashes on empty input",
            "--reproduce",
            "run with empty string",
            "--type",
            "test",
            "--files",
            r#"{"modify":["src/parser.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // Successful creation returns the generated issue ID.
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ISSUE-I001");

    // Verify file was created
    let issue_dir = doc.join("issue");
    let files: Vec<_> = fs::read_dir(&issue_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("issue_"))
        .collect();
    assert_eq!(files.len(), 1, "Expected one issue file created");

    let content = fs::read_to_string(files[0].path()).unwrap();
    assert!(content.contains("ISSUE-I001"));
    assert!(content.contains("bug in parser"));
    assert!(content.contains("severity: P0"));
    assert!(content.contains("src/parser.rs:42"));
    assert!(content.contains("crashes on empty input"));
    assert!(content.contains("- [ ]"));
}

#[test]
fn test_issue_create_with_stdin_json() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let json_input = r#"{"title":"memory leak","severity":"P1","location":"src/alloc.rs:10","desc":"grows unbounded","reproduce":"allocate in loop","type":"test","files":{"modify":["src/alloc.rs"]}}"#;

    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json_input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ISSUE-I001");
}

#[test]
fn test_issue_create_with_optional_files() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "scoped issue",
            "--severity",
            "P1",
            "--location",
            "src/main.rs:10",
            "--desc",
            "needs a scoped fix",
            "--reproduce",
            "run the test",
            "--type",
            "test",
            "--files",
            r#"{"modify":["src/main.rs","src/lib.rs"],"create":["src/new.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let issue_file = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("issue_")
        })
        .unwrap();
    let content = fs::read_to_string(issue_file.path()).unwrap();
    assert!(content.contains("files_modify: [src/main.rs, src/lib.rs]"));
    assert!(content.contains("files_create: [src/new.rs]"));
}

#[test]
fn test_issue_create_appends_to_today_file() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    for title in ["first", "second"] {
        let output = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args([
                "issue",
                "create",
                "--title",
                title,
                "--severity",
                "P1",
                "--location",
                "a.rs:1",
                "--desc",
                "d",
                "--reproduce",
                "r",
                "--type",
                "other",
                "--files",
                r#"{"modify":["a.rs"]}"#,
            ])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let files: Vec<_> = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(files.len(), 1, "one per-day issue file");
    let content = fs::read_to_string(files[0].path()).unwrap();
    assert!(content.contains("nums: 2"), "content: {}", content);
    assert!(content.contains("ISSUE-I001"), "content: {}", content);
    assert!(content.contains("ISSUE-I002"), "content: {}", content);
    assert_eq!(content.matches("- [ ]").count(), 2);
}

#[test]
fn test_issue_create_batch_json_single_file() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let json_input = r#"[
        {"title":"test one","severity":"P1","location":"a.rs:1","desc":"d1","reproduce":"r1","type":"test","files":{"modify":["a.rs"]}},
        {"title":"other one","severity":"P2","location":"b.rs:2","desc":"d2","reproduce":"r2","type":"other","files":{"modify":["b.rs"]}},
        {"title":"test two","severity":"P0","location":"c.rs:3","desc":"d3","reproduce":"r3","type":"test","files":{"create":["c.rs"]}}
    ]"#;

    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json_input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .collect::<Vec<_>>(),
        ["ISSUE-I001", "ISSUE-I002", "ISSUE-I003"]
    );

    let issue_files: Vec<_> = fs::read_dir(doc.join("issue")).unwrap().flatten().collect();
    assert_eq!(issue_files.len(), 1, "a batch creates a single file");
    let content = fs::read_to_string(issue_files[0].path()).unwrap();
    assert!(content.contains("nums: 3"));
    assert!(content.contains("ISSUE-I001"));
    assert!(content.contains("ISSUE-I002"));
    assert!(content.contains("ISSUE-I003"));
    assert!(content.contains("- type: test"));
    assert!(content.contains("- type: other"));
    assert!(content.contains("files_modify: [a.rs]"));
    assert!(content.contains("files_create: [c.rs]"));
}

#[test]
fn test_issue_create_batch_validation_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let json_input = r#"[
        {"title":"valid","severity":"P1","location":"a.rs:1","desc":"d","reproduce":"r","type":"test","files":{"modify":["a.rs"]}},
        {"title":"invalid","severity":"CRITICAL","location":"b.rs:1","desc":"d","reproduce":"r","type":"test","files":{"modify":["b.rs"]}}
    ]"#;

    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json_input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Invalid severity"));
    let issue_files: Vec<_> = fs::read_dir(doc.join("issue")).unwrap().flatten().collect();
    assert!(
        issue_files.is_empty(),
        "invalid batch must not create issue files"
    );
}

#[test]
fn test_issue_create_rejects_unscoped_files() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "unscoped",
            "--severity",
            "P1",
            "--location",
            "src/a.rs:1",
            "--desc",
            "d",
            "--reproduce",
            "r",
            "--type",
            "other",
            "--files",
            r#"{"create":[]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("files.create"));
    assert_eq!(fs::read_dir(doc.join("issue")).unwrap().count(), 0);
}

#[test]
fn test_issue_update_nested_files_incremental() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let issue_path = doc.join("issue/issue_2026-06-25.md");
    fs::write(
        &issue_path,
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：Update scope\n  - type: other\n  - severity: P1\n  - location：src/old.rs:1\n  - description：d\n  - reproduce：r\n  - files_modify: [old.rs]\n  - fix：\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "update",
            "ISSUE-I001",
            "--files",
            r#"{"modify":["+new.rs","-old.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let content = fs::read_to_string(issue_path).unwrap();
    assert!(content.contains("files_modify: [new.rs]"));
    assert!(!content.contains("files_modify: [old.rs]"));
}

#[test]
fn test_issue_update_rejects_task_test_scope() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let issue_path = doc.join("issue/issue_2026-06-25.md");
    fs::write(
        &issue_path,
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：Issue\n  - type: other\n  - severity: P1\n  - location：src/a.rs:1\n  - description：d\n  - reproduce：r\n  - files_modify: [src/a.rs]\n  - fix：\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "update",
            "ISSUE-I001",
            "--files",
            r#"{"test":["tests/issue.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown field"));
}

#[test]
fn test_issue_create_rejects_fix_in_json() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    // stdin JSON carrying a `fix` field must be rejected transparently,
    // not silently dropped.
    let json_input = r#"{"title":"x","severity":"P1","location":"src/a.rs:1","desc":"d","reproduce":"r","type":"test","files":{"modify":["src/a.rs"]},"fix":"already fixed"}"#;

    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json_input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(
        !output.status.success(),
        "create should fail when `fix` is provided"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("update") && stderr.contains("--fix"),
        "stderr should point to `dow issue update <id> --fix`, got: {}",
        stderr
    );
    // Must not mislead users toward the non-existent `close --fix`.
    assert!(
        !stderr.contains("close --fix"),
        "stderr must not suggest `close --fix` (close has no --fix flag), got: {}",
        stderr
    );
}

#[test]
fn test_issue_create_invalid_severity() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "test",
            "--severity",
            "CRITICAL",
            "--location",
            "a.rs:1",
            "--desc",
            "test desc",
            "--reproduce",
            "steps",
            "--type",
            "other",
            "--files",
            r#"{"modify":["a.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Invalid severity"), "stderr: {}", stderr);
}

#[test]
fn test_issue_create_missing_title() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--severity",
            "P1",
            "--files",
            r#"{"modify":["a.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--title is required"), "stderr: {}", stderr);
}

#[test]
fn test_issue_create_reports_all_missing_cli_fields() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create", "--title", "Incomplete issue"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    for expected in [
        "--severity",
        "--location",
        "--desc",
        "--reproduce",
        "--type",
        "--files",
    ] {
        assert!(
            stderr.contains(expected),
            "missing {} in: {}",
            expected,
            stderr
        );
    }
    assert!(stderr.contains("dow issue schema"));
}

#[test]
fn test_issue_create_json_reports_batch_errors_and_fix_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let json_input = r#"[
        {"title":"missing fields"},
        {"title":"invalid","severity":"P9","location":"b.rs:2","desc":"d","reproduce":"r","type":"bad","fix":"resolved","files":{"modify":[]}}
    ]"#;

    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(json_input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("[0].severity"), "stderr: {}", stderr);
    assert!(stderr.contains("[1].severity"), "stderr: {}", stderr);
    assert!(stderr.contains("[1].type"), "stderr: {}", stderr);
    assert!(stderr.contains("[1].fix"), "stderr: {}", stderr);
    assert!(stderr.contains("resolve the issue first"));
    assert!(stderr.contains("dow issue update"));
    assert!(stderr.contains("dow issue close"));
    assert_eq!(fs::read_dir(doc.join("issue")).unwrap().count(), 0);
}

#[test]
fn test_issue_update_and_close_explain_fix_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());
    let create = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "Needs fix",
            "--severity",
            "P1",
            "--location",
            "src/a.rs:1",
            "--desc",
            "description",
            "--reproduce",
            "reproduce",
            "--type",
            "other",
            "--files",
            r#"{"modify":["src/a.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(create.status.success());

    let close = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "close", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(!close.status.success());
    let stderr = String::from_utf8_lossy(&close.stderr);
    assert!(
        stderr.contains("Resolve the issue first"),
        "stderr: {}",
        stderr
    );
    assert!(stderr.contains("dow issue update ISSUE-I001 --fix"));
    assert!(stderr.contains("dow issue close ISSUE-I001"));

    let issue_file = fs::read_dir(doc.join("issue"))
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("issue_")
        })
        .unwrap();
    let original = fs::read_to_string(issue_file.path()).unwrap();
    let mut update = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "update", "ISSUE-I001"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    update
        .stdin
        .as_mut()
        .unwrap()
        .write_all(br#"{"severity":"P9","unexpected":true}"#)
        .unwrap();
    let update_output = update.wait_with_output().unwrap();
    assert!(!update_output.status.success());
    let update_stderr = String::from_utf8_lossy(&update_output.stderr);
    assert!(update_stderr.contains("unknown field"));
    assert!(update_stderr.contains("Invalid severity"));
    assert_eq!(fs::read_to_string(issue_file.path()).unwrap(), original);
}

#[test]
fn test_issue_create_auto_increments_id() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    // Pre-populate an existing issue
    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：existing issue\n  - type: other\n  - severity: P1\n  - location：a.rs:1\n  - description：test\n  - reproduce：\n  - fix：\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args([
            "issue",
            "create",
            "--title",
            "second issue",
            "--severity",
            "P2",
            "--location",
            "b.rs:5",
            "--desc",
            "another bug",
            "--reproduce",
            "steps here",
            "--type",
            "test",
            "--files",
            r#"{"modify":["b.rs"]}"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Find the new file
    let issue_dir = doc.join("issue");
    let files: Vec<_> = fs::read_dir(&issue_dir)
        .unwrap()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with("issue_")
        })
        .collect();
    assert_eq!(files.len(), 2);

    let content = fs::read_to_string(
        files
            .iter()
            .find(|entry| {
                fs::read_to_string(entry.path())
                    .map(|c| c.contains("ISSUE-I002"))
                    .unwrap_or(false)
            })
            .expect("new issue file")
            .path(),
    )
    .unwrap();
    assert!(
        content.contains("ISSUE-I002"),
        "should get ID 002, got: {}",
        content
    );
}

// ─── show tests ──────────────────────────────────────────────────────────────

#[test]
fn test_issue_show() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：parser crash\n  - type: test\n  - severity: P0\n  - location：src/parser.rs:42\n  - description：crashes on empty\n  - reproduce：run with empty file\n  - files_modify: [src/parser.rs]\n  - fix：\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "show", "ISSUE-I001", "-v"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["id"], "ISSUE-I001");
    assert_eq!(json["title"], "parser crash");
    assert_eq!(json["severity"], "P0");
    assert_eq!(json["location"], "src/parser.rs:42");
    assert_eq!(json["files"]["modify"][0], "src/parser.rs");
    assert_eq!(json["status"], "open");
}

#[test]
fn test_issue_show_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "show", "ISSUE-I999"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not found"), "stderr: {}", stderr);
}

#[test]
fn test_issue_show_closed() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：fixed bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：was broken\n  - reproduce：\n  - fix：patched\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "show", "ISSUE-I001", "--fields", "status,fix"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "closed");
    assert_eq!(json["fix"], "patched");
}

// ─── close tests ─────────────────────────────────────────────────────────────

#[test]
fn test_issue_close() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：bug to fix\n  - type: test\n  - severity: P0\n  - location：x.rs:1\n  - description：broken\n  - reproduce：\n  - fix：patched the null check\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "close", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "should be silent on success");

    // File is not renamed; state lives in the checkbox
    assert!(doc.join("issue/issue_2026-06-20.md").exists());

    // Content should have [x]
    let content = fs::read_to_string(doc.join("issue/issue_2026-06-20.md")).unwrap();
    assert!(content.contains("- [x]"));
    assert!(!content.contains("- [ ]"));
}

#[test]
fn test_issue_close_already_closed() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：already done\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：done\n  - reproduce：\n  - fix：fixed\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "close", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("already closed"), "stderr: {}", stderr);
}

#[test]
fn test_issue_close_multi_item_file_partial() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    // File with 2 issues, close only one
    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 2\n---\n\n- [ ] ISSUE-I001：first bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：bug1\n  - reproduce：\n  - fix：fixed null pointer\n- [ ] ISSUE-I002：second bug\n  - type: test\n  - severity: P2\n  - location：b.rs:2\n  - description：bug2\n  - reproduce：\n  - fix：\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "close", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    // File should NOT be renamed (still has open issues)
    assert!(doc.join("issue/issue_2026-06-20.md").exists());
    assert!(!doc.join("issue/issue_2026-06-21.md").exists());

    let content = fs::read_to_string(doc.join("issue/issue_2026-06-20.md")).unwrap();
    assert!(
        content.contains("- [x] ISSUE-I001"),
        "I001 should be checked"
    );
    assert!(
        content.contains("- [ ] ISSUE-I002"),
        "I002 should remain unchecked"
    );
}

// ─── reopen tests ────────────────────────────────────────────────────────────

#[test]
fn test_issue_reopen_preview() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：closed bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：was broken\n  - reproduce：\n  - fix：fixed it\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "reopen", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["id"], "ISSUE-I001");
    assert!(json["confirm_token"].as_str().unwrap().starts_with("IRO-"));
    assert!(json["command"].as_str().unwrap().contains("--confirm"));
}

#[test]
fn test_issue_reopen_with_confirm() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：closed bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：was broken\n  - reproduce：\n  - fix：fixed it\n",
    ).unwrap();

    // First get the token
    let preview_output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "reopen", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&preview_output.stdout).unwrap();
    let token = json["confirm_token"].as_str().unwrap();

    // Now reopen with confirm
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "reopen", "ISSUE-I001", "--confirm", token])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty(), "should be silent on success");

    // File keeps its name; only the checkbox changes
    assert!(doc.join("issue/issue_2026-06-21.md").exists());

    // Content should have [ ] again
    let content = fs::read_to_string(doc.join("issue/issue_2026-06-21.md")).unwrap();
    assert!(content.contains("- [ ]"));
    assert!(!content.contains("- [x]"));
}

#[test]
fn test_issue_reopen_wrong_token() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I001：closed bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：was broken\n  - reproduce：\n  - fix：fixed it\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "reopen", "ISSUE-I001", "--confirm", "IRO-000000"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Token mismatch") || stderr.contains("mismatch"),
        "stderr: {}",
        stderr
    );
}

#[test]
fn test_issue_reopen_not_closed() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：open bug\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：still open\n  - reproduce：\n  - fix：\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "reopen", "ISSUE-I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("not closed"), "stderr: {}", stderr);
}

// ─── schema tests ────────────────────────────────────────────────────────────

#[test]
fn test_issue_schema() {
    let dir = tempfile::tempdir().unwrap();
    // schema doesn't require .dev-doc, but we init git for doc_root resolution
    Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "schema"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["fields"].is_array());
    let fields = json["fields"].as_array().unwrap();
    assert!(fields.len() >= 5);

    // Check that severity field has valid_values
    let severity_field = fields.iter().find(|f| f["name"] == "severity").unwrap();
    assert!(severity_field["valid_values"].as_array().unwrap().len() == 3);

    let files = fields.iter().find(|f| f["name"] == "files").unwrap();
    assert_eq!(files["required"], true);
    assert_eq!(files["type"], "object");
    assert_eq!(
        files["at_least_one"],
        serde_json::json!(["create", "modify"])
    );
    assert!(files["properties"]["create"].is_object());
    assert!(files["properties"]["modify"].is_object());

    assert!(json.get("file_format").is_none());
    assert!(json["id_format"].as_str().unwrap().contains("ISSUE-I"));
}

// ─── list tests ──────────────────────────────────────────────────────────────

#[test]
fn test_issue_list_empty() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_env(dir.path());

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json.as_array().unwrap().is_empty());
}

#[test]
fn test_doctor_migrates_legacy_issue_source_to_type() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_other_2026-06-20_1.md"),
        "---\nsource: other\nnums: 1\n---\n\n- [ ] ISSUE-I001：legacy\n  - severity: P1\n  - location：a.rs:1\n  - description：d\n  - reproduce：r\n  - fix：\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["doctor", "--fix", "--global"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let migrated = doc.join("issue/issue_2026-06-20.md");
    assert!(migrated.exists(), "legacy file should be merged into the per-day file");
    assert!(!doc.join("issue/issue_other_2026-06-20_1.md").exists());

    let migrated_content = fs::read_to_string(&migrated).unwrap();
    assert!(
        !migrated_content.contains("source:"),
        "content: {}",
        migrated_content
    );
    assert!(
        migrated_content.contains("- [ ] ISSUE-I001：legacy\n  - type: other\n  - severity: P1"),
        "type should follow the title line, content: {}",
        migrated_content
    );

    let listed = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        listed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(json[0]["type"], "other");
}

#[test]
fn test_issue_list_shows_open_only() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：open bug\n  - type: test\n  - severity: P0\n  - location：a.rs:1\n  - description：test\n  - reproduce：\n  - fix：\n",
    ).unwrap();
    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I002：closed bug\n  - type: test\n  - severity: P1\n  - location：b.rs:1\n  - description：done\n  - reproduce：\n  - fix：fixed\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = json.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], "ISSUE-I001");
    assert_eq!(items[0]["title"], "open bug");
    assert_eq!(items[0]["severity"], "P0");
}

#[test]
fn test_issue_list_all() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：open bug\n  - type: test\n  - severity: P0\n  - location：a.rs:1\n  - description：test\n  - reproduce：\n  - fix：\n",
    ).unwrap();
    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I002：closed bug\n  - type: test\n  - severity: P1\n  - location：b.rs:1\n  - description：done\n  - reproduce：\n  - fix：fixed\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list", "--all"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = json.as_array().unwrap();
    assert_eq!(items.len(), 2, "should show both open and closed issues");
    assert_eq!(items[0]["id"], "ISSUE-I001");
    assert_eq!(items[1]["id"], "ISSUE-I002");
}

#[test]
fn test_issue_list_human_format() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：open bug\n  - type: test\n  - severity: P0\n  - location：a.rs:1\n  - description：test\n  - reproduce：\n  - fix：\n",
    ).unwrap();
    fs::write(
        doc.join("issue/issue_2026-06-21.md"),
        "---\nnums: 1\n---\n\n- [x] ISSUE-I002：closed bug\n  - type: test\n  - severity: P1\n  - location：b.rs:1\n  - description：done\n  - reproduce：\n  - fix：fixed\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list", "--all", "-H"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("[ ] ISSUE-I001: open bug [P0]"),
        "stdout: {}",
        stdout
    );
    assert!(
        stdout.contains("[x] ISSUE-I002: closed bug [P1]"),
        "stdout: {}",
        stdout
    );
}

#[test]
fn test_issue_list_human_format_omits_empty_title() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    fs::write(
        doc.join("issue/issue_2026-06-20.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：\n  - type: test\n  - severity: P0\n  - location：a.rs:1\n",
    ).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list", "-H"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("[ ] ISSUE-I001 [P0]"), "stdout: {}", stdout);

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "list"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let item = &json.as_array().unwrap()[0];
    assert!(item.get("title").is_none(), "item: {}", item);
}

// ─── Short ID Tests ─────────────────────────────────────────────────────────

#[test]
fn test_issue_show_accepts_short_id() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    let issue_dir = doc.join("issue");
    fs::write(
        issue_dir.join("issue_2026-07-22.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：Short ID bug\n  - type: test\n  - severity: P1\n  - location：src/lib.rs:10\n  - description：test short id\n  - reproduce：use I1\n",
    )
    .unwrap();

    // I001 (short with padding)
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "show", "I001"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "I001 failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["id"], "ISSUE-I001");

    // I1 (short without padding)
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "show", "I1"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "I1 failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["id"], "ISSUE-I001");
}

#[test]
fn test_issue_close_accepts_short_id() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(dir.path());

    let issue_dir = doc.join("issue");
    fs::write(
        issue_dir.join("issue_2026-07-22.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001：Close short\n  - type: test\n  - severity: P1\n  - location：a.rs:1\n  - description：close with short\n  - reproduce：use I1\n  - fix：patched\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "close", "I1"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "I1 close failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_doctor_warns_on_legacy_batch_and_source_files() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_env(&dir.path());

    // Old layout: per-batch filename carrying a source marker, plus a
    // frontmatter `source:` line. Bare doctor must surface both as
    // warnings with the migration hint.
    fs::write(
        doc.join("issue/issue_other_2026-06-20_1.md"),
        "---\nsource: other\nnums: 1\n---\n\n- [ ] ISSUE-I001：legacy\n  - severity: P1\n  - location：a.rs:1\n  - description：d\n  - reproduce：r\n  - fix：\n",
    )
    .unwrap();
    fs::write(
        doc.join("issue/issue_2026-06-21_2.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I002：plain batch\n  - type: test\n  - severity: P1\n  - location：a.rs:2\n  - description：d\n  - reproduce：r\n  - fix：\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["doctor"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    // The legacy filenames also fail date validation, so doctor exits 1;
    // the assertion target is the warning content, not the exit code.
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(
        stdout.contains("legacy per-batch filename"),
        "missing batch warning: {stdout}"
    );
    assert!(
        stdout.contains("legacy `source:` field"),
        "missing source warning: {stdout}"
    );
    assert!(
        stdout.contains("dow doctor --fix --global"),
        "missing fix hint: {stdout}"
    );
}

/// Drive one legacy issue through `doctor --fix --global` and return the
/// per-item `type:` line from the merged per-day file.
fn migrate_and_get_type(filename: &str, body: &str, dir: &tempfile::TempDir) -> String {
    let doc = dir.path().join(".dev-doc");
    // setup_env writes STATUS under the git default branch name; discover it.
    let branch = std::fs::read_dir(&doc)
        .unwrap()
        .flatten()
        .find(|entry| entry.path().join("STATUS.yaml").exists())
        .unwrap()
        .path();
    fs::write(branch.join("issue").join(filename), body).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["doctor", "--fix", "--global"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "migration failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let merged = fs::read_dir(branch.join("issue"))
        .unwrap()
        .flatten()
        .find(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with("issue_") && !name.contains('_') || name == "issue_2026-06-20.md"
        })
        .map(|entry| entry.path())
        .unwrap();
    let content = fs::read_to_string(merged).unwrap();
    content
        .lines()
        .find(|line| line.trim_start().starts_with("- type:"))
        .unwrap()
        .trim()
        .to_string()
}

#[test]
fn test_doctor_resolves_issue_type_from_filename_and_frontmatter() {
    let item = "ISSUE-I001：legacy\n  - severity: P1\n  - location：a.rs:1\n  - description：d\n  - reproduce：r\n  - fix：\n";

    // Both legal and equal -> that value.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_test_2026-06-20_1.md",
            &format!("---\nsource: test\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: test"
    );

    // Both legal but different -> frontmatter wins.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_test_2026-06-20_1.md",
            &format!("---\nsource: audit\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: audit"
    );

    // Filename marker illegal, frontmatter legal -> frontmatter.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_bogus_2026-06-20_1.md",
            &format!("---\nsource: audit\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: audit"
    );

    // Frontmatter illegal, filename marker legal -> filename marker.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_test_2026-06-20_1.md",
            &format!("---\nsource: bogus\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: test"
    );

    // Both illegal -> other.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_bogus_2026-06-20_1.md",
            &format!("---\nsource: bogus\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: other"
    );

    // No marker, no frontmatter source -> other.
    let dir = tempfile::tempdir().unwrap();
    setup_env(&dir.path());
    assert_eq!(
        migrate_and_get_type(
            "issue_2026-06-20_1.md",
            &format!("---\nnums: 1\n---\n\n- [ ] {item}"),
            &dir
        ),
        "- type: other"
    );
}
