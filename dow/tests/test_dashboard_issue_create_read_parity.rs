use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_cli(dir: &Path, input: &Value) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["issue", "create"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.take().unwrap(), "{input}").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn issue_creation_and_reading_match_across_cli_and_dashboard() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tmp/test_target_project");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("issue-parity-")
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
        .args(["init", "--name", "issue-parity", "--mode", "fast"])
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
    let _server = Server(
        Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["dashboard", "--no-open", "--port", &port.to_string()])
            .current_dir(dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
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

    let base = json!({"title":"issue: parser","type":"audit","severity":"P1",
        "location":"src/parser.rs:42", "desc":"first: detail\nsecond line",
        "reproduce":"run: test\nrepeat", "files":{"modify":["src/parser.rs"]}});
    for files in [
        json!({"modify":[""]}),
        json!({"create":["   "]}),
        json!({"modify":["{,}"]}),
    ] {
        let mut input = base.clone();
        input["files"] = files;
        assert!(
            !run_cli(dir.path(), &input).status.success(),
            "CLI accepted {input}"
        );
        assert_eq!(
            client.post(&url).json(&input).send().unwrap().status(),
            400,
            "API accepted {input}"
        );
    }
    for (field, value) in [("type", "bad"), ("severity", "P9"), ("title", " ")] {
        let mut input = base.clone();
        input[field] = json!(value);
        assert!(
            !run_cli(dir.path(), &input).status.success(),
            "CLI accepted {input}"
        );
        assert_eq!(
            client.post(&url).json(&input).send().unwrap().status(),
            400,
            "API accepted {input}"
        );
    }
    for field in ["type", "location", "desc", "reproduce"] {
        let mut input = base.clone();
        input.as_object_mut().unwrap().remove(field);
        assert!(
            !run_cli(dir.path(), &input).status.success(),
            "CLI accepted {input}"
        );
        assert_eq!(
            client.post(&url).json(&input).send().unwrap().status(),
            400,
            "API accepted {input}"
        );
    }

    let mut valid = base;
    valid["files"] = json!({"modify":["{,}","  ","src/{a,b}.rs"]});
    let cli = run_cli(dir.path(), &valid);
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_id = String::from_utf8(cli.stdout).unwrap().trim().to_string();
    let mut api_input = valid.clone();
    let desc = api_input.as_object_mut().unwrap().remove("desc").unwrap();
    api_input["description"] = desc;
    let response = client.post(&url).json(&api_input).send().unwrap();
    assert_eq!(response.status(), 201);
    let created: Value = response.json().unwrap();
    let cli_show = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["show", &cli_id, "-v"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(cli_show.status.success());
    let cli_show: Value = serde_json::from_slice(&cli_show.stdout).unwrap();
    for field in [
        "title",
        "type",
        "severity",
        "location",
        "description",
        "reproduce",
    ] {
        assert_eq!(created[field], cli_show[field], "field: {field}");
    }
    assert_eq!(created["location"], "src/parser.rs:42");
    assert_eq!(created["title"], "issue: parser");
    assert_eq!(created["files"]["modify"], json!(["src/a.rs", "src/b.rs"]));
    let get: Value = client
        .get(format!("{url}/{}", cli_id))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(get["location"], cli_show["location"]);
    assert_eq!(get["description"], cli_show["description"]);
    assert_eq!(get["reproduce"], cli_show["reproduce"]);
    let listed: Value = client.get(&url).send().unwrap().json().unwrap();
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["items"][0]["files"], listed["items"][1]["files"]);
}
