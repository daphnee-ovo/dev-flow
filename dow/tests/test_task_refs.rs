//! Task source and requirement contracts through the public CLI.
mod common;

use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn project() -> (tempfile::TempDir, PathBuf) {
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tmp/test_target_project");
    fs::create_dir_all(&target).unwrap();
    let dir = tempfile::tempdir_in(target).unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let doc = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()));
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    fs::write(dir.path().join(".gitignore"), ".dev-doc/**/claim.lock\n").unwrap();
    (dir, doc)
}

fn run(dir: &Path, args: &[&str], input: Option<&Value>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(input) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    } else {
        drop(child.stdin.take());
    }
    child.wait_with_output().unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.stdout.is_empty() {
        Value::Null
    } else if output.stdout.starts_with(b"TASK-") {
        Value::String(String::from_utf8(output.stdout).unwrap().trim().to_owned())
    } else {
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

fn task(refs: Value) -> Value {
    json!({"title":"Verify task requirements", "type":"feat", "priority":"P1", "refs":refs,
        "files":{"modify":["src/a.rs"]}, "depends_on":[], "complexity":"S", "done_when":["requirements hold"]})
}

#[test]
fn refs_round_trip_json_cli_update_and_context() {
    let (dir, doc) = project();
    let refs = json!([
        "User requested this task",
        "Keep commas, quotes \"and\" punctuation: exact",
        "Preserve\nrequirements"
    ]);
    success(run(
        dir.path(),
        &["task", "create"],
        Some(&task(refs.clone())),
    ));
    assert_eq!(
        success(run(dir.path(), &["show", "T001", "-v"], None))["refs"],
        refs
    );
    let expected = json!([
        "User requested a revision",
        "Keep sources visible",
        "CLI preserves commas, quotes \"and\" punctuation"
    ]);
    success(run(
        dir.path(),
        &["task", "update", "T001", "--refs", &expected.to_string()],
        None,
    ));
    assert_eq!(
        success(run(dir.path(), &["show", "T001"], None))["refs"],
        expected
    );
    success(run(dir.path(), &["claim", "T001"], None));
    let context = success(run(dir.path(), &["hooks", "context"], None));
    assert!(
        context.to_string().contains("Keep sources visible"),
        "{context}"
    );
    let file = fs::read_dir(doc.join("task"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let stored = fs::read_to_string(file).unwrap();
    assert!(stored.contains(&format!("refs: {}", expected)));
}

#[test]
fn refs_schema_and_inputs_require_non_empty_string_entries() {
    let (dir, _) = project();
    let schema = success(run(dir.path(), &["task", "schema"], None));
    assert_eq!(schema["fields"]["refs"]["type"], "array");
    assert_eq!(schema["fields"]["refs"]["required"], true);
    assert_eq!(schema["fields"]["refs"]["minItems"], 1);
    for refs in [
        json!([]),
        json!([""]),
        json!([" "]),
        json!(["Request", " "]),
        json!([1]),
    ] {
        let output = run(dir.path(), &["task", "create"], Some(&task(refs.clone())));
        assert!(!output.status.success(), "accepted {refs}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("refs"));
    }
    let mut missing = task(json!(["User request"]));
    missing.as_object_mut().unwrap().remove("refs");
    assert!(!run(dir.path(), &["task", "create"], Some(&missing))
        .status
        .success());
    success(run(
        dir.path(),
        &["task", "create"],
        Some(&task(json!(["User request"]))),
    ));
    for value in [
        "[]",
        r#"[" "]"#,
        r#"["Request", ""]"#,
        r#"["Request",]"#,
        r#"["Request", 1]"#,
    ] {
        assert!(!run(
            dir.path(),
            &["task", "update", "T001", "--refs", value],
            None
        )
        .status
        .success());
        assert_eq!(
            success(run(dir.path(), &["show", "T001"], None))["refs"],
            json!(["User request"])
        );
    }
}

#[test]
fn spec_sources_match_complete_definitions_and_block_existing_gates() {
    for reference in [
        "SPEC-AC-001-extra",
        "SPEC-DESIGN-999",
        "SPEC-AC-0012",
        "SPEC-EXAMPLE-001",
        "SPEC-MENTION-001",
    ] {
        let (dir, doc) = project();
        fs::write(doc.join("SPEC.md"), "# SPEC\n## Goal\nTest\n## Acceptance\n- SPEC-AC-001: Valid\n## SPEC-DESIGN-001: Keep boundaries\nText mentions SPEC-MENTION-001.\n```\n- SPEC-EXAMPLE-001: Example only\n```\n## Test Plan\nRun tests\n").unwrap();
        success(run(
            dir.path(),
            &["task", "create"],
            Some(&task(json!([reference, "User requested this task"]))),
        ));
        let file = fs::read_dir(doc.join("task"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let pending = fs::read_to_string(&file).unwrap();
        for args in [
            vec!["claim", "T001"],
            vec!["iterate", "--topic", "refs", "--type", "feat"],
        ] {
            if args[0] == "iterate" {
                fs::write(&file, pending.replace("- [ ]", "- [x]")).unwrap();
            }
            let output = run(dir.path(), &args, None);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "accepted {reference}");
            assert!(
                error.contains(reference) && error.contains("does not exist in SPEC.md"),
                "{error}"
            );
        }
        fs::write(&file, pending).unwrap();
        success(run(
            dir.path(),
            &[
                "task",
                "update",
                "T001",
                "--refs",
                r#"["SPEC-AC-001", "SPEC-DESIGN-001", "User requested this task"]"#,
            ],
            None,
        ));
        success(run(dir.path(), &["claim", "T001"], None));
    }
}

#[test]
fn spec_sources_require_a_readable_spec() {
    let (dir, _) = project();
    success(run(
        dir.path(),
        &["task", "create"],
        Some(&task(json!(["SPEC-AC-001"]))),
    ));
    let output = run(dir.path(), &["claim", "T001"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("failed to read SPEC.md"));
}

#[test]
fn global_doctor_migrates_sources_in_all_branches_and_archive() {
    let (dir, doc) = project();
    let other = doc.parent().unwrap().join("other");
    fs::create_dir_all(other.join("task")).unwrap();
    fs::create_dir_all(other.join("issue")).unwrap();
    fs::copy(doc.join("STATUS.yaml"), other.join("STATUS.yaml")).unwrap();
    fs::write(other.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    for root in [&doc, &other] {
        fs::write(root.join("task/task_2026-12-04.md"), "---\ntitle: TASK\nnums: 1\n---\n\n- [ ] TASK-T001: Source migration\n  - priority: P1\n  - refs: User requested commas, preserved as prose\n  - done_when:\n      - sources preserved\n").unwrap();
    }
    success(run(dir.path(), &["archive", "stats"], None));
    let db = rusqlite::Connection::open(doc.parent().unwrap().join("archive.db")).unwrap();
    db.execute_batch("INSERT INTO tasks (id, version, source_file, task_id, title, refs) VALUES (1, '0.1.0', 'task_2026-12-04.md', 'TASK-T001', 'Archived task', 'User requested archived work');").unwrap();
    success(run(dir.path(), &["doctor", "--fix", "--global"], None));
    for root in [&doc, &other] {
        let content = fs::read_to_string(root.join("task/task_2026-12-04.md")).unwrap();
        assert!(content.contains("refs: [\"User requested commas, preserved as prose\"]"));
    }
    let refs: String = db
        .query_row("SELECT refs FROM tasks WHERE id = 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&refs).unwrap(),
        json!(["User requested archived work"])
    );
}

#[test]
fn doctor_reports_missing_sources_without_inventing_a_basis() {
    let (dir, doc) = project();
    let file = doc.join("task/task_2026-12-04.md");
    let original = "---\ntitle: TASK\nnums: 1\n---\n\n- [ ] TASK-T001: Missing source\n  - priority: P1\n  - refs:\n  - done_when:\n      - documented\n";
    fs::write(&file, original).unwrap();
    let output = run(dir.path(), &["doctor", "--fix", "--global"], None);
    assert!(!output.status.success());
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output["pass"], false);
    assert!(output["errors"].to_string().contains("refs"));
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    success(run(
        dir.path(),
        &["task", "update", "T001", "--refs", r#"["user-request"]"#],
        None,
    ));
    assert_eq!(
        success(run(dir.path(), &["show", "T001"], None))["refs"],
        json!(["user-request"])
    );
}

#[test]
fn archive_source_migration_defaults_missing_refs_for_done_rows() {
    let (dir, doc) = project();
    success(run(dir.path(), &["archive", "stats"], None));
    let db = rusqlite::Connection::open(doc.parent().unwrap().join("archive.db")).unwrap();
    db.execute_batch("INSERT INTO tasks (id, version, source_file, task_id, title, refs) VALUES (1, '0.1.0', 'task_2026-12-04.md', 'TASK-T001', 'Known source', 'User requested archived work'), (2, '0.1.0', 'task_2026-12-04.md', 'TASK-T002', 'Missing source', NULL);").unwrap();
    success(run(dir.path(), &["doctor", "--fix", "--global"], None));
    let source: String = db
        .query_row("SELECT refs FROM tasks WHERE id = 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&source).unwrap(),
        json!(["User requested archived work"])
    );
    // Archived tasks are done by definition: a missing refs column no longer
    // blocks the migration, it gets the documented default.
    let defaulted: String = db
        .query_row("SELECT refs FROM tasks WHERE id = 2", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&defaulted).unwrap(),
        json!(["user-request"])
    );
}

#[test]
fn migration_splits_semicolon_separated_refs() {
    let (dir, doc) = project();
    fs::write(
        doc.join("task/task_2026-12-04.md"),
        "---\ntitle: TASK\nnums: 1\n---\n\n- [ ] TASK-T001: Split sources\n  - priority: P1\n  - refs: SPEC-AC-001; user-request\n  - done_when:\n      - split\n",
    )
    .unwrap();
    fs::write(doc.join("SPEC.md"), "# SPEC\n## Goal\nTest\n## Acceptance\n- SPEC-AC-001: Valid\n## Test Plan\nRun tests\n").unwrap();
    success(run(dir.path(), &["doctor", "--fix", "--global"], None));
    let migrated = fs::read_to_string(doc.join("task/task_2026-12-04.md")).unwrap();
    assert!(
        migrated.contains("refs: [\"SPEC-AC-001\",\"user-request\"]"),
        "{migrated}"
    );
}

#[test]
fn migration_defaults_missing_refs_only_for_done_tasks() {
    let (dir, doc) = project();
    let file = doc.join("task/task_2026-12-04.md");
    fs::write(
        &file,
        "---\ntitle: TASK\nnums: 2\n---\n\n- [x] TASK-T001: Done without source\n  - priority: P1\n  - done_when:\n      - shipped\n\n- [ ] TASK-T002: Open without source\n  - priority: P1\n  - done_when:\n      - pending\n",
    )
    .unwrap();
    let output = run(dir.path(), &["doctor", "--fix", "--global"], None);
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("dow task update"),
        "{stdout}"
    );
    let after = fs::read_to_string(&file).unwrap();
    // The open task blocks the migration: the file stays untouched, so the
    // done task keeps no invented refs either.
    assert!(
        !after.contains("[\"user-request\"]"),
        "{after}"
    );

    // Supplying the open task's refs unblocks the whole-file migration and
    // the done task gets the default.
    success(run(
        dir.path(),
        &["task", "update", "T002", "--refs", r#"["user-request"]"#],
        None,
    ));
    success(run(dir.path(), &["doctor", "--fix", "--global"], None));
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.contains("TASK-T001"), "{after}");
    assert!(
        after.contains("[\"user-request\"]"),
        "{after}"
    );
}
