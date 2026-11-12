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
            .prefix("issue-lifecycle-")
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
            .args(["init", "--name", "issue-lifecycle", "--mode", "fast"])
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
                .env("DOW_AGENT_ID", "issue-lifecycle-test")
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
        let url = format!("http://127.0.0.1:{port}/api/v1/issues");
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
            .env("DOW_AGENT_ID", "issue-lifecycle-test")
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

    fn create(&self, title: &str, path: &str) -> String {
        let input = json!({"title":title,"type":"audit","severity":"P1","location":"src/a.rs:1",
            "desc":"details","reproduce":"run","files":{"modify":[path]}});
        let output = self.cli(&["issue", "create"], Some(&input));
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
fn issue_updates_use_shared_validation_and_persist_fields() {
    let project = Project::new();
    let first = project.create("first", "src/a.rs");
    let second = project.create("second", "src/b.rs");
    let update = json!({"title":"updated", "severity":"P2", "location":"src/lib.rs:42",
        "desc":"first: detail\nsecond", "reproduce":"run: once\nrepeat", "fix":"resolved",
        "files":{"modify":["src/{x,y}.rs"]}});
    let cli = project.cli(&["issue", "update", &first], Some(&update));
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
    let cli_issue = project.get(&format!("/{first}"));
    for field in [
        "title",
        "type",
        "severity",
        "location",
        "description",
        "reproduce",
        "fix",
        "files",
    ] {
        assert_eq!(api[field], cli_issue[field], "field: {field}");
    }
    assert_eq!(api["location"], "src/lib.rs:42");
    let invalid = project.patch(&second, json!({"severity":"P9", "title":"not saved"}));
    assert_eq!(invalid.status(), 400);
    assert_eq!(project.get(&format!("/{second}"))["title"], "updated");
}

#[test]
fn closing_an_issue_requires_a_fix_and_releases_its_claim() {
    let project = Project::new();
    let id = project.create("repair", "src/repair.rs");
    let claimed = project.cli(&["claim", &id], None);
    assert!(
        claimed.status.success(),
        "{}",
        String::from_utf8_lossy(&claimed.stderr)
    );
    let rejected = project.patch(&id, json!({"status":"closed"}));
    assert_eq!(rejected.status(), 400);
    assert_eq!(project.get(&format!("/{id}"))["status"], "in_progress");
    let closed = project.patch(&id, json!({"status":"closed", "fix":"fixed: safely"}));
    assert!(closed.status().is_success(), "{}", closed.text().unwrap());
    let issue = project.get(&format!("/{id}"));
    assert_eq!(issue["status"], "closed");
    assert_eq!(issue["fix"], "fixed: safely");
    let claim = project.cli(&["claim"], None);
    let claim: Value = serde_json::from_slice(&claim.stdout).unwrap();
    assert!(claim["active"].as_array().unwrap().is_empty());
}

#[test]
fn issue_previews_and_confirmations_apply_cli_lifecycle_rules() {
    let project = Project::new();
    let first = project.create("first", "src/a.rs");
    project.create("second", "src/b.rs");
    let cli_preview = project.cli(&["issue", "remove", &first], None);
    assert!(cli_preview.status.success());
    let cli_preview: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
    let preview = project.get(&format!("/{first}/remove-preview"));
    for field in ["id", "title", "renumber", "confirm_token"] {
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
    let closed = project.patch(&first, json!({"status":"closed", "fix":"resolved"}));
    assert!(closed.status().is_success(), "{}", closed.text().unwrap());
    let cli_preview = project.cli(&["issue", "reopen", &first], None);
    assert!(cli_preview.status.success());
    let cli_preview: Value = serde_json::from_slice(&cli_preview.stdout).unwrap();
    let preview = project.get(&format!("/{first}/reopen-preview"));
    for field in ["id", "impact", "confirm_token"] {
        assert_eq!(preview[field], cli_preview[field], "field: {field}");
    }
    let reopened = project.patch(
        &first,
        json!({"status":"open", "confirm":preview["confirm_token"]}),
    );
    assert!(
        reopened.status().is_success(),
        "{}",
        reopened.text().unwrap()
    );
    assert_eq!(project.get(&format!("/{first}"))["status"], "open");
}
