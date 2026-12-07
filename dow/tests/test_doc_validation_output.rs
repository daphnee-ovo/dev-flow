// tests/test_doc_validation_output.rs — every command that validates .dev-doc
// returns the same failure text, exit code, and repair hint.

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Build a project whose single issue entry violates the contract.
fn broken_project(dir: &Path) {
    common::git_init_with_commit(dir);
    common::setup_dev_doc(dir, "TASK", "fast");

    let branch = common::default_branch(dir);
    let task_dir = dir.join(".dev-doc").join(&branch).join("task");
    let issue_dir = dir.join(".dev-doc").join(&branch).join("issue");
    fs::write(
        task_dir.join("task_2026-05-26.md"),
        "---\ntitle: TASK - clean\nnums: 1\n---\n\n- [x] TASK-T001: clean task\n  - type: feat\n  - priority: P1\n  - refs: [\"User requested the test task\"]\n  - done_when:\n      - work is finished\n",
    )
    .unwrap();
    fs::write(
        issue_dir.join("issue_2026-05-26.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001: broken issue\n  - type: test\n  - severity: P9\n  - location: src/main.rs:1\n  - description: bad severity\n  - reproduce: run test\n",
    )
    .unwrap();
    fs::write(dir.join(".gitignore"), ".dev-doc/**/claim.lock\n").unwrap();
}

fn run_dow(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

/// Commands that require full-document validation must produce the shared
/// message verbatim. `claim` is intentionally excluded because it validates
/// only the requested target and reports unrelated document errors separately.
#[test]
fn full_validation_failure_is_identical_across_commands() {
    let dir = tempfile::tempdir().unwrap();
    broken_project(dir.path());

    let outputs = [
        run_dow(dir.path(), &["issue", "list"]),
        run_dow(dir.path(), &["status", "set", "--phase", "DEV"]),
        run_dow(
            dir.path(),
            &["iterate", "--topic", "probe", "--type", "fix"],
        ),
    ];

    for output in &outputs {
        assert!(!output.status.success(), "command must fail");
        let stderr = stderr_of(output);
        assert!(
            stderr.starts_with("[dev-flow] Document validation failed"),
            "unexpected failure text: {}",
            stderr
        );
        assert!(
            stderr.contains("Hint: run `dow doctor --fix`"),
            "missing repair hint: {}",
            stderr
        );
        assert!(
            !stderr.contains("Cannot enter DEV") && !stderr.contains("pre-check failed"),
            "command-specific prefix leaked: {}",
            stderr
        );
    }

    let expected = stderr_of(&outputs[0]);
    for output in &outputs[1..] {
        assert_eq!(
            stderr_of(output),
            expected,
            "output differs between commands"
        );
    }
}

/// A clean project must let the validating commands through.
#[test]
fn validation_passes_for_well_formed_documents() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "TASK", "fast");

    let branch = common::default_branch(dir.path());
    let task_dir = dir.path().join(".dev-doc").join(&branch).join("task");
    fs::write(
        task_dir.join("task_2026-05-26.md"),
        "---\ntitle: TASK - clean\nnums: 1\n---\n\n- [ ] TASK-T001: clean task\n  - type: feat\n  - priority: P1\n  - refs: [\"User requested the test task\"]\n  - done_when:\n      - work is finished\n",
    )
    .unwrap();
    fs::write(dir.path().join(".gitignore"), ".dev-doc/**/claim.lock\n").unwrap();

    let claim = run_dow(dir.path(), &["claim", "T001"]);
    assert!(
        claim.status.success(),
        "claim rejected a valid document: {}",
        stderr_of(&claim)
    );

    let issue_list = run_dow(dir.path(), &["issue", "list"]);
    assert!(issue_list.status.success(), "{}", stderr_of(&issue_list));
}

#[test]
fn doctor_reports_an_unclosed_frontmatter_block_as_invalid() {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let branch = common::default_branch(dir.path());
    fs::write(
        dir.path()
            .join(".dev-doc")
            .join(branch)
            .join("issue/issue_2026-01-01.md"),
        "---\nnums: 1\nthis never closes\n- [ ] ISSUE-I001: broken\n",
    )
    .unwrap();

    let output = run_dow(dir.path(), &["doctor"]);
    assert!(!output.status.success());
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("frontmatter"), "report: {report}");
    assert!(report.contains("issue_2026-01-01.md"), "report: {report}");
    assert!(
        !report.contains("missing required field"),
        "an unclosed frontmatter block must not be misreported: {report}"
    );
}
