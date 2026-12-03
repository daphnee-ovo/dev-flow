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
        .args(["task", "create"])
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
fn task_creation_is_consistent_across_cli_and_dashboard() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tmp/test_target_project");
    fs::create_dir_all(&root).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("task-parity-")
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
        .args(["init", "--name", "task-parity", "--mode", "fast"])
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

    let base = json!({"title":"parity","type":"fix","priority":"P1","refs":["test"],
        "files":{"modify":["src/a.rs"]},"test":[],"depends_on":[],"parallel":false,
        "complexity":"S","done_when":["done"]});
    for files in [
        json!({"modify":[""]}),
        json!({"create":["   "]}),
        json!({"modify":["{,}"]}),
    ] {
        let mut input = base.clone();
        input["files"] = files;
        let cli = run_cli(dir.path(), &input);
        let api = client.post(&url).json(&input).send().unwrap();
        assert!(!cli.status.success(), "CLI accepted {input}");
        assert_eq!(api.status(), 400, "API accepted {input}");
    }
    for (field, value) in [
        ("type", "bad"),
        ("priority", "P9"),
        ("complexity", "XL"),
        ("title", " "),
    ] {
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

    for field in ["refs", "depends_on", "done_when"] {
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

    for refs in [json!([]), json!([""]), json!(["Request", " "]), json!([1])] {
        let mut input = base.clone();
        input["refs"] = refs;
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
    valid["refs"] = json!([
        "User requested parity",
        "Preserve punctuation, quotes \"and\" colons: intact"
    ]);
    valid["files"] = json!({"modify":["{,}", "  ", "src/{a,b}.rs"]});
    let cli = run_cli(dir.path(), &valid);
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_id = String::from_utf8(cli.stdout).unwrap().trim().to_string();
    let response = client.post(&url).json(&valid).send().unwrap();
    assert_eq!(response.status(), 201);
    let api: Value = response.json().unwrap();
    let show = Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(["show", &cli_id, "-v"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(show.status.success());
    let cli_show: Value = serde_json::from_slice(&show.stdout).unwrap();
    assert_eq!(api["refs"], valid["refs"]);
    assert_eq!(cli_show["refs"], valid["refs"]);
    assert_eq!(api["files"]["modify"], json!(["src/a.rs", "src/b.rs"]));
    // CLI show compacts file paths; the API exposes expanded paths.
    assert_eq!(cli_show["files"]["modify"], json!(["src/{a,b}.rs"]));
    let listed: Value = client.get(&url).send().unwrap().json().unwrap();
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["items"][0]["files"], listed["items"][1]["files"]);
}
