// Key handling and the interactive event loop for `dow task tree -i`.
//
// Owns the terminal through crossterm: raw mode, alternate screen,
// event-poll loop. Feeds the state machine and draws full-screen frames
// via the renderer. Mediates the UI modes — browse, goto input,
// confirm, and the detail popup overlay. Only `q` and Ctrl+C exit; both
// restore the terminal before returning.
//
// Related Docs:
// - [Interactive state machine](task_tree_interactive.rs)
// - [Renderer](task_tree_view.rs)

use super::task_tree_interactive::{InteractiveTree, JumpOutcome};
use super::task_tree_view::{self, MIN_WIDTH};
use crate::core::task::TaskDetail;
use crossterm::event::{Event, KeyCode, KeyModifiers};
use crossterm::terminal;
use std::collections::HashMap;
use std::io::stdout;

/// The transient UI state layered on top of the tree state machine.
enum Mode {
    Browse,
    /// `g` pressed: collecting an ID on the bottom bar input line.
    Goto(String),
    /// Jump target needs the user's confirmation: "(y/n)".
    Confirm { task_id: String },
    /// Detail popup overlay for the cursor task; scroll offset.
    Details(usize),
}

/// Run the interactive browser. Returns the process exit code.
///
/// Terminal state is restored on every exit path — including the
/// early-return geometry checks — via `leave()` on the way out.
pub fn run(mut tree: InteractiveTree<'_>, tasks: &HashMap<&str, &TaskDetail>) -> i32 {
    let (width, _height) = task_tree_view::size();
    if width < MIN_WIDTH {
        eprintln!(
            "terminal too narrow for --interactive ({} columns; need {})",
            width, MIN_WIDTH
        );
        return 1;
    }

    let mut out = stdout();
    if task_tree_view::enter(&mut out).is_err() {
        return 1;
    }
    if terminal::enable_raw_mode().is_err() {
        let _ = task_tree_view::leave(&mut out);
        return 1;
    }
    // Every path after this point must funnel through `finish`.
    let code = event_loop(&mut tree, tasks, &mut out);
    let _ = terminal::disable_raw_mode();
    let _ = task_tree_view::leave(&mut out);
    code
}

/// The main loop, free of terminal setup/teardown concerns.
fn event_loop(
    tree: &mut InteractiveTree<'_>,
    tasks: &HashMap<&str, &TaskDetail>,
    out: &mut std::io::Stdout,
) -> i32 {
    let mut mode = Mode::Browse;
    let mut status_line = String::new();

    loop {
        let (width, height) = task_tree_view::size();
        if width < MIN_WIDTH {
            return 1; // terminal shrank below usable; quit cleanly
        }

        // ── Draw ─────────────────────────────────────────────────────
        let cursor_task_id = tree
            .rows()
            .get(tree.cursor())
            .map(|r| r.task_id.clone())
            .unwrap_or_default();

        match &mode {
            Mode::Details(offset) => {
                if let Some(task) = tasks.get(cursor_task_id.as_str()) {
                    let popup = task_tree_view::popup_lines(task, width, height);
                    if task_tree_view::draw_popup(out, &popup, *offset, width, height).is_err() {
                        return 1; // terminal went away mid-draw
                    }
                } else {
                    mode = Mode::Browse;
                }
            }
            _ => {
                let rows = tree.rows();
                let mut frame =
                    task_tree_view::render_frame(&rows, tree.cursor(), tasks, width, height);
                apply_mode_footer(&mut frame, &mode, &status_line, width);
                if task_tree_view::draw(out, &frame).is_err() {
                    return 1;
                }
            }
        }

        // ── Read one key event ──────────────────────────────────────
        let key = match crossterm::event::read() {
            Ok(Event::Key(k)) => k,
            Ok(_) => continue,   // resize/mouse events: redraw handled above
            Err(_) => return 1,  // EOF or terminal error: treat as exit
        };
        // KeyRelease events fire on some terminals without raw mode
        // semantics; ignore them so a keypress acts once.
        if key.kind == crossterm::event::KeyEventKind::Release {
            continue;
        }

        // Ctrl+C works in every mode.
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return 0;
        }

        status_line.clear();

        // ── Dispatch ────────────────────────────────────────────────
        match &mut mode {
            Mode::Browse => match key.code {
                KeyCode::Char('q') => return 0,
                KeyCode::Char('j') | KeyCode::Down => {
                    tree.move_cursor(1);
                    tree.settle_cursor();
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    tree.move_cursor(-1);
                    tree.settle_cursor();
                }
                KeyCode::Char('e') => {
                    tree.move_sibling(true);
                    tree.settle_cursor();
                }
                KeyCode::Char('b') => {
                    tree.move_sibling(false);
                    tree.settle_cursor();
                }
                // Fold and unfold are one toggle: h/← folds an expanded
                // node and unfolds a folded one, symmetric with l/→.
                KeyCode::Char('l') | KeyCode::Right | KeyCode::Char('h') | KeyCode::Left => {
                    tree.toggle_fold()
                }
                KeyCode::Char('g') => mode = Mode::Goto(String::new()),
                KeyCode::Enter => {
                    if tasks.contains_key(cursor_task_id.as_str()) {
                        mode = Mode::Details(0);
                    }
                }
                _ => {}
            },
            Mode::Goto(buffer) => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => mode = Mode::Browse,
                KeyCode::Enter => {
                    let outcome = tree.jump_to(buffer);
                    mode = Mode::Browse;
                    match outcome {
                        JumpOutcome::Moved(row) => tree.set_cursor(row),
                        JumpOutcome::Confirm { task_id } => mode = Mode::Confirm { task_id },
                        JumpOutcome::NotFound(id) => status_line = format!("task {id} not found"),
                    }
                }
                KeyCode::Backspace => {
                    buffer.pop();
                    if buffer.is_empty() {
                        mode = Mode::Browse; // empty input cancels goto
                    }
                }
                KeyCode::Char(c) if c.is_ascii_graphic() => buffer.push(c),
                _ => {}
            },
            Mode::Confirm { task_id } => match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let target = task_id.clone();
                    mode = Mode::Browse;
                    if let Some(row) = tree.expand_to(&target) {
                        tree.set_cursor(row);
                        tree.settle_cursor();
                    } else {
                        status_line = format!("task {target} is not reachable from the root");
                    }
                }
                KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q') => {
                    mode = Mode::Browse
                }
                _ => {}
            }
            Mode::Details(offset) => {
                let popup_len = tasks
                    .get(cursor_task_id.as_str())
                    .map(|t| task_tree_view::popup_lines(t, width, height).len())
                    .unwrap_or(0);
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc | KeyCode::Enter => {
                        mode = Mode::Browse
                    }
                    KeyCode::Char('j') | KeyCode::Down => {
                        // The offset may scroll at most until the popup's
                        // last row reaches the window bottom, not beyond.
                        let box_h = popup_len.min(height.saturating_sub(2).max(5));
                        let max_offset = popup_len.saturating_sub(box_h);
                        *offset = (*offset + 1).min(max_offset);
                    }
                    KeyCode::Char('k') | KeyCode::Up => *offset = offset.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }
}

/// Rewrite the bottom bar's hint line for the active mode.
fn apply_mode_footer(
    frame: &mut task_tree_view::Frame,
    mode: &Mode,
    status_line: &str,
    width: usize,
) {
    let Some(hint_index) = frame.lines.len().checked_sub(1) else {
        return;
    };
    let hint = match mode {
        Mode::Browse => {
            if status_line.is_empty() {
                task_tree_view::HINT.to_string()
            } else {
                status_line.to_string()
            }
        }
        Mode::Goto(buffer) => format!("goto: {buffer}_"),
        Mode::Confirm { task_id } => format!("{task_id} is not visible. Expand and jump? [Y/n]"),
        Mode::Details(_) => "enter/esc/q close  j/k scroll".to_string(),
    };
    frame.lines[hint_index].0 = if console::measure_text_width(&hint) > width {
        console::truncate_str(&hint, width.saturating_sub(1), "…").to_string()
    } else {
        hint
    };
}
