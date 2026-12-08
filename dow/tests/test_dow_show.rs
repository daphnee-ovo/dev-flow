mod common;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn isolated_test_project() -> tempfile::TempDir {
    let target_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tmp/test_target_project");
    fs::create_dir_all(&target_root).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("show-order-")
        .tempdir_in(target_root)
        .unwrap();

    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");

    let doc_root = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()));
    fs::write(
        doc_root.join("task/task_2026-10-17_1.md"),
        "---\ntitle: Task - show ordering\nnums: 1\n---\n\n- [ ] TASK-T001: Task item\n  - type: feat\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [src/a.rs]\n  - test:\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - visible\n",
    )
    .unwrap();
    fs::write(
        doc_root.join("issue/issue_2026-10-17_1.md"),
        "---\nnums: 1\n---\n\n- [ ] ISSUE-I001: Issue item\n  - type: test\n  - severity: P1\n  - location: src/main.rs:1\n  - description: Issue description\n  - reproduce: Reproduce steps\n  - files_modify: [src/a.rs]\n  - fix:\n",
    )
    .unwrap();

    dir
}

fn run_dow(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn assert_id_title_are_first_two(output: &str, id: &str) {
    let id_token = format!("\"id\": \"{}\"", id);
    let lines: Vec<&str> = output.lines().collect();
    let id_line = lines
        .iter()
        .position(|line| line.contains(&id_token))
        .unwrap();
    let id_indent = lines[id_line].len() - lines[id_line].trim_start().len();
    let object_line = (0..id_line)
        .rev()
        .find(|index| {
            let line = lines[*index];
            line.trim() == "{" && line.len() - line.trim_start().len() + 2 == id_indent
        })
        .unwrap();
    let keys_before_id: Vec<&str> = lines[object_line + 1..id_line]
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect();
    assert!(
        keys_before_id.is_empty(),
        "id must be the first object field; preceding fields: {:?}",
        keys_before_id
    );

    let next_line = lines[id_line + 1].trim_start();
    assert!(
        next_line.starts_with("\"title\":"),
        "title must be the second object field, got: {}",
        next_line
    );
}

#[test]
fn show_serializes_id_and_title_first_by_default_and_with_fields() {
    let dir = isolated_test_project();

    for args in [
        vec!["show", "T001", "I001"],
        vec!["show", "T001", "I001", "--fields", "files,done_when"],
    ] {
        let output = run_dow(dir.path(), &args);
        assert!(
            output.status.success(),
            "dow {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_id_title_are_first_two(&stdout, "TASK-T001");
        assert_id_title_are_first_two(&stdout, "ISSUE-I001");
    }
}

fn top_level_key_order(output: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for line in output.lines() {
        let indent = line.len() - line.trim_start().len();
        if indent != 2 {
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix('"') {
            if let Some((key, _)) = rest.split_once('"') {
                keys.push(key.to_string());
            }
        }
    }
    keys
}

#[test]
fn show_task_json_fields_follow_the_fixed_order() {
    let dir = isolated_test_project();
    let all_fields = vec![
        "id",
        "title",
        "status",
        "type",
        "priority",
        "complexity",
        "depends_on",
        "done_when",
        "refs",
        "parallel",
        "files",
        "test",
    ];

    for (args, expected) in [
        (
            vec!["show", "T001"],
            vec![
                "id",
                "title",
                "status",
                "type",
                "priority",
                "complexity",
                "depends_on",
                "done_when",
                "refs",
                "parallel",
            ],
        ),
        (
            vec!["show", "T001", "--fields", "files,done_when"],
            vec!["id", "title", "done_when", "files"],
        ),
        (vec!["show", "T001", "-v"], all_fields),
    ] {
        let output = run_dow(dir.path(), &args);
        assert!(
            output.status.success(),
            "dow {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(
            top_level_key_order(&stdout),
            expected,
            "unexpected field order for dow {:?}",
            args
        );
    }
}

#[test]
fn human_show_task_fields_follow_the_fixed_order() {
    let dir = isolated_test_project();
    let output = run_dow(dir.path(), &["show", "T001", "-H"]);
    assert!(
        output.status.success(),
        "dow show T001 -H failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let keys: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("    "))
        .filter_map(|line| line.trim().split_once(':').map(|(key, _)| key))
        .collect();
    assert_eq!(
        keys,
        vec![
            "status",
            "type",
            "priority",
            "complexity",
            "depends_on",
            "done_when",
            "refs",
            "parallel",
        ]
    );
}

#[test]
fn show_compacts_paths_only_at_symbol_boundaries() {
    let dir = isolated_test_project();
    let doc_root = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()));
    let task_file = doc_root.join("task/task_2026-10-17_1.md");
    let cases: Vec<(Vec<&str>, Vec<&str>)> = vec![
        (vec!["a/test_a.rs", "a/test_b.rs"], vec!["a/test_{a,b}.rs"]),
        (
            vec!["core/a.rs", "command/b.rs"],
            vec!["core/a.rs", "command/b.rs"],
        ),
        (vec!["core/x", "score/x"], vec!["core/x", "score/x"]),
        (vec!["src/a.rs", "src/ab.rs"], vec!["src/{a,ab}.rs"]),
        (vec!["src/a", "src/a/b"], vec!["src/{a,a/b}"]),
        (vec!["src/axe.rs", "src/box.rs"], vec!["src/{axe,box}.rs"]),
        (
            vec!["src/foo_test", "src/bar_test"],
            vec!["src/{foo,bar}_test"],
        ),
        (vec!["src/fooA", "src/barA"], vec!["src/{fooA,barA}"]),
        (
            vec!["src/test-a.rs", "src/test-b.rs"],
            vec!["src/test-{a,b}.rs"],
        ),
        (vec!["src/", "src/a"], vec!["src/", "src/a"]),
    ];

    for (paths, expected) in cases {
        let inline_paths = paths.join(", ");
        let test_paths = paths
            .iter()
            .map(|path| format!("      - {path}\n"))
            .collect::<String>();
        let task = format!(
            "---\ntitle: Task - brace compaction\nnums: 1\n---\n\n- [ ] TASK-T001: Compaction case\n  - type: feat\n  - priority: P1\n  - refs: [\"User request\"]\n  - files:\n      create: []\n      modify: [{inline_paths}]\n  - test:\n{test_paths}  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - shown correctly\n"
        );
        fs::write(&task_file, task).unwrap();

        let output = run_dow(dir.path(), &["show", "T001", "-v"]);
        assert!(
            output.status.success(),
            "dow show failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let shown: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            shown["files"]["modify"],
            json!(expected),
            "paths: {paths:?}"
        );
        assert_eq!(shown["test"], json!(expected), "test paths: {paths:?}");
    }
}
