use reqwest::blocking::{Client, Response};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;
use tempfile::TempDir;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Project {
    _server: Server,
    dir: TempDir,
    client: Client,
    url: String,
}

impl Project {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("tmp/test_target_project");
        fs::create_dir_all(&root).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("task-lifecycle-")
            .tempdir_in(root)
            .unwrap();
        assert!(Command::new("git")
            .arg("init")
            .current_dir(dir.path())
            .output()
            .unwrap()
            .status
            .success());
        let init = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["init", "--name", "task-lifecycle", "--mode", "fast"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            init.status.success(),
            "{}",
            String::from_utf8_lossy(&init.stderr)
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let server = Server(
            Command::new(env!("CARGO_BIN_EXE_dow"))
                .args(["dashboard", "--no-open", "--port", &port.to_string()])
                .env("DOW_AGENT_ID", "lifecycle-test")
                .current_dir(dir.path())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let url = format!("http://127.0.0.1:{port}/api/v1/tasks");
        let mut ready = false;
        for _ in 0..100 {
            if client.get(&url).send().is_ok() {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(ready, "dashboard did not start");
        Self {
            _server: server,
            dir,
            client,
            url,
        }
    }

    fn cli(&self, args: &[&str], input: Option<&Value>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dow"));
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("DOW_AGENT_ID", "lifecycle-test")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        let mut child = command.spawn().unwrap();
        if let Some(value) = input {
            write!(child.stdin.take().unwrap(), "{value}").unwrap();
        }
        child.wait_with_output().unwrap()
    }

    fn create(&self, title: &str, path: &str, tests: Value, depends: Value) -> String {
        let input = json!({"title":title,"type":"fix","priority":"P1","refs":["test"],
            "files":{"modify":[path]},"test":tests,"depends_on":depends,
            "parallel":false,"complexity":"S","done_when":["done"]});
        let output = self.cli(&["task", "create"], Some(&input));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    fn patch(&self, id: &str, body: Value) -> Response {
        self.client
            .patch(format!("{}/{id}", self.url))
            .json(&body)
            .send()
            .unwrap()
    }

    fn get(&self, path: &str) -> Value {
        let response = self
            .client
            .get(format!("{}{path}", self.url))
            .send()
            .unwrap();
        assert!(response.status().is_success(), "{}", response.status());
        response.json().unwrap()
    }
}

#[test]
fn task_updates_use_the_same_validation_and_persist_fields() {
    let project = Project::new();
    let first = project.create("first", "src/a.rs", json!([]), json!([]));
    let second = project.create("second", "src/b.rs", json!([]), json!([]));
    let update = json!({"title":"updated", "type":"docs", "priority":"P2", "refs":["request"],
        "files":{"modify":["src/{x,y}.rs"]}, "test":["cmd:true"],
        "depends_on":[], "parallel":true, "complexity":"M", "done_when":["verified"]});
    let cli = project.cli(&["task", "update", &first], Some(&update));
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let response = project.patch(&second, update);
    assert!(
        response.status().is_success(),
        "{}",
        response.text().unwrap()
    );
    let api: Value = response.json().unwrap();
    let cli_task = project.get(&format!("/{first}"));
    for field in [
        "title",
        "type",
        "priority",
        "refs",
        "files",
        "test",
        "depends_on",
        "parallel",
        "complexity",
        "done_when",
    ] {
        assert_eq!(api[field], cli_task[field], "field: {field}");
    }
    assert_eq!(api["files"]["modify"], json!(["src/x.rs", "src/y.rs"]));
    let invalid = project.patch(&second, json!({"priority":"P9", "title":"not saved"}));
    assert_eq!(invalid.status(), 400);
    assert_eq!(project.get(&format!("/{second}"))["title"], "updated");
}

#[test]
fn completing_a_task_runs_tests_and_releases_its_claim() {
    let project = Project::new();
    let pass = project.create("pass", "src/pass.rs", json!(["cmd:true"]), json!([]));
    let fail = project.create("fail", "src/fail.rs", json!(["cmd:false"]), json!([]));
    for id in [&pass, &fail] {
        let claimed = project.cli(&["claim", id], None);
        assert!(
            claimed.status.success(),
            "{}",
            String::from_utf8_lossy(&claimed.stderr)
        );
    }
    let success = project.patch(&pass, json!({"status":"done"}));
    assert!(success.status().is_success(), "{}", success.text().unwrap());
    assert_eq!(project.get(&format!("/{pass}"))["status"], "done");
    let failed = project.patch(&fail, json!({"status":"done"}));
    assert!(!failed.status().is_success());
    assert_eq!(project.get(&format!("/{fail}"))["status"], "in_progress");
    let claim = project.cli(&["claim"], None);
    let claim: Value = serde_json::from_slice(&claim.stdout).unwrap();
    let active = claim["active"].as_array().unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["id"], "T002");
}

#[test]
fn task_previews_and_confirmations_apply_cli_lifecycle_rules() {
    let project = Project::new();
    let first = project.create("first", "src/a.rs", json!([]), json!([]));
    let second = project.create("second", "src/b.rs", json!([]), json!([first]));
    let cli_preview = project.cli(&["task", "remove", &first], None);
    assert!(cli_preview.status.success());
    let cli_preview: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
    let preview = project.get(&format!("/{first}/remove-preview"));
    for field in [
        "id",
        "title",
        "renumber",
        "depends_on_updates",
        "confirm_token",
    ] {
        assert_eq!(preview[field], cli_preview[field], "field: {field}");
    }
    let token = preview["confirm_token"].as_str().unwrap();
    let response = project
        .client
        .delete(format!("{}/{first}", project.url))
        .query(&[("confirm", token)])
        .send()
        .unwrap();
    assert_eq!(response.status(), 204);
    let remaining = project.get("");
    assert_eq!(remaining["total"], 1);
    assert_eq!(remaining["items"][0]["id"], first);
    assert_eq!(remaining["items"][0]["title"], "second");
    assert_eq!(remaining["items"][0]["depends_on"], json!([]));
    let completed = project.patch(&first, json!({"status":"done"}));
    assert!(
        completed.status().is_success(),
        "{}",
        completed.text().unwrap()
    );
    let cli_preview = project.cli(&["task", "reopen", &first], None);
    assert!(cli_preview.status.success());
    let cli_preview: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
    let preview = project.get(&format!("/{first}/reopen-preview"));
    for field in ["id", "title", "file", "confirm_token"] {
        assert_eq!(preview[field], cli_preview[field], "field: {field}");
    }
    let reopened = project.patch(
        &first,
        json!({"status":"pending", "confirm":preview["confirm_token"]}),
    );
    assert!(
        reopened.status().is_success(),
        "{}",
        reopened.text().unwrap()
    );
    assert_eq!(project.get(&format!("/{first}"))["status"], "pending");
    assert_eq!(second, "TASK-T002");
}
