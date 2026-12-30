// Full-screen TUI rendering for `dow task tree -i`.
//
// Owns the terminal through crossterm: alternate screen, cursor hidden,
// buffered writes, and per-cell painting — no frame smearing at any
// geometry. The tree area scrolls around the cursor; the bottom bar is
// pinned (full cursor-task title + key hints). The detail popup overlays
// the frame with every TaskDetail field laid out one item per line.
//
// Related Docs:
// - [Interactive state machine](task_tree_interactive.rs)

use super::task_tree_interactive::Row;
use crate::core::task::TaskDetail;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    execute, queue,
    style::{Attribute, Print, SetAttribute},
    terminal::{self, Clear, ClearType},
};
use std::collections::HashMap;
use std::io::Write;

/// Minimum usable terminal width. Below this the interactive mode refuses
/// to start rather than render garbage.
pub const MIN_WIDTH: usize = 40;

/// The pinned bottom bar: key hints. The line above it shows the cursor
/// task's full title (tree rows truncate titles; the bar never does).
pub const HINT: &str = "j/k move  b/e sibling  h/l fold  g goto  enter details  q quit";

/// One buffered frame: each line is pre-styled text plus whether it is
/// the cursor row (rendered reverse-video).
pub struct Frame {
    pub lines: Vec<(String, bool)>,
}

/// Enter full-screen mode: alternate screen, hidden cursor.
pub fn enter<W: Write>(out: &mut W) -> std::io::Result<()> {
    execute!(out, terminal::EnterAlternateScreen)?;
    execute!(out, Hide)?;
    Ok(())
}

/// Leave full-screen mode. MUST run on every exit path, including panics
/// handled by the caller — the alternate screen restores the scrollback.
pub fn leave<W: Write>(out: &mut W) -> std::io::Result<()> {
    execute!(out, Show)?;
    execute!(out, terminal::LeaveAlternateScreen)?;
    Ok(())
}

/// Current terminal size (width, height). Falls back to 80×24 when the
/// size cannot be queried.
pub fn size() -> (usize, usize) {
    terminal::size()
        .map(|(cols, rows)| (usize::from(cols), usize::from(rows)))
        .unwrap_or((80, 24))
}

/// Compose the visible frame for the given geometry. `height` is the
/// full terminal height; the bottom bar contains the wrapped full title
/// followed by the pinned hint line, and the remaining rows show the tree.
pub fn render_frame(
    rows: &[Row],
    cursor: usize,
    tasks: &HashMap<&str, &TaskDetail>,
    width: usize,
    height: usize,
) -> Frame {
    let cursor_task = rows
        .get(cursor)
        .and_then(|r| tasks.get(r.task_id.as_str()))
        .map(|t| t.title.as_str())
        .unwrap_or("");
    let title_lines = wrap_lines(cursor_task, width.saturating_add(1), "", "");
    let tree_height = height.saturating_sub(title_lines.len() + 1).max(1);
    let (start, end) = window(rows.len(), cursor, tree_height);

    let mut lines = Vec::with_capacity(tree_height + title_lines.len() + 1);
    for (i, row) in rows[start..end].iter().enumerate() {
        let absolute = start + i;
        let is_cursor = absolute == cursor;
        lines.push((row_text(row, tasks.get(row.task_id.as_str()), width, is_cursor), is_cursor));
    }
    // Pad the tree area up to the pinned bar.
    while lines.len() < tree_height {
        lines.push((String::new(), false));
    }

    // Bottom bar: full wrapped title of the cursor task, then the hint line.
    lines.extend(title_lines.into_iter().map(|line| (line, false)));
    lines.push((truncate(HINT, width), false));

    Frame { lines }
}

/// Paint a frame into the terminal buffer, then flush. Repositions to the
/// home cell first; every cell of every line is written or cleared, so
/// stale content never survives a resize or shrink.
pub fn draw<W: Write>(out: &mut W, frame: &Frame) -> std::io::Result<()> {
    queue!(out, MoveTo(0, 0))?;
    // Printing a newline on the last screen row scrolls the terminal and
    // shifts the whole frame up — so every line except the last ends
    // with \r\n and the final line is terminated by nothing.
    let last = frame.lines.len().saturating_sub(1);
    for (i, (text, is_cursor)) in frame.lines.iter().enumerate() {
        if *is_cursor {
            queue!(out, SetAttribute(Attribute::Reverse))?;
        }
        if text.is_empty() {
            queue!(out, Print(" "))?;
        } else {
            queue!(out, Print(text))?;
        }
        if *is_cursor {
            queue!(out, SetAttribute(Attribute::Reset))?;
        }
        queue!(out, Clear(ClearType::UntilNewLine))?;
        if i < last {
            queue!(out, Print("\r\n"))?;
        }
    }
    out.flush()?;
    Ok(())
}

/// Sliding window over the rows that keeps `cursor` visible.
fn window(len: usize, cursor: usize, height: usize) -> (usize, usize) {
    if len <= height {
        return (0, len);
    }
    let start = cursor.saturating_sub(height / 2).min(len - height);
    (start, start + height)
}

/// One row's text. Titles truncate at the terminal width with an
/// ellipsis; markers (fold/cycle/reference) ride at the line end.
fn row_text(
    row: &Row,
    task: Option<&&TaskDetail>,
    width: usize,
    is_cursor: bool,
) -> String {
    let _ = is_cursor; // cursor styling happens in draw(), via the flag
    let mut text = String::new();
    text.push_str(&row.prefix);

    if row.missing {
        text.push_str(&format!("{} (missing)", row.task_id));
        return text;
    }

    let marker = if task.map(|t| t.status == "done").unwrap_or(false) {
        "[x] "
    } else {
        "[ ] "
    };
    text.push_str(marker);
    if row.folded {
        text.push_str("▸ ");
    }
    text.push_str(&row.task_id);
    if let Some(task) = task {
        text.push_str(": ");
        let used = console_width(&text) + 1;
        let budget = width.saturating_sub(used);
        let title = task.title.as_str();
        if console_width(title) > budget {
            let cut = truncate(title, budget.saturating_sub(1));
            text.push_str(&cut);
        } else {
            text.push_str(title);
        }
    }
    if row.cycle {
        text.push_str(" ⟲");
    } else if row.reference {
        text.push_str(" ↑");
    }
    text
}

/// Display width of a string, CJK-aware.
fn console_width(s: &str) -> usize {
    console::measure_text_width(s)
}

/// Truncate to a display width with an ellipsis.
fn truncate(s: &str, width: usize) -> String {
    if console_width(s) <= width {
        return s.to_string();
    }
    console::truncate_str(s, width.saturating_sub(1), "…").to_string()
}

/// The detail popup for the focused task, laid out per the agreed
/// design: short scalar fields merged onto one line, list fields one
/// item per line, and files as a merged directory tree with
/// directories sorted before files. Only this task's own files appear.
pub fn popup_lines(task: &TaskDetail, width: usize, _height: usize) -> Vec<String> {
    let inner = width.saturating_sub(4).max(20);
    let mut body: Vec<String> = Vec::new();

    // Merged short fields.
    let scalars = format!(
        "{} · {} · {} · complexity {} · parallel {}",
        task.r#type,
        task.status,
        task.priority,
        task.complexity,
        if task.parallel { "yes" } else { "no" },
    );
    body.extend(wrap_lines(&scalars, inner, "", ""));

    // depends_on: one per line.
    if !task.depends_on.is_empty() {
        body.push(String::new());
        body.push("depends_on".to_string());
        for dep in &task.depends_on {
            body.push(format!("  · {dep}"));
        }
    }

    // files: merged directory tree, create and modify as two roots.
    body.push(String::new());
    body.push("files".to_string());
    if task.files.create.is_empty() && task.files.modify.is_empty() {
        body.push("  (none)".to_string());
    }
    if !task.files.create.is_empty() {
        body.push("  create".to_string());
        for line in file_tree(&task.files.create, inner, 2) {
            body.push(line);
        }
    }
    if !task.files.modify.is_empty() {
        body.push("  modify".to_string());
        for line in file_tree(&task.files.modify, inner, 2) {
            body.push(line);
        }
    }

    // test: one per line.
    body.push(String::new());
    body.push("test".to_string());
    if task.test.is_empty() {
        body.push("  (none)".to_string());
    } else {
        for t in &task.test {
            body.extend(wrap_lines(t, inner, "  · ", "    "));
        }
    }

    // done_when: one per line.
    body.push(String::new());
    body.push("done_when".to_string());
    if task.done_when.is_empty() {
        body.push("  (none)".to_string());
    } else {
        for d in &task.done_when {
            body.extend(wrap_lines(d, inner, "  · ", "    "));
        }
    }

    // refs: one per line.
    body.push(String::new());
    body.push("refs".to_string());
    if task.refs.is_empty() {
        body.push("  (none)".to_string());
    } else {
        for r in &task.refs {
            body.extend(wrap_lines(r, inner, "  · ", "    "));
        }
    }

    // Source file, last.
    body.push(String::new());
    body.push(format!("file: {}", task.file));

    // No clamping here: the full body is emitted, and draw_popup windows
    // it against the screen with the scroll offset, so every line is
    // reachable via j/k. A clamp would hide lines behind a marker that
    // scrolling can never reveal.

    // Border box.
    let title_col = format!(" {} · {} ", task.id, task.title);
    let title_col = truncate(&title_col, inner.saturating_sub(3));
    let bar = "─".repeat(inner.saturating_sub(console_width(&title_col)));
    let mut out = vec![format!("┌{title_col}{bar}┐")];
    for line in &body {
        let pad = inner.saturating_sub(console_width(line));
        out.push(format!("│{line}{}│", " ".repeat(pad)));
    }
    out.push(format!("└{}┘", "─".repeat(inner)));
    out
}

/// Render a file list as a directory tree: shared directory prefixes
/// collapse into single nodes; directories sort before files at each
/// level (Zed git panel style). Indentation starts at `base_indent`.
fn file_tree(paths: &[String], _width: usize, base_indent: usize) -> Vec<String> {
    #[derive(Debug)]
    struct Node {
        name: String,
        is_dir: bool,
        children: Vec<Node>,
    }

    fn insert(node: &mut Node, parts: &[&str]) {
        if parts.is_empty() {
            return;
        }
        let (head, tail) = (parts[0], &parts[1..]);
        let is_dir = !tail.is_empty();
        if let Some(child) = node.children.iter_mut().find(|c| c.name == head && c.is_dir == is_dir)
        {
            insert(child, tail);
        } else {
            let mut child = Node {
                name: head.to_string(),
                is_dir,
                children: Vec::new(),
            };
            insert(&mut child, tail);
            node.children.push(child);
        }
    }

    fn render(node: &Node, prefix: &str, out: &mut Vec<String>, base_indent: usize) {
        // Directories first (stable by name), then files.
        let mut dirs: Vec<&Node> = node
            .children
            .iter()
            .filter(|c| c.is_dir)
            .collect();
        let mut files: Vec<&Node> = node
            .children
            .iter()
            .filter(|c| !c.is_dir)
            .collect();
        dirs.sort_by(|a, b| a.name.cmp(&b.name));
        files.sort_by(|a, b| a.name.cmp(&b.name));

        let total = dirs.len() + files.len();
        for (i, child) in dirs.iter().chain(files.iter()).enumerate() {
            let is_last = i + 1 == total;
            let connector = if is_last { "└── " } else { "├── " };
            let label = if child.is_dir {
                format!("{}/", child.name)
            } else {
                child.name.clone()
            };
            out.push(format!("{}{}{}", prefix, connector, label));
            let child_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
            render(child, &child_prefix, out, base_indent);
        }
    }

    let mut root = Node {
        name: String::new(),
        is_dir: true,
        children: Vec::new(),
    };
    for p in paths {
        let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
        insert(&mut root, &parts);
    }
    let mut out = Vec::new();
    let indent = " ".repeat(base_indent);
    render(&root, &indent, &mut out, base_indent);
    out
}

/// Wrap by display width, returning each physical line separately so
/// the caller borders each line independently. The first line gets
/// `first_prefix`; continuation lines get `cont_prefix`. Greedy word
/// wrap; a single token longer than the budget is hard-cut (paths and
/// IDs are single tokens, words usually are not).
fn wrap_lines(text: &str, width: usize, first_prefix: &str, cont_prefix: &str) -> Vec<String> {
    // Reserve one column of breathing room before the right border.
    let budget = width.saturating_sub(1);

    let mut out: Vec<String> = Vec::new();
    let mut line = String::from(first_prefix);
    let mut line_width = console_width(first_prefix);

    for word in text.split(' ') {
        // No extra separator when the line still ends with the prefix's
        // trailing space — otherwise "· " + " word" doubles the gap.
        let glued = line.ends_with(' ') || line.is_empty();
        let candidate =
            if glued { format!("{line}{word}") } else { format!("{line} {word}") };
        let candidate_width = line_width
            + if glued { 0 } else { 1 }
            + console_width(word);
        if candidate_width <= budget {
            line = candidate;
            line_width = candidate_width;
            continue;
        }
        // This word does not fit: flush the current line, start fresh.
        if !line.trim().is_empty() || line_width > 0 {
            out.push(line);
        }
        line = String::from(cont_prefix);
        line_width = console_width(cont_prefix);
        // The word itself may exceed the budget: hard-cut it.
        let mut rest: &str = word;
        while console_width(rest) + line_width > budget && !rest.is_empty() {
            let avail = budget.saturating_sub(line_width);
            if avail == 0 {
                out.push(line);
                line = String::from(cont_prefix);
                line_width = console_width(cont_prefix);
                continue;
            }
            let mut end = rest.len();
            while console_width(&rest[..end]) > avail && end > 0 {
                end = rest
                    .char_indices()
                    .rev()
                    .find(|(i, _)| *i < end)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
            }
            out.push(format!("{line}{}", &rest[..end]));
            line = String::from(cont_prefix);
            line_width = console_width(cont_prefix);
            rest = &rest[end..];
        }
        line = format!("{line}{rest}");
        line_width = console_width(&line);
    }
    if !line.is_empty() {
        out.push(line);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// Paint the popup centered on the frame, scrolling by `offset`.
pub fn draw_popup<W: Write>(
    out: &mut W,
    popup: &[String],
    offset: usize,
    width: usize,
    height: usize,
) -> std::io::Result<()> {
    // Blank the frame first. The same no-scroll rule applies: the last
    // cleared line gets no newline.
    queue!(out, MoveTo(0, 0))?;
    for i in 0..height {
        queue!(out, Clear(ClearType::UntilNewLine))?;
        if i + 1 < height {
            queue!(out, Print("\r\n"))?;
        }
    }
    // Popup box geometry: centered. popup_lines composes every row at
    // exactly `inner + 2` display columns (border + inner + border),
    // where inner = width - 4; no secondary truncation here.
    let inner = width.saturating_sub(4).max(20);
    let box_w = inner + 2;
    let box_h = (popup.len()).min(height.saturating_sub(2).max(5));
    let x = (width.saturating_sub(box_w)) / 2;
    let y = (height.saturating_sub(box_h)) / 2;

    let body_end = popup.len().saturating_sub(1);
    for i in 0..box_h {
        let line = if i == 0 {
            popup.first().cloned().unwrap_or_default()
        } else if i + 1 == box_h {
            popup.last().cloned().unwrap_or_default()
        } else {
            let body_index = offset + i;
            if body_index < body_end {
                popup.get(body_index).cloned().unwrap_or_default()
            } else {
                String::new()
            }
        };
        queue!(out, MoveTo(x as u16, (y + i) as u16))?;
        queue!(out, Print(line))?;
    }
    out.flush()?;
    Ok(())
}
