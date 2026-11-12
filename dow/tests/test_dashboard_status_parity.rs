mod common;

use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Project {
    _dir: tempfile::TempDir,
    server: Child,
    status: PathBuf,
    client: Client,
    url: String,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

impl Project {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("tmp/test_target_project");
        fs::create_dir_all(&root).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("status-parity-")
            .tempdir_in(root)
            .unwrap();
        assert!(Command::new("git")
            .arg("init")
            .current_dir(dir.path())
            .output()
            .unwrap()
            .status
            .success());
        common::setup_dev_doc(dir.path(), "SPEC", "quick");
        let status = dir
            .path()
            .join(".dev-doc")
            .join(common::default_branch(dir.path()))
            .join("STATUS.yaml");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut server = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["dashboard", "--no-open", "--port", &port.to_string()])
            .current_dir(dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let url = format!("http://127.0.0.1:{port}/api/v1/status");
        let mut ready = false;
        for _ in 0..100 {
            if client.get(&url).send().is_ok() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !ready {
            let _ = server.kill();
            let output = server.wait_with_output().unwrap();
            panic!("dashboard did not start: {}", String::from_utf8_lossy(&output.stderr));
        }
        Self {
            _dir: dir,
            server,
            status,
            client,
            url,
        }
    }

    fn compare(&self, initial: &str, args: &[&str], body: Value, success: bool) {
        fs::write(&self.status, initial).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["status", "set"])
            .args(args)
            .current_dir(self._dir.path())
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            success,
            "CLI: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let cli = fs::read_to_string(&self.status).unwrap();
        fs::write(&self.status, initial).unwrap();
        let response = self.client.patch(&self.url).json(&body).send().unwrap();
        assert_eq!(
            response.status().is_success(),
            success,
            "API: {}",
            response.text().unwrap()
        );
        let api = fs::read_to_string(&self.status).unwrap();
        assert_eq!(cli, api);
        if !success {
            assert_eq!(api, initial);
        }
    }
}

#[test]
fn status_updates_validate_all_fields_and_match_across_entries() {
    let project = Project::new();
    let initial =
        "name: test\nphase: SPEC\nmode: quick\nexec_mode: step\nupdated: old\nstarted: old\n";
    project.compare(initial, &["--phase", "task", "--mode", "fast", "--exec-mode", "continuous", "--name", "new", "--goals-minor", "release"],
        json!({"phase":"task", "mode":"fast", "exec_mode":"continuous", "name":"new", "goals_minor":"release"}), true);
    for (args, body) in [
        (vec!["--phase", "DEV"], json!({"phase":"DEV"})),
        (vec!["--phase", "unknown"], json!({"phase":"unknown"})),
        (
            vec!["--phase", "TASK", "--mode", "invalid"],
            json!({"phase":"TASK", "mode":"invalid"}),
        ),
        (
            vec!["--phase", "TASK", "--mode", "audit"],
            json!({"phase":"TASK", "mode":"audit"}),
        ),
        (
            vec!["--phase", "TASK", "--exec-mode", "invalid"],
            json!({"phase":"TASK", "exec_mode":"invalid"}),
        ),
        (
            vec!["--phase", "TASK", "--name", "  "],
            json!({"phase":"TASK", "name":"  "}),
        ),
    ] {
        project.compare(initial, &args, body, false);
    }
}

#[test]
fn entering_dev_requires_open_work_and_valid_documents() {
    let project = Project::new();
    let initial = "name: test\nphase: TASK\nmode: fast\nupdated: old\nstarted: old\n";
    project.compare(initial, &["--phase", "DEV"], json!({"phase":"DEV"}), false);
    let issue = project
        .status
        .parent()
        .unwrap()
        .join("issue/issue_2026-01-01.md");
    fs::write(
        &issue,
        "---\ntitle: ISSUE - test\nnums: 1\n---\n\n- [ ] ISSUE-I001: broken\n",
    )
    .unwrap();
    project.compare(initial, &["--phase", "DEV"], json!({"phase":"DEV"}), false);
    fs::write(&issue, "---\ntitle: ISSUE - test\nnums: 1\n---\n\n- [ ] ISSUE-I001: test\n  - type: audit\n  - severity: P1\n  - location: src/a.rs:1\n  - description: details\n  - reproduce: run\n  - fix: \n  - files_modify: [src/a.rs]\n  - files_create: []\n").unwrap();
    project.compare(initial, &["--phase", "DEV"], json!({"phase":"DEV"}), true);
}
