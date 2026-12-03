mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::default_branch;

fn setup_project(dir: &Path) -> std::path::PathBuf {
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
        "name: fixture\nphase: DEV\nmode: fast\nupdated: 2026-07-12 10:00\nstarted: 2026-07-12 10:00\n",
    )
    .unwrap();
    fs::write(doc.join("CHANGELOG.md"), "# Changelog\n").unwrap();

    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        "pub fn answer() -> u8 { 42 }\n#[cfg(test)] mod tests { use crate::answer; #[test] fn answer_is_ok() { assert_eq!(answer(), 42); } }\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("tests")).unwrap();
    fs::write(
        dir.join("tests/integration_test.rs"),
        "#[test] fn integration_is_ok() { assert_eq!(2 + 2, 4); }\n",
    )
    .unwrap();
    fs::write(dir.join("tests/test_shell.sh"), "#!/bin/bash\nexit 0\n").unwrap();
    fs::write(dir.join("tests/test_all.sh"), "#!/bin/bash\nexit 1\n").unwrap();

    fs::write(
        dir.join("go.mod"),
        "module example.com/fixture\n\ngo 1.22\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("pkg")).unwrap();
    fs::write(
        dir.join("pkg/pkg.go"),
        "package pkg\n\nfunc Answer() int { return 42 }\n",
    )
    .unwrap();
    fs::write(
        dir.join("pkg/pkg_test.go"),
        "package pkg\n\nimport \"testing\"\n\nfunc TestAnswer(t *testing.T) { if Answer() != 42 { t.Fatal(\"bad answer\") } }\n",
    )
    .unwrap();

    doc
}

fn run_dow(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .env("GOCACHE", dir.join("go-cache"))
        .current_dir(dir)
        .output()
        .unwrap()
}

#[cfg(unix)]
fn install_command_probe(bin_dir: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(bin_dir).unwrap();
    let path = bin_dir.join(name);
    fs::write(
        &path,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$DOW_TEST_COMMAND_CAPTURE\"\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

#[cfg(unix)]
fn run_dow_with_command_probes(
    dir: &Path,
    args: &[&str],
    bin_dir: &Path,
    capture_path: &Path,
) -> std::process::Output {
    let mut search_paths = vec![bin_dir.to_path_buf()];
    search_paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(search_paths).unwrap();

    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .env("GOCACHE", dir.join("go-cache"))
        .env("PATH", path)
        .env("DOW_TEST_COMMAND_CAPTURE", capture_path)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn setup_package_task(dir: &Path, doc: &Path, package_json: &str, files: &[(&str, &str)]) {
    let package_dir = dir.join("desktop/tests");
    fs::create_dir_all(&package_dir).unwrap();
    fs::write(package_dir.join("package.json"), package_json).unwrap();

    let mut task_files = Vec::new();
    for (name, contents) in files {
        fs::write(package_dir.join(name), contents).unwrap();
        task_files.push(format!("desktop/tests/{}", name));
    }
    let task_file_list = task_files
        .iter()
        .map(|file| format!("      - {}\n", file))
        .collect::<String>();
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        format!(
            "---\ntitle: TASK - package adapters\nnums: 1\n---\n\n- [ ] TASK-T001: package test adapter\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n{task_file_list}  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - package adapter works\n"
        ),
    )
    .unwrap();
}

#[test]
fn test_full_adapters_run_native_commands_and_skip_aggregator() {
    let dir = tempfile::tempdir().unwrap();
    let _doc = setup_project(dir.path());

    let output = run_dow(dir.path(), &["test"]);

    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PASS");
    assert_eq!(json["total"], 3);
    assert_eq!(json["passed"], 3);
}

#[test]
fn test_task_rust_integration_adapter() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 4\n---\n\n- [ ] TASK-T001: rust integration\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - tests/integration_test.rs\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - integration works\n",
    )
    .unwrap();

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_task_go_and_shell_adapters() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 4\n---\n\n- [ ] TASK-T001: go package\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - pkg/pkg_test.go\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - go works\n- [ ] TASK-T002: shell test\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - tests/test_shell.sh\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - shell works\n",
    )
    .unwrap();

    for id in ["TASK-T001", "TASK-T002"] {
        let output = run_dow(dir.path(), &["test", id]);
        assert!(
            output.status.success(),
            "{} stderr: {}\nstdout: {}",
            id,
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn test_unsupported_task_file_is_precondition_failure() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    fs::write(
        doc.join("task/task_2026-07-12_1.md"),
        "---\ntitle: TASK - batch\nnums: 1\n---\n\n- [ ] TASK-T001: unsupported\n  - type: test\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: []\n  - test:\n      - tests/unknown.txt\n  - depends_on: []\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - unsupported is reported\n",
    )
    .unwrap();
    fs::write(dir.path().join("tests/unknown.txt"), "not a test\n").unwrap();

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert_eq!(output.status.code(), Some(2));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PRECONDITION_FAILED");
    assert!(fs::read_dir(doc.join("issue")).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn test_task_tsx_dependency_runs_ts_and_js_tests_with_tsx_test_runner() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    setup_package_task(
        dir.path(),
        &doc,
        r#"{"packageManager":"npm@10.0.0","devDependencies":{"tsx":"4.20.6"}}"#,
        &[
            (
                "code-highlighter.test.ts",
                "import '../renderer/highlighted-code.tsx';\n",
            ),
            (
                "message-states.test.js",
                "import '../renderer/message-view.tsx';\n",
            ),
            ("highlighted-code.test.tsx", "import React from 'react';\n"),
        ],
    );

    let bin_dir = dir.path().join("probe-bin");
    let capture_path = dir.path().join("runner-commands.txt");
    install_command_probe(&bin_dir, "npm");
    let output =
        run_dow_with_command_probes(dir.path(), &["test", "TASK-T001"], &bin_dir, &capture_path);

    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let commands = fs::read_to_string(capture_path).unwrap();
    assert_eq!(
        commands.lines().collect::<Vec<_>>(),
        [
            "exec -- tsx --test code-highlighter.test.ts",
            "exec -- tsx --test message-states.test.js",
            "exec -- tsx --test highlighted-code.test.tsx",
        ]
    );
}

#[cfg(unix)]
#[test]
fn test_task_plain_javascript_without_package_runner_uses_node() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    setup_package_task(
        dir.path(),
        &doc,
        r#"{"name":"fixture-tests","type":"module"}"#,
        &[(
            "plain.test.js",
            "import test from 'node:test';\ntest('plain', () => {});\n",
        )],
    );

    let bin_dir = dir.path().join("probe-bin");
    let capture_path = dir.path().join("runner-commands.txt");
    install_command_probe(&bin_dir, "node");
    let output =
        run_dow_with_command_probes(dir.path(), &["test", "TASK-T001"], &bin_dir, &capture_path);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(capture_path).unwrap().trim(),
        "--test plain.test.js"
    );
}

#[test]
fn test_task_typescript_without_package_runner_is_precondition_failure() {
    let dir = tempfile::tempdir().unwrap();
    let doc = setup_project(dir.path());
    setup_package_task(
        dir.path(),
        &doc,
        r#"{"name":"fixture-tests","type":"module"}"#,
        &[("plain.test.ts", "test('plain', () => {});\n")],
    );

    let output = run_dow(dir.path(), &["test", "TASK-T001"]);
    assert_eq!(output.status.code(), Some(2));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["outcome"], "PRECONDITION_FAILED");
    assert!(json["failures"][0]["stderr"]
        .as_str()
        .unwrap()
        .contains("No built-in JavaScript/TypeScript runner"));
}
