use reqwest::blocking::{Client, Response};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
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

fn cli(project: &Path, args: &[&str], input: Option<&Value>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dow"));
    command
        .args(args)
        .current_dir(project)
        .env("DOW_AGENT_ID", "parity-test")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut process = command.spawn().unwrap();
    if let Some(value) = input {
        write!(process.stdin.take().unwrap(), "{value}").unwrap();
    }
    process.wait_with_output().unwrap()
}

fn success(output: Output) -> Output {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn cli_json(project: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&success(cli(project, args, None)).stdout).unwrap()
}

fn api_json(response: Response) -> Value {
    let status = response.status();
    let body = response.text().unwrap();
    assert!(status.is_success(), "HTTP {status}: {body}");
    serde_json::from_str(&body).unwrap()
}

struct Project {
    dir: TempDir,
    docs: PathBuf,
}
impl Project {
    fn new(root: &Path) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("workflow-parity-")
            .tempdir_in(root)
            .unwrap();
        assert!(Command::new("git")
            .arg("init")
            .current_dir(dir.path())
            .output()
            .unwrap()
            .status
            .success());
        success(cli(
            dir.path(),
            &["init", "--name", "parity", "--mode", "fast"],
            None,
        ));
        let branch = Command::new("git")
            .args(["branch", "--show-current"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        let docs = dir
            .path()
            .join(".dev-doc")
            .join(String::from_utf8(branch.stdout).unwrap().trim());
        Self { dir, docs }
    }
    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.docs.join(path)).unwrap()
    }
}

fn compare_item(first: &Project, second: &Project, id: &str) {
    assert_eq!(
        cli_json(first.path(), &["show", id, "-v"]),
        cli_json(second.path(), &["show", id, "-v"]),
        "item {id}"
    );
    compare_documents(first, second);
}

fn compare_documents(first: &Project, second: &Project) {
    for directory in ["task", "issue"] {
        let contents = |project: &Project| {
            let mut files: Vec<_> = fs::read_dir(project.docs.join(directory))
                .unwrap()
                .map(|entry| {
                    let entry = entry.unwrap();
                    let content = fs::read_to_string(entry.path()).unwrap();
                    let project_path = project.path().to_string_lossy();
                    (
                        entry.file_name(),
                        content.replace(project_path.as_ref(), "<project>"),
                    )
                })
                .collect();
            files.sort();
            files
        };
        assert_eq!(contents(first), contents(second), "{directory} documents");
    }
}

#[test]
fn workflow_matches_through_cli_and_dashboard() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tmp/tmp_project");
    fs::create_dir_all(&root).unwrap();
    let cli_project = Project::new(&root);
    let api_project = Project::new(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let _server = Server(
        Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["dashboard", "--no-open", "--port", &port.to_string()])
            .current_dir(api_project.path())
            .env("DOW_AGENT_ID", "parity-test")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}/api/v1");
    let mut ready = false;
    for _ in 0..100 {
        if client.get(format!("{base}/status")).send().is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "dashboard did not start");
    let task = json!({"title":"task","type":"fix","priority":"P1","refs":["test"],
        "files":{"modify":["src/a.rs"]},"test":["cmd:true"],"depends_on":[],
        "parallel":false,"complexity":"S","done_when":["verified"]});
    let issue = json!({"title":"issue","type":"audit","severity":"P2","location":"src/a.rs:1",
        "desc":"details","reproduce":"run","files":{"modify":["src/a.rs"]}});
    for (kind, singular, id, body) in [
        ("tasks", "task", "TASK-T001", task),
        ("issues", "issue", "ISSUE-I001", issue),
    ] {
        let mut invalid = body.clone();
        invalid["files"] = json!({"modify":["  "]});
        assert!(
            !cli(cli_project.path(), &[singular, "create"], Some(&invalid))
                .status
                .success()
        );
        assert_eq!(
            client
                .post(format!("{base}/{kind}"))
                .json(&invalid)
                .send()
                .unwrap()
                .status(),
            400
        );
        let created = success(cli(cli_project.path(), &[singular, "create"], Some(&body)));
        assert_eq!(String::from_utf8(created.stdout).unwrap().trim(), id);
        let api = api_json(
            client
                .post(format!("{base}/{kind}"))
                .json(&body)
                .send()
                .unwrap(),
        );
        assert_eq!(api["id"], id);
        compare_item(&cli_project, &api_project, id);
        let update = json!({"title":"updated"});
        success(cli(
            cli_project.path(),
            &[singular, "update", id],
            Some(&update),
        ));
        api_json(
            client
                .patch(format!("{base}/{kind}/{id}"))
                .json(&update)
                .send()
                .unwrap(),
        );
        compare_item(&cli_project, &api_project, id);
        let api_detail = api_json(client.get(format!("{base}/{kind}/{id}")).send().unwrap());
        assert_eq!(api_detail["title"], "updated");
    }
    let invalid = cli(
        cli_project.path(),
        &["status", "set", "--phase", "DEV", "--exec-mode", "bad"],
        None,
    );
    assert!(!invalid.status.success());
    assert_eq!(
        client
            .patch(format!("{base}/status"))
            .json(&json!({"phase":"DEV","exec_mode":"bad"}))
            .send()
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        cli_project.read("STATUS.yaml"),
        api_project.read("STATUS.yaml")
    );
    success(cli(
        cli_project.path(),
        &[
            "status",
            "set",
            "--phase",
            "DEV",
            "--exec-mode",
            "continuous",
        ],
        None,
    ));
    api_json(
        client
            .patch(format!("{base}/status"))
            .json(&json!({"phase":"DEV","exec_mode":"continuous"}))
            .send()
            .unwrap(),
    );
    assert_eq!(
        cli_project.read("STATUS.yaml"),
        api_project.read("STATUS.yaml")
    );
    for project in [&cli_project, &api_project] {
        success(cli(project.path(), &["claim", "TASK-T001"], None));
        success(cli(project.path(), &["claim", "ISSUE-I001"], None));
        let active = cli_json(project.path(), &["claim"]);
        assert_eq!(active["active"].as_array().unwrap().len(), 2);
    }
    assert!(!cli(
        cli_project.path(),
        &["changelog", "add", "--text", " "],
        None
    )
    .status
    .success());
    assert_eq!(
        client
            .post(format!("{base}/changelog"))
            .json(&json!({"text":" "}))
            .send()
            .unwrap()
            .status(),
        400
    );
    success(cli(
        cli_project.path(),
        &["changelog", "add", "--text", "fix: parity"],
        None,
    ));
    api_json(
        client
            .post(format!("{base}/changelog"))
            .json(&json!({"text":"fix: parity"}))
            .send()
            .unwrap(),
    );
    assert_eq!(
        cli_project.read("CHANGELOG.md"),
        api_project.read("CHANGELOG.md")
    );
    assert!(
        !cli(cli_project.path(), &["issue", "close", "ISSUE-I001"], None)
            .status
            .success()
    );
    assert_eq!(
        client
            .patch(format!("{base}/issues/ISSUE-I001"))
            .json(&json!({"status":"closed"}))
            .send()
            .unwrap()
            .status(),
        400
    );
    success(cli(
        cli_project.path(),
        &["issue", "update", "ISSUE-I001", "--fix", "resolved"],
        None,
    ));
    success(cli(
        cli_project.path(),
        &["issue", "close", "ISSUE-I001"],
        None,
    ));
    api_json(
        client
            .patch(format!("{base}/issues/ISSUE-I001"))
            .json(&json!({"status":"closed","fix":"resolved"}))
            .send()
            .unwrap(),
    );
    compare_item(&cli_project, &api_project, "ISSUE-I001");
    success(cli(
        cli_project.path(),
        &["task", "done", "TASK-T001"],
        None,
    ));
    api_json(
        client
            .patch(format!("{base}/tasks/TASK-T001"))
            .json(&json!({"status":"done"}))
            .send()
            .unwrap(),
    );
    compare_item(&cli_project, &api_project, "TASK-T001");
    for project in [&cli_project, &api_project] {
        let claims = cli_json(project.path(), &["claim"]);
        assert!(claims["active"].as_array().unwrap().is_empty());
    }
    for (kind, singular, id, reopen_status) in [
        ("tasks", "task", "TASK-T001", "pending"),
        ("issues", "issue", "ISSUE-I001", "open"),
    ] {
        let preview = cli_json(cli_project.path(), &[singular, "reopen", id]);
        let api_preview = api_json(
            client
                .get(format!("{base}/{kind}/{id}/reopen-preview"))
                .send()
                .unwrap(),
        );
        assert_eq!(preview["confirm_token"], api_preview["confirm_token"]);
        let token = preview["confirm_token"].as_str().unwrap();
        success(cli(
            cli_project.path(),
            &[singular, "reopen", id, "--confirm", token],
            None,
        ));
        api_json(
            client
                .patch(format!("{base}/{kind}/{id}"))
                .json(&json!({"status":reopen_status,"confirm":token}))
                .send()
                .unwrap(),
        );
        compare_item(&cli_project, &api_project, id);
        let preview = cli_json(cli_project.path(), &[singular, "remove", id]);
        let api_preview = api_json(
            client
                .get(format!("{base}/{kind}/{id}/remove-preview"))
                .send()
                .unwrap(),
        );
        assert_eq!(preview["confirm_token"], api_preview["confirm_token"]);
        let token = preview["confirm_token"].as_str().unwrap();
        success(cli(
            cli_project.path(),
            &[singular, "remove", id, "--confirm", token],
            None,
        ));
        let response = client
            .delete(format!("{base}/{kind}/{id}"))
            .query(&[("confirm", token)])
            .send()
            .unwrap();
        assert_eq!(response.status(), 204);
        assert_eq!(
            cli_json(cli_project.path(), &[singular, "list", "--all"]),
            cli_json(api_project.path(), &[singular, "list", "--all"])
        );
        compare_documents(&cli_project, &api_project);
    }

    let failure = json!({"title":"failing test","type":"test","priority":"P1","refs":["test"],
        "files":{"modify":["src/fail.rs"]},"test":["cmd:false"],"depends_on":[],
        "parallel":false,"complexity":"S","done_when":["verified"]});
    success(cli(cli_project.path(), &["task", "create"], Some(&failure)));
    api_json(
        client
            .post(format!("{base}/tasks"))
            .json(&failure)
            .send()
            .unwrap(),
    );
    assert!(
        !cli(cli_project.path(), &["task", "done", "TASK-T001"], None)
            .status
            .success()
    );
    let response = client
        .patch(format!("{base}/tasks/TASK-T001"))
        .json(&json!({"status":"done"}))
        .send()
        .unwrap();
    assert!(!response.status().is_success());
    compare_item(&cli_project, &api_project, "TASK-T001");
}
