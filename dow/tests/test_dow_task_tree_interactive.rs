// tests/
// └── test_dow_task_tree_interactive.rs -- black-box tests for `dow task tree -i`
//
// Two layers, both black-box:
//   1. Subprocess tests: flag conflicts, non-TTY refusal, --help.
//   2. tmux-driven PTY tests that assert on captured screen text.
//
// No internals are inspected. tmux is required; when it is missing every tmux
// test fails loudly instead of silently skipping.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serial_test::serial;

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

const LONG_TITLE: &str = "Alpha Beta Gamma Delta Epsilon Zeta Eta Theta Iota";

/// Build a throwaway project whose dependency graph is a diamond:
/// TASK-T004 -> {TASK-T002, TASK-T003}, and both -> TASK-T001.
fn setup_fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let task_dir = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()))
        .join("task");
    let body = [
        task_entry(" ", "TASK-T004", "Tree root", &["TASK-T002", "TASK-T003"]),
        task_entry(" ", "TASK-T002", "Left branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T003", "Right branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T001", "Shared prerequisite", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);
    let root = dir.path().to_path_buf();
    (dir, root)
}

/// Build the same diamond with a child under the shared task, so moving the
/// expanded occurrence changes visible row indexes.
fn setup_fixture_with_shared_child() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let task_dir = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()))
        .join("task");
    let body = [
        task_entry(" ", "TASK-T004", "Tree root", &["TASK-T002", "TASK-T003"]),
        task_entry(" ", "TASK-T002", "Left branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T003", "Right branch", &["TASK-T001"]),
        task_entry(" ", "TASK-T001", "Shared prerequisite", &["TASK-T000"]),
        task_entry(" ", "TASK-T000", "Shared child", &[]),
    ]
    .concat();
    write_batch(&task_dir, &body);
    let root = dir.path().to_path_buf();
    (dir, root)
}

fn setup_long_title_fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    common::git_init_with_commit(dir.path());
    common::setup_dev_doc(dir.path(), "DEV", "fast");
    let task_dir = dir
        .path()
        .join(".dev-doc")
        .join(common::default_branch(dir.path()))
        .join("task");
    write_batch(&task_dir, &task_entry(" ", "TASK-T004", LONG_TITLE, &[]));
    let root = dir.path().to_path_buf();
    (dir, root)
}

/// Render one task entry in the on-disk batch format. `status` is `" "` for
/// pending or `"x"` for done.
fn task_entry(status: &str, id: &str, title: &str, depends_on: &[&str]) -> String {
    format!(
        "- [{status}] {id}: {title}\n  - type: feat\n  - priority: P1\n  - refs: [\"test\"]\n  - files:\n      create: []\n      modify: [\"src/x.rs\"]\n  - test:\n  - depends_on: [{}]\n  - parallel: false\n  - complexity: S\n  - done_when:\n      - done\n",
        depends_on.join(", ")
    )
}

fn write_batch(task_dir: &Path, body: &str) {
    let nums = body.lines().filter(|line| line.starts_with("- [")).count();
    let content = format!("---\ntitle: TASK - tree fixture\nnums: {nums}\n---\n\n{body}");
    fs::write(task_dir.join("task_2026-12-03_1.md"), content).unwrap();
}

fn run_dow(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dow"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

// ---------------------------------------------------------------------------
// tmux harness
// ---------------------------------------------------------------------------

fn tmux_available() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn tmux(args: &[&str]) -> Output {
    Command::new("tmux")
        .args(args)
        .output()
        .expect("failed to run tmux")
}

fn sleep_ms(ms: u64) {
    sleep(Duration::from_millis(ms));
}

/// Lines of a capture with trailing whitespace removed, for exact row checks.
fn screen_lines(screen: &str) -> Vec<String> {
    screen.lines().map(|l| l.trim_end().to_string()).collect()
}

struct TmuxSession {
    name: String,
}

impl TmuxSession {
    /// Start an interactive shell in `cwd`, then run the interactive tree
    /// command inside it. A shell stays resident so the pane survives after
    /// the TUI exits and the tests can observe the exit path.
    fn launch(name: &str, cwd: &Path, width: u32, height: u32) -> Self {
        Self::launch_task(
            name,
            cwd,
            width,
            height,
            "TASK-T004",
            "[ ] TASK-T004: Tree root",
        )
    }

    fn launch_task(
        name: &str,
        cwd: &Path,
        width: u32,
        height: u32,
        task_id: &str,
        ready_text: &str,
    ) -> Self {
        assert!(
            tmux_available(),
            "tmux is required to run the interactive tree tests; install tmux and retry"
        );
        let w = width.to_string();
        let h = height.to_string();
        let out = tmux(&[
            "new-session",
            "-d",
            "-s",
            name,
            "-x",
            &w,
            "-y",
            &h,
            "-c",
            &cwd.to_string_lossy(),
            "/bin/bash",
            "--noprofile",
            "--norc",
            "-i",
        ]);
        assert!(
            out.status.success(),
            "tmux new-session failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let session = Self {
            name: name.to_string(),
        };
        sleep_ms(400);
        let bin = env!("CARGO_BIN_EXE_dow");
        session.send(&format!("\"{bin}\" task tree {task_id} -i"));
        session.send_key("Enter");
        // Wait for rendered tree text, not the shell's echoed command line.
        session.wait_for(ready_text, Duration::from_secs(10));
        session
    }

    fn send(&self, keys: &str) {
        let out = tmux(&["send-keys", "-t", &self.name, keys]);
        assert!(
            out.status.success(),
            "tmux send-keys failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn send_key(&self, key: &str) {
        self.send(key);
    }

    fn capture(&self) -> String {
        let out = tmux(&["capture-pane", "-t", &self.name, "-p"]);
        assert!(
            out.status.success(),
            "tmux capture-pane failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    /// Poll until any captured line equals `expected` exactly.
    fn wait_for_line(&self, expected: &str, timeout: Duration) -> String {
        let start = Instant::now();
        loop {
            let screen = self.capture();
            if screen_lines(&screen).iter().any(|l| l == expected) {
                return screen;
            }
            if start.elapsed() > timeout {
                panic!("timed out waiting for line {expected:?}; last capture:\n{screen}");
            }
            sleep_ms(100);
        }
    }

    /// Poll until the capture contains `needle`.
    fn wait_for(&self, needle: &str, timeout: Duration) -> String {
        let start = Instant::now();
        loop {
            let screen = self.capture();
            if screen.contains(needle) {
                return screen;
            }
            if start.elapsed() > timeout {
                panic!("timed out waiting for {needle:?}; last capture:\n{screen}");
            }
            sleep_ms(100);
        }
    }

    /// Poll until the capture no longer contains `needle`.
    fn wait_gone(&self, needle: &str, timeout: Duration) -> String {
        let start = Instant::now();
        loop {
            let screen = self.capture();
            if !screen.contains(needle) {
                return screen;
            }
            if start.elapsed() > timeout {
                panic!("timed out waiting for {needle:?} to disappear; last capture:\n{screen}");
            }
            sleep_ms(100);
        }
    }
}

impl Drop for TmuxSession {
    fn drop(&mut self) {
        let _ = tmux(&["kill-session", "-t", &self.name]);
    }
}

fn unique_session(test: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("dow_{test}_{}_{}", std::process::id(), nanos)
}

fn assert_has_line(screen: &str, expected: &str) {
    assert!(
        screen_lines(screen).iter().any(|l| l == expected),
        "expected a line equal to {expected:?}; screen:\n{screen}"
    );
}

fn assert_no_line(screen: &str, unexpected: &str) {
    assert!(
        !screen_lines(screen).iter().any(|l| l == unexpected),
        "expected no line equal to {unexpected:?}; screen:\n{screen}"
    );
}

const KEYMAP: &str = "j/k move  b/e sibling  h/l fold  g goto  enter details  q quit";

// ---------------------------------------------------------------------------
// Subprocess tests
// ---------------------------------------------------------------------------

// Prevents a regression where clap silently accepts -i together with -v.
#[test]
fn interactive_conflicts_with_verbose() {
    let (_dir, root) = setup_fixture();
    let output = run_dow(&root, &["task", "tree", "TASK-T004", "-i", "-v"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "expected a clap conflict; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the argument '--interactive' cannot be used with '--verbose'"),
        "unexpected conflict message:\n{stderr}"
    );
}

// Prevents a regression where clap silently accepts -i together with -d.
#[test]
fn interactive_conflicts_with_depth() {
    let (_dir, root) = setup_fixture();
    let output = run_dow(&root, &["task", "tree", "TASK-T004", "-i", "-d", "1"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "expected a clap conflict; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the argument '--interactive' cannot be used with '--depth <DEPTH>'"),
        "unexpected conflict message:\n{stderr}"
    );
}

// Prevents a regression where clap silently accepts -i with --exclude-done.
#[test]
fn interactive_conflicts_with_exclude_done() {
    let (_dir, root) = setup_fixture();
    let output = run_dow(
        &root,
        &["task", "tree", "TASK-T004", "-i", "--exclude-done"],
    );
    assert_eq!(
        output.status.code(),
        Some(2),
        "expected a clap conflict; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the argument '--interactive' cannot be used with '--exclude-done'"),
        "unexpected conflict message:\n{stderr}"
    );
}

// Prevents a regression where -i starts the TUI on a non-TTY stdin instead of
// refusing cleanly.
#[test]
fn interactive_requires_tty() {
    let (_dir, root) = setup_fixture();
    let output = run_dow(&root, &["task", "tree", "TASK-T004", "-i"]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit code 1 for non-TTY; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--interactive requires a TTY"),
        "unexpected refusal message:\n{stderr}"
    );
    assert!(
        output.stdout.is_empty(),
        "non-TTY refusal must not write stdout, got:\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

// Prevents a regression where --help stops advertising the interactive flag.
#[test]
fn help_documents_interactive_flag() {
    let (_dir, root) = setup_fixture();
    let output = run_dow(&root, &["task", "tree", "--help"]);
    assert!(output.status.success(), "--help must succeed");
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(
        help.contains("-i, --interactive"),
        "--help must list '-i, --interactive', got:\n{help}"
    );
}

// ---------------------------------------------------------------------------
// tmux interactive tests
// ---------------------------------------------------------------------------

// Prevents a regression where startup omits rows, the sibling connectors, the
// diamond up-arrow on the second occurrence, or the keymap hint line.
#[test]
#[serial]
fn interactive_startup_renders_tree_and_keymap() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("startup"), &root, 100, 30);

    let screen = session.capture();
    assert_has_line(&screen, "[ ] TASK-T004: Tree root");
    assert_has_line(&screen, "├── [ ] TASK-T002: Left branch");
    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "└── [ ] TASK-T003: Right branch");
    assert_has_line(&screen, "    └── [ ] TASK-T001: Shared prerequisite ↑");
    assert_has_line(&screen, "Tree root");
    assert_has_line(&screen, KEYMAP);
}

// Prevents a regression where the bottom bar truncates the focused task title
// instead of wrapping the complete text.
#[test]
#[serial]
fn interactive_bottom_bar_wraps_full_focused_title() {
    let (_dir, root) = setup_long_title_fixture();
    let session = TmuxSession::launch_task(
        &unique_session("longtitle"),
        &root,
        40,
        20,
        "TASK-T004",
        "[ ] TASK-T004:",
    );

    let screen = session.capture();
    let lines = screen_lines(&screen);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("[ ] TASK-T004:") && line.contains('…')),
        "tree row must truncate the long title; screen:\n{screen}"
    );
    assert_has_line(&screen, "Alpha Beta Gamma Delta Epsilon Zeta Eta");
    assert_has_line(&screen, "Theta Iota");
}

// Prevents a regression where `h` fails to hide a subtree or omits the fold
// marker on the folded row.
#[test]
#[serial]
fn interactive_h_folds_node_and_shows_marker() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("fold"), &root, 100, 30);

    session.send_key("j");
    sleep_ms(400);
    session.send_key("h");
    let screen = session.wait_for("▸ TASK-T002", Duration::from_secs(3));

    assert_has_line(&screen, "├── [ ] ▸ TASK-T002: Left branch");
    assert_no_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "Left branch");
}

// Prevents a regression where `l` fails to restore a folded subtree and its
// diamond marker.
#[test]
#[serial]
fn interactive_l_unfolds_node_and_restores_children() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("unfold"), &root, 100, 30);

    session.send_key("j");
    sleep_ms(400);
    session.send_key("h");
    session.wait_for("▸ TASK-T002", Duration::from_secs(3));
    session.send_key("l");
    let screen = session.wait_gone("▸ TASK-T002", Duration::from_secs(3));

    assert_has_line(&screen, "├── [ ] TASK-T002: Left branch");
    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "    └── [ ] TASK-T001: Shared prerequisite ↑");
}

// Prevents a regression where moving the cursor onto the up-arrow occurrence
// does not migrate the expansion site (old site gains ↑, new site expands).
#[test]
#[serial]
fn interactive_cursor_on_up_arrow_migrates_expansion_site() {
    let (_dir, root) = setup_fixture_with_shared_child();
    let session = TmuxSession::launch(&unique_session("migrate"), &root, 100, 30);

    for _ in 0..5 {
        session.send_key("j");
        sleep_ms(250);
    }
    let screen = session.wait_for_line("Shared prerequisite", Duration::from_secs(3));

    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite ↑");
    assert_has_line(&screen, "    └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "        └── [ ] TASK-T000: Shared child");

    session.send_key("Enter");
    let popup = session.wait_for("┌ TASK-T001 · Shared prerequisite ─", Duration::from_secs(3));
    assert!(
        popup.contains("┌ TASK-T001 · Shared prerequisite ─"),
        "cursor must remain on the selected shared task; screen:\n{popup}"
    );
}

// Prevents a regression where folding the branch that owns a repeated task's
// expansion hides that task's child from every remaining visible occurrence.
#[test]
#[serial]
fn interactive_folded_selected_branch_falls_back_to_visible_occurrence() {
    let (_dir, root) = setup_fixture_with_shared_child();
    let session = TmuxSession::launch(&unique_session("foldselected"), &root, 100, 30);

    for _ in 0..5 {
        session.send_key("j");
        sleep_ms(250);
    }
    session.wait_for_line("Shared prerequisite", Duration::from_secs(3));

    session.send_key("k");
    sleep_ms(300);
    session.send_key("h");
    let screen = session.wait_for("▸ TASK-T003", Duration::from_secs(3));

    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "│       └── [ ] TASK-T000: Shared child");
    assert_has_line(&screen, "└── [ ] ▸ TASK-T003: Right branch");
    assert_no_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite ↑");
}

// Prevents a regression where `g` fails to move the cursor to a visible task.
#[test]
#[serial]
fn interactive_goto_visible_moves_cursor() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("gotovisible"), &root, 100, 30);

    session.send_key("g");
    sleep_ms(400);
    session.send("TASK-T003");
    sleep_ms(200);
    session.send_key("Enter");
    let screen = session.wait_for_line("Right branch", Duration::from_secs(3));
    assert_has_line(&screen, KEYMAP);

    session.send_key("Enter");
    let popup = session.wait_for("┌ TASK-T003 · Right branch ─", Duration::from_secs(3));
    assert!(
        popup.contains("┌ TASK-T003 · Right branch ─"),
        "popup title must name the goto target; screen:\n{popup}"
    );
}

// Prevents a regression where goto on a hidden target jumps without asking, or
// where declining the prompt changes the tree.
#[test]
#[serial]
fn interactive_goto_invisible_confirm_n_keeps_position() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("goton"), &root, 100, 30);

    // Fold T002, then move to T003 and fold it too, hiding T001 entirely.
    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    sleep_ms(400);
    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    let folded = session.wait_for("▸ TASK-T003", Duration::from_secs(3));
    assert_has_line(&folded, "├── [ ] ▸ TASK-T002: Left branch");
    assert_has_line(&folded, "└── [ ] ▸ TASK-T003: Right branch");
    assert_no_line(&folded, "[ ] TASK-T001: Shared prerequisite");

    session.send_key("g");
    sleep_ms(400);
    session.send("TASK-T001");
    sleep_ms(200);
    session.send_key("Enter");
    let confirm = session.wait_for(
        "TASK-T001 is not visible. Expand and jump? [Y/n]",
        Duration::from_secs(3),
    );
    assert!(
        confirm.contains("TASK-T001 is not visible. Expand and jump? [Y/n]"),
        "expected the goto confirm prompt; screen:\n{confirm}"
    );

    session.send_key("n");
    let after = session.wait_gone("Expand and jump?", Duration::from_secs(3));
    assert_has_line(&after, "├── [ ] ▸ TASK-T002: Left branch");
    assert_has_line(&after, "└── [ ] ▸ TASK-T003: Right branch");
    assert_no_line(&after, "[ ] TASK-T001: Shared prerequisite");
    assert_has_line(&after, KEYMAP);
}

// Prevents a regression where confirming the goto prompt fails to expand the
// target and land the cursor on it.
#[test]
#[serial]
fn interactive_goto_invisible_confirm_y_expands_and_lands() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("gotoy"), &root, 100, 30);

    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    sleep_ms(400);
    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    session.wait_for("▸ TASK-T003", Duration::from_secs(3));

    session.send_key("g");
    sleep_ms(400);
    session.send("TASK-T001");
    sleep_ms(200);
    session.send_key("Enter");
    session.wait_for("Expand and jump? [Y/n]", Duration::from_secs(3));

    session.send_key("y");
    let screen = session.wait_for_line("Shared prerequisite", Duration::from_secs(3));
    assert_has_line(&screen, "├── [ ] TASK-T002: Left branch");
    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "└── [ ] ▸ TASK-T003: Right branch");

    session.send_key("Enter");
    let popup = session.wait_for("┌ TASK-T001 · Shared prerequisite ─", Duration::from_secs(3));
    assert!(
        popup.contains("┌ TASK-T001 · Shared prerequisite ─"),
        "cursor must land on TASK-T001; screen:\n{popup}"
    );
}

// Prevents a regression where the [Y/n] prompt does not treat Enter as the
// default affirmative choice.
#[test]
#[serial]
fn interactive_goto_invisible_enter_uses_default_yes() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("gotoenter"), &root, 100, 30);

    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    sleep_ms(400);
    session.send_key("j");
    sleep_ms(300);
    session.send_key("h");
    session.wait_for("▸ TASK-T003", Duration::from_secs(3));

    session.send_key("g");
    sleep_ms(400);
    session.send("TASK-T001");
    sleep_ms(200);
    session.send_key("Enter");
    session.wait_for("Expand and jump? [Y/n]", Duration::from_secs(3));

    session.send_key("Enter");
    let screen = session.wait_for_line("Shared prerequisite", Duration::from_secs(3));
    assert_has_line(&screen, "├── [ ] TASK-T002: Left branch");
    assert_has_line(&screen, "│   └── [ ] TASK-T001: Shared prerequisite");
    assert_has_line(&screen, "└── [ ] ▸ TASK-T003: Right branch");
}

// Prevents a regression where goto of an unknown ID leaves no diagnostic.
#[test]
#[serial]
fn interactive_goto_unknown_reports_not_found() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("gotounknown"), &root, 100, 30);

    session.send_key("g");
    sleep_ms(400);
    session.send("TASK-T999");
    sleep_ms(200);
    session.send_key("Enter");
    let screen = session.wait_for("task TASK-T999 not found", Duration::from_secs(3));

    assert_has_line(&screen, "task TASK-T999 not found");
    assert_has_line(&screen, "[ ] TASK-T004: Tree root");
}

// Prevents a regression where `b`/`e` skip the wrong rows or crash at the
// sibling boundaries.
#[test]
#[serial]
fn interactive_b_e_jump_between_siblings() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("siblings"), &root, 100, 30);

    session.send_key("j");
    let t002 = session.wait_for_line("Left branch", Duration::from_secs(3));
    assert_has_line(&t002, KEYMAP);

    session.send_key("e");
    session.wait_for_line("Right branch", Duration::from_secs(3));

    // A second `e` at the last sibling is a no-op, not a crash.
    session.send_key("e");
    sleep_ms(600);
    let after_e = session.capture();
    assert_has_line(&after_e, "Right branch");
    assert_has_line(&after_e, KEYMAP);

    session.send_key("b");
    let back = session.wait_for_line("Left branch", Duration::from_secs(3));
    assert_has_line(&back, KEYMAP);
}

// Prevents a regression where `q` does not exit the TUI or exits non-zero.
#[test]
#[serial]
fn interactive_q_exits_with_zero_status() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("exitq"), &root, 100, 30);

    session.send_key("q");
    sleep_ms(600);
    session.send("echo DOW_EXIT:$?");
    session.send_key("Enter");
    let screen = session.wait_for("DOW_EXIT:0", Duration::from_secs(5));

    assert!(
        screen.contains("DOW_EXIT:0"),
        "q must exit with status 0; screen:\n{screen}"
    );
}

// Prevents a regression where ctrl+c is swallowed by the TUI instead of exiting.
#[test]
#[serial]
fn interactive_ctrl_c_exits() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("exitctrlc"), &root, 100, 30);

    session.send_key("C-c");
    sleep_ms(600);
    session.send("echo DOW_EXIT:$?");
    session.send_key("Enter");
    let screen = session.wait_for("DOW_EXIT:0", Duration::from_secs(5));

    assert!(
        screen.contains("DOW_EXIT:0"),
        "ctrl+c must exit with status 0; screen:\n{screen}"
    );
}

// Prevents a regression where closing the details popup with `q` also quits the
// whole program (required: first q closes the popup, second q exits).
#[test]
#[serial]
fn interactive_popup_q_closes_without_exiting() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("popupq"), &root, 100, 30);

    session.send_key("Enter");
    session.wait_for("┌ TASK-T004 · Tree root ─", Duration::from_secs(3));

    session.send_key("q");
    let tree = session.wait_gone("┌ TASK-T004", Duration::from_secs(3));
    assert_has_line(&tree, "[ ] TASK-T004: Tree root");
    assert_has_line(&tree, KEYMAP);

    session.send_key("q");
    sleep_ms(600);
    session.send("echo POPUP_EXIT:$?");
    session.send_key("Enter");
    let screen = session.wait_for("POPUP_EXIT:0", Duration::from_secs(5));
    assert!(
        screen.contains("POPUP_EXIT:0"),
        "second q must exit with status 0; screen:\n{screen}"
    );
}

// Prevents a regression where the details popup omits sections or the merged
// info line.
#[test]
#[serial]
fn interactive_popup_shows_all_detail_sections() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("popupdetails"), &root, 100, 30);

    session.send_key("Enter");
    let popup = session.wait_for("┌ TASK-T004 · Tree root ─", Duration::from_secs(3));

    for needle in [
        "feat · pending · P1 · complexity S · parallel no",
        "depends_on",
        "· TASK-T002",
        "· TASK-T003",
        "files",
        "└── src/",
        "└── x.rs",
        "test",
        "(none)",
        "done_when",
        "· done",
        "refs",
        "· test",
        "file: task_2026-12-03_1.md",
    ] {
        assert!(
            popup.contains(needle),
            "popup is missing {needle:?}; screen:\n{popup}"
        );
    }
}

// Prevents a regression where scrolling a tall popup removes the task title
// or clamps content before the final detail lines are reachable.
#[test]
#[serial]
fn interactive_short_terminal_popup_scrolls_without_clamp_marker() {
    let (_dir, root) = setup_fixture();
    let session = TmuxSession::launch(&unique_session("shortpopup"), &root, 80, 18);

    session.send_key("Enter");
    let before = session.wait_for("┌ TASK-T004 · Tree root ─", Duration::from_secs(3));
    assert!(
        !before.contains('…') && !before.to_lowercase().contains("more"),
        "short-terminal popup must not show a clamp marker; screen:\n{before}"
    );

    session.send_key("j");
    let after = session.wait_gone(
        "feat · pending · P1 · complexity S · parallel no",
        Duration::from_secs(3),
    );
    assert!(
        after.contains("┌ TASK-T004 · Tree root ─"),
        "popup title must remain pinned while the body scrolls; screen:\n{after}"
    );
    assert!(
        !after.contains('…') && !after.to_lowercase().contains("more"),
        "scrolled popup must not show a clamp marker; screen:\n{after}"
    );

    for _ in 0..20 {
        session.send_key("j");
    }
    let bottom = session.wait_for("file: task_2026-12-03_1.md", Duration::from_secs(3));
    assert!(
        bottom.contains("┌ TASK-T004 · Tree root ─"),
        "popup title must remain pinned at the final body lines; screen:\n{bottom}"
    );
}
