mod common;

use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::fs;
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

#[test]
fn cli_and_dashboard_write_the_same_entry_and_content() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tmp/test_target_project");
    fs::create_dir_all(&root).unwrap();
    let project = tempfile::Builder::new()
        .prefix("changelog-parity-")
        .tempdir_in(root)
        .unwrap();
    assert!(Command::new("git")
        .arg("init")
        .current_dir(project.path())
        .output()
        .unwrap()
        .status
        .success());
    common::setup_dev_doc(project.path(), "DEV", "fast");
    let path = project
        .path()
        .join(".dev-doc")
        .join(common::default_branch(project.path()))
        .join("CHANGELOG.md");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let server = Server(
        Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["dashboard", "--no-open", "--port", &port.to_string()])
            .current_dir(project.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}/api/v1/changelog");
    let mut ready = false;
    for _ in 0..100 {
        if client.get(&url).send().is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "dashboard did not start");

    for initial in [
        None,
        Some("# Changelog\n\n- 2026-01-01 old entry\n"),
        Some("# Changelog\n\n## 2026-01-01\n- 10:00 old entry\n"),
        Some("# Changelog\n\n- 2026-01-01 old entry\n\n"),
    ] {
        if let Some(content) = initial {
            fs::write(&path, content).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["changelog", "add", "--text", "fix: shared behavior"])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let cli_content = fs::read_to_string(&path).unwrap();
        if let Some(content) = initial {
            fs::write(&path, content).unwrap();
        } else {
            // Use a separate project file state to exercise creation without deleting files.
            let other = project
                .path()
                .join(".dev-doc")
                .join(common::default_branch(project.path()))
                .join("CHANGELOG.md");
            fs::rename(&path, other.with_extension("saved")).unwrap();
        }
        let response = client
            .post(&url)
            .json(&json!({"text":"fix: shared behavior"}))
            .send()
            .unwrap();
        assert_eq!(response.status(), 201);
        let body: Value = response.json().unwrap();
        let api_content = fs::read_to_string(&path).unwrap();
        assert_eq!(api_content, cli_content);
        let entry = body["entry"].as_str().unwrap();
        assert!(api_content.lines().any(|line| line == entry));
        assert_eq!(
            entry,
            format!(
                "- {} fix: shared behavior",
                chrono::Local::now().format("%Y-%m-%d")
            )
        );
    }
    for text in ["", " \t "] {
        let before = fs::read_to_string(&path).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_dow"))
            .args(["changelog", "add", "--text", text])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("Field 'text' is required"));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let response = client
            .post(&url)
            .json(&json!({"text":text}))
            .send()
            .unwrap();
        assert_eq!(response.status(), 400);
        let body: Value = response.json().unwrap();
        assert_eq!(body["message"], "Field 'text' is required");
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    drop(server);
}
