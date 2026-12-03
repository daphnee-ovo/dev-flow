// tests/
// └── test_dow_task_tree.rs -- black-box tests for `dow task tree`

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::default_branch;

fn setup_env(dir: &Path) -> PathBuf {
    common::git_init_with_commit(dir);
    common::setup_dev_doc(dir, "DEV", "fast");
    dir.join(".dev-doc").join(default_branch(dir)).join("task")
}

/// Render one task entry in the on-disk batch format. `status` is `" "` for
/// pending or `"x"` for done.
fn task_entry(status: &str, id: &str, title: &str, depends_on: &[&str]) -> String {
    format!(
        "- [{status}] {id}: {title}\n  - type: feat\n  - priority: P1\n  - refs: test\n  - files:\n      create: []\n      modify: [\"src/x.rs\"]\n  - test:\n  - depends_on: [{}]\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
        depends_on.join(", ")
    )
}

fn write_batch(task_dir: &Path, body: &str) {
    let nums = body.lines().filter(|line| line.starts_with("- [")).count();
    let content = format!(
        "---\ntitle: TASK - tree fixture\nnums: {nums}\n---\n\n{body}"
    );
    fs::write(task_dir.join("task_2026-12-03_1.md"), content).unwrap();
}

fn run_tree(dir: &Path, id: &str, extra: &[&str]) -> Output {
    let mut args = vec!["task", "tree", id];
    args.extend_from_slice(extra);
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(&args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn assert_stdout_lines(output: &Output, expected: &[&str]) {
    assert!(
        output.status.success(),
        "expected success, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let actual: Vec<&str> = stdout.lines().collect();
    assert_eq!(actual.as_slice(), expected, "stdout:\n{stdout}");
}

// Prevents a regression where child connectors or the vertical continuation
// column under a non-last parent are rendered incorrectly.
#[test]
fn tree_default_renders_two_levels_with_connectors() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(" ", "TASK-T003", "Root task", &["TASK-T001", "TASK-T002"]),
        task_entry(" ", "TASK-T001", "First prerequisite", &["TASK-T000"]),
        task_entry(" ", "TASK-T002", "Second prerequisite", &[]),
        task_entry(" ", "TASK-T000", "Base prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T003", &[]);
    assert_stdout_lines(
        &output,
        &[
            "[ ] TASK-T003",
            "├── [ ] TASK-T001",
            "│   └── [ ] TASK-T000",
            "└── [ ] TASK-T002",
        ],
    );
}

// Prevents a regression where -v is ignored or titles are truncated at the ID.
#[test]
fn tree_verbose_appends_titles_without_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(
            " ",
            "TASK-T003",
            "Root task with a deliberately long descriptive title",
            &["TASK-T001", "TASK-T002"],
        ),
        task_entry(
            " ",
            "TASK-T001",
            "First prerequisite with its own descriptive title",
            &["TASK-T000"],
        ),
        task_entry(" ", "TASK-T002", "Second prerequisite", &[]),
        task_entry(" ", "TASK-T000", "Base prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T003", &["-v"]);
    assert_stdout_lines(
        &output,
        &[
            "[ ] TASK-T003: Root task with a deliberately long descriptive title",
            "├── [ ] TASK-T001: First prerequisite with its own descriptive title",
            "│   └── [ ] TASK-T000: Base prerequisite",
            "└── [ ] TASK-T002: Second prerequisite",
        ],
    );
}

// Prevents a regression where a completed prerequisite is only hidden while its
// subtree leaks through, or where markers are printed despite --exclude-done.
#[test]
fn tree_exclude_done_drops_branch_and_markers() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(" ", "TASK-T003", "Root task", &["TASK-T001", "TASK-T002"]),
        task_entry("x", "TASK-T001", "Completed prerequisite", &["TASK-T000"]),
        task_entry("x", "TASK-T000", "Completed base prerequisite", &[]),
        task_entry(" ", "TASK-T002", "Pending prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T003", &["--exclude-done"]);
    assert_stdout_lines(&output, &["TASK-T003", "└── TASK-T002"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("[ ]") && !stdout.contains("[x]"),
        "--exclude-done must omit completion markers, got:\n{stdout}"
    );
}

// Prevents a regression where -d 1 expands grandchildren instead of stopping at
// the direct prerequisites.
#[test]
fn tree_depth_one_shows_only_direct_prerequisites() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(" ", "TASK-T003", "Root task", &["TASK-T001", "TASK-T002"]),
        task_entry(" ", "TASK-T001", "First prerequisite", &["TASK-T000"]),
        task_entry(" ", "TASK-T002", "Second prerequisite", &[]),
        task_entry(" ", "TASK-T000", "Base prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T003", &["-d", "1"]);
    assert_stdout_lines(
        &output,
        &[
            "[ ] TASK-T003",
            "├── [ ] TASK-T001",
            "└── [ ] TASK-T002",
        ],
    );
}

// Prevents a regression where a repeated task is expanded twice in a diamond
// graph instead of being annotated with the upward marker.
#[test]
fn tree_diamond_marks_second_occurrence_and_stops_expanding() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(" ", "TASK-T004", "Root task", &["TASK-T002", "TASK-T003"]),
        task_entry(" ", "TASK-T002", "Left branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T003", "Right branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T001", "Shared prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T004", &[]);
    assert_stdout_lines(
        &output,
        &[
            "[ ] TASK-T004",
            "├── [ ] TASK-T002",
            "│   └── [ ] TASK-T001",
            "└── [ ] TASK-T003",
            "    └── [ ] TASK-T001 ↑",
        ],
    );
}

// Prevents a regression where a cyclic depends_on graph recurses forever
// instead of printing the cycle marker and terminating.
#[test]
fn tree_cycle_marks_repeat_and_terminates() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = [
        task_entry(" ", "TASK-T005", "Cycle root", &["TASK-T006"]),
        task_entry(" ", "TASK-T006", "Cycle member", &["TASK-T005"]),
    ]
    .concat();
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T005", &[]);
    assert_stdout_lines(
        &output,
        &[
            "[ ] TASK-T005",
            "└── [ ] TASK-T006",
            "    └── [ ] TASK-T005 ⟲",
        ],
    );
}

// Prevents a regression where an unresolved depends_on ID is silently dropped
// instead of being reported as missing.
#[test]
fn tree_missing_dependency_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    let body = task_entry(" ", "TASK-T007", "Root task", &["TASK-T999"]);
    write_batch(&task_dir, &body);

    let output = run_tree(dir.path(), "TASK-T007", &[]);
    assert_stdout_lines(
        &output,
        &["[ ] TASK-T007", "└── TASK-T999 (missing)"],
    );
}

// Prevents a regression where a nonexistent root is treated as an empty tree
// and exits successfully.
#[test]
fn tree_nonexistent_root_exits_nonzero_with_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let task_dir = setup_env(dir.path());
    write_batch(
        &task_dir,
        &task_entry(" ", "TASK-T001", "Existing task", &[]),
    );

    let output = run_tree(dir.path(), "TASK-T999", &[]);
    assert!(
        !output.status.success(),
        "nonexistent root must fail, stdout:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not found"),
        "expected a not-found diagnostic on stderr, got:\n{stderr}"
    );
    assert!(
        stderr.contains("TASK-T999"),
        "diagnostic must name the missing task, got:\n{stderr}"
    );
}

// Prevents a regression where --help fails to disclose that this command is a
// plain-text exception to the global JSON convention.
#[test]
fn tree_help_documents_plain_text_output() {
    let dir = tempfile::tempdir().unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["task", "tree", "--help"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "expected --help to succeed, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let help = String::from_utf8_lossy(&output.stdout).to_lowercase();
    assert!(
        help.contains("plain text"),
        "--help must state that output is plain text, got:\n{help}"
    );
    assert!(
        help.contains("json"),
        "--help must mention JSON (to say it is unsupported), got:\n{help}"
    );
}
