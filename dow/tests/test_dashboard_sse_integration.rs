mod common;

use reqwest::blocking::Client;
use reqwest::header::ACCEPT;
use std::fs;
use std::io::{BufRead, BufReader};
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
fn rewriting_a_managed_document_emits_a_full_dashboard_invalidation_event() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tmp/test_target_project");
    fs::create_dir_all(&root).unwrap();
    let project = tempfile::Builder::new()
        .prefix("dashboard-sse-")
        .tempdir_in(root)
        .unwrap();
    common::git_init_with_commit(project.path());
    common::setup_dev_doc(project.path(), "DEV", "fast");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let _server = Server(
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

    let response = client
        .get(format!("{base}/events"))
        .header(ACCEPT, "text/event-stream")
        .send()
        .unwrap();
    assert!(response.status().is_success());

    let status = project
        .path()
        .join(".dev-doc")
        .join(common::default_branch(project.path()))
        .join("STATUS.yaml");
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let content = fs::read_to_string(&status).unwrap();
        fs::write(status, content.replace("name: test", "name: changed")).unwrap();
    });

    let mut reader = BufReader::new(response);
    let mut event = String::new();
    loop {
        let mut line = String::new();
        let bytes = reader.read_line(&mut line).unwrap();
        assert!(bytes > 0, "SSE stream ended before an update event");
        event.push_str(&line);
        if line == "\n" && event.contains("data:") {
            break;
        }
    }
    writer.join().unwrap();

    assert!(event.contains("event: update"), "event: {event}");
    assert!(
        event.contains(r#"data: {"resource":"all"}"#),
        "event: {event}"
    );
}
