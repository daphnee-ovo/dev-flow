// Related Docs:
// - [CLAUDE.md - Task File Format](../../../CLAUDE.md)

use crate::cli::{
    TaskCommands, TaskCreateArgs, TaskListArgs, TaskRemoveArgs, TaskReopenArgs, TaskTreeArgs,
    TaskUpdateArgs,
};
use crate::core::collections::compact_file_list;
use crate::core::input_validation::{invalid_json_error, ValidationErrors};
use crate::core::task::{
    all_task_files_including_done, is_test_command, parse_task_detail, report_task_issues,
    resolve_task_dir, strip_test_prefix, validate_task_create_map, write_task_batch, TaskDetail,
    TaskFiles, TaskInput, TaskUpdateInput,
};
use crate::core::test_execution::{TestOutcome, TestProgress};
use crate::core::{item_id, reference_spec};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::{self, Read as _, Write as _};

// ─── Data Structures ─────────────────────────────────────────────────────────

#[derive(Serialize)]
struct TaskListItem {
    id: String,
    title: String,
    r#type: String,
    priority: String,
    status: String,
    file: String,
}

#[derive(Serialize)]
struct TaskShowOutput {
    id: String,
    title: String,
    r#type: String,
    priority: String,
    status: String,
    refs: Vec<String>,
    complexity: String,
    depends_on: Vec<String>,
    parallel: bool,
    done_when: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<TaskFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    test: Option<Vec<String>>,
}

// ─── Brace Expansion ─────────────────────────────────────────────────────────

// ─── Entry Point ─────────────────────────────────────────────────────────────

pub fn run(command: TaskCommands, human: bool) -> Result<i32, DowError> {
    match command {
        TaskCommands::Create(args) => create(args, human),
        TaskCommands::Update(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            update(args)
        }
        TaskCommands::Remove(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            remove(args, human)
        }
        TaskCommands::List(args) => list(args, human),
        TaskCommands::Tree(args) => tree(args),
        TaskCommands::Show {
            ids,
            verbose,
            fields,
        } => crate::commands::show::run(ids, Some(item_id::ItemKind::Task), human, verbose, fields),
        TaskCommands::Done { ids, verbose } => {
            let ids: Vec<String> = ids.iter().map(|id| item_id::normalize_full(id)).collect();
            done_multi(&ids, verbose)
        }
        TaskCommands::Reopen(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            reopen(args, human)
        }
        TaskCommands::Schema => schema(human),
    }
}

// ─── Create ──────────────────────────────────────────────────────────────────

fn create(args: TaskCreateArgs, _human: bool) -> Result<i32, DowError> {
    let tasks = resolve_create_input(args)?;
    if tasks.is_empty() {
        return Err(DowError::new(
            "no task input provided; use CLI options (--title, --type, --priority, --refs, --files, --depends-on, --complexity, --done-when) or pipe a task JSON object/array to stdin",
            2,
        ));
    }

    let created_ids = write_task_batch(&tasks)?;
    for id in &created_ids {
        println!("{}", id);
    }
    Ok(0)
}

fn resolve_create_input(args: TaskCreateArgs) -> Result<Vec<TaskInput>, DowError> {
    let contract = reference_spec::task();
    let cli_input = args.into_input();
    let stdin_data = if cli_input.is_empty() {
        read_stdin_if_available()
    } else {
        None
    };
    if stdin_data.is_some() && !cli_input.is_empty() {
        return Err(DowError::new(
            "cannot combine task CLI options with stdin JSON; use one input source",
            2,
        ));
    }

    let mut errors = ValidationErrors::default();
    let mut tasks = Vec::new();

    if let Some(data) = stdin_data {
        let value: Value = serde_json::from_str(&data).map_err(|error| {
            invalid_json_error(
                "task create stdin",
                &error,
                "expected one task object or an array of task objects; run 'dow task schema' for the required fields",
            )
        })?;
        let objects: Vec<(String, serde_json::Map<String, Value>)> = match value {
            Value::Object(object) => vec![(String::new(), object)],
            Value::Array(items) => {
                if items.is_empty() {
                    errors.push("input: expected a non-empty JSON array".to_string());
                }
                let mut out = Vec::new();
                for (index, item) in items.into_iter().enumerate() {
                    match item {
                        Value::Object(object) => out.push((format!("[{}]", index), object)),
                        _ => errors.push(format!("[{}]: expected an object", index)),
                    }
                }
                out
            }
            _ => {
                errors.push("input: expected a JSON object or an array of JSON objects");
                Vec::new()
            }
        };

        for (path, object) in objects {
            let before = errors.len();
            let (input, conversion_issues) =
                contract.input_from_json(&object, reference_spec::EntryPoint::Create);
            report_task_issues(&contract, &path, &input, &conversion_issues, &mut errors);
            let task = validate_task_create_map(&path, &input, &mut errors);
            if errors.len() == before {
                if let Some(task) = task {
                    tasks.push(task);
                }
            }
        }
    } else if !cli_input.is_empty() {
        if let Some(task) = validate_task_create_map("", &cli_input, &mut errors) {
            tasks.push(task);
        }
    }

    errors.finish(
        "task create",
        "run 'dow task schema' for the complete field contract, or pipe a JSON object with the required fields to stdin",
    )?;
    Ok(tasks)
}

fn read_stdin_if_available() -> Option<String> {
    use std::io::IsTerminal;

    // If stdin is a terminal (interactive), no piped data
    if io::stdin().is_terminal() {
        return None;
    }

    let mut buf = String::new();
    io::stdin().read_to_string(&mut buf).ok()?;
    if buf.trim().is_empty() {
        None
    } else {
        Some(buf)
    }
}

// ─── Update ─────────────────────────────────────────────────────────────────

fn update(args: TaskUpdateArgs) -> Result<i32, DowError> {
    let id = args.id.clone();
    let input = resolve_update_input(args)?;
    crate::core::task::update_task(&id, input)?;
    Ok(0)
}

fn resolve_update_input(args: TaskUpdateArgs) -> Result<TaskUpdateInput, DowError> {
    let contract = reference_spec::task();
    let cli_input = args.into_input();
    let stdin_data = if cli_input.is_empty() {
        read_stdin_if_available()
    } else {
        None
    };
    if stdin_data.is_some() && !cli_input.is_empty() {
        return Err(DowError::new(
            "cannot combine task update CLI options with stdin JSON; use one input source",
            2,
        ));
    }

    let mut errors = ValidationErrors::default();
    let input = if let Some(data) = stdin_data {
        let value: Value = serde_json::from_str(&data).map_err(|error| {
            invalid_json_error(
                "task update stdin",
                &error,
                "expected one JSON object containing only fields to update",
            )
        })?;
        match value {
            Value::Object(object) => {
                let (input, issues) =
                    contract.input_from_json(&object, reference_spec::EntryPoint::Update);
                report_task_issues(&contract, "", &input, &issues, &mut errors);
                input
            }
            _ => {
                errors.push("input: expected a JSON object");
                reference_spec::InputMap::new()
            }
        }
    } else {
        cli_input
    };

    crate::core::task::parse_task_update_input(&input, errors)
}

// ─── Remove ─────────────────────────────────────────────────────────────────

fn remove(args: TaskRemoveArgs, human: bool) -> Result<i32, DowError> {
    if let Some(impact) = crate::core::task::remove_task(&args.id, args.confirm.as_deref())? {
        if human {
            println!("[dev-flow] Remove impact for {}", impact.id);
            println!("  title: {}", impact.title);
            if !impact.renumber.is_empty() {
                println!("  renumber:");
                for r in &impact.renumber {
                    println!("    {} → {}", r.from, r.to);
                }
            }
            if !impact.depends_on_updates.is_empty() {
                println!("  depends_on updates: {:?}", impact.depends_on_updates);
            }
            println!("  confirm: {}", impact.command);
        } else {
            output::print_json(&impact);
        }
    }
    Ok(0)
}

// ─── List ────────────────────────────────────────────────────────────────────

fn list(args: TaskListArgs, human: bool) -> Result<i32, DowError> {
    let task_dir = resolve_task_dir()?;
    let all_files = all_task_files_including_done(&task_dir);

    let mut items: Vec<TaskListItem> = Vec::new();

    for path in &all_files {
        let filename = path.file_name().unwrap().to_string_lossy().to_string();
        if let Ok(content) = fs::read_to_string(path) {
            let parsed = parse_all_tasks_in_file(&content, &filename);
            for task in parsed {
                if args.all || task.status == "pending" {
                    items.push(task);
                }
            }
        }
    }

    // Sort by ID
    items.sort_by(|a, b| a.id.cmp(&b.id));

    if human {
        if items.is_empty() {
            println!("[dev-flow] No tasks found");
        } else {
            println!("[dev-flow] Tasks: {}", items.len());
            println!("{}", "━".repeat(40));
            for item in &items {
                let marker = if item.status == "done" { "x" } else { " " };
                println!(
                    "[{}] {} - {} [{}] ({})",
                    marker, item.id, item.title, item.priority, item.r#type
                );
            }
        }
    } else {
        output::print_json(&items);
    }

    Ok(0)
}

// ─── Tree ────────────────────────────────────────────────────────────────────

/// Depth value meaning "expand every level".
const TREE_UNLIMITED: usize = usize::MAX;

struct TreeState<'a> {
    tasks: std::collections::HashMap<&'a str, &'a TaskDetail>,
    printed: std::collections::HashSet<String>,
    path: Vec<String>,
    verbose: bool,
    exclude_done: bool,
    max_depth: usize,
}

fn tree(args: TaskTreeArgs) -> Result<i32, DowError> {
    let doc_root = crate::core::doc_root::resolve(crate::core::DOC_DIR);
    if !doc_root.join("STATUS.yaml").exists() {
        return Err(DowError::new("no .dev-doc found (run `dow init` first)", 1));
    }

    if let Some(parsed) = item_id::parse(&args.id) {
        if parsed.kind == item_id::ItemKind::Issue {
            return Err(DowError::new(
                format!(
                    "{} is an issue ID; `dow task tree` only accepts task IDs",
                    args.id
                ),
                2,
            ));
        }
    }

    let details = crate::core::task::get_all_task_details(&doc_root)?;
    let tasks: std::collections::HashMap<&str, &TaskDetail> =
        details.iter().map(|t| (t.id.as_str(), t)).collect();

    let root_id = item_id::normalize_full(&args.id);
    let root = tasks
        .get(root_id.as_str())
        .copied()
        .ok_or_else(|| DowError::new(format!("task {} not found", root_id), 1))?;

    let mut state = TreeState {
        tasks,
        printed: std::collections::HashSet::new(),
        path: Vec::new(),
        verbose: args.verbose,
        exclude_done: args.exclude_done,
        max_depth: args.depth.unwrap_or(TREE_UNLIMITED),
    };

    let mut out = String::new();
    if !state.is_filtered_out(root) {
        state.printed.insert(root.id.clone());
        state.path.push(root.id.clone());
        out.push_str(&state.label(root, None));
        out.push('\n');
        state.render_children(root, 0, "", &mut out);
        state.path.pop();
    }
    print!("{}", out);
    Ok(0)
}

impl TreeState<'_> {
    fn is_filtered_out(&self, task: &TaskDetail) -> bool {
        self.exclude_done && task.status == "done"
    }

    /// Render one node's text without its connector prefix.
    fn label(&self, task: &TaskDetail, suffix: Option<&str>) -> String {
        let mut label = String::new();
        if !self.exclude_done {
            label.push_str(if task.status == "done" {
                "[x] "
            } else {
                "[ ] "
            });
        }
        label.push_str(&task.id);
        if self.verbose {
            label.push_str(": ");
            label.push_str(&task.title);
        }
        if let Some(suffix) = suffix {
            label.push(' ');
            label.push_str(suffix);
        }
        label
    }

    fn render_children(&mut self, task: &TaskDetail, depth: usize, prefix: &str, out: &mut String) {
        if depth >= self.max_depth {
            return;
        }

        let children: Vec<&str> = task
            .depends_on
            .iter()
            .map(|id| id.as_str())
            .filter(|id| match self.tasks.get(id) {
                Some(child) => !self.is_filtered_out(child),
                None => true,
            })
            .collect();

        for (index, child_id) in children.iter().enumerate() {
            let is_last = index + 1 == children.len();
            out.push_str(prefix);
            out.push_str(if is_last { "└── " } else { "├── " });
            let child_prefix = format!("{}{}", prefix, if is_last { "    " } else { "│   " });

            let Some(child) = self.tasks.get(child_id).copied() else {
                out.push_str(&format!("{} (missing)", child_id));
                out.push('\n');
                continue;
            };

            if self.path.iter().any(|id| id == &child.id) {
                out.push_str(&self.label(child, Some("⟲")));
                out.push('\n');
                continue;
            }

            if self.printed.contains(&child.id) {
                out.push_str(&self.label(child, Some("↑")));
                out.push('\n');
                continue;
            }

            out.push_str(&self.label(child, None));
            out.push('\n');
            self.printed.insert(child.id.clone());
            self.path.push(child.id.clone());
            self.render_children(child, depth + 1, &child_prefix, out);
            self.path.pop();
        }
    }
}

fn parse_all_tasks_in_file(content: &str, filename: &str) -> Vec<TaskListItem> {
    let mut items = Vec::new();
    let lines: Vec<&str> = content.lines().collect();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let (is_done, id, title) = if trimmed.starts_with("- [ ] TASK-T") {
            if let Some(colon_pos) = trimmed[6..].find(':') {
                let id = trimmed[6..6 + colon_pos].to_string();
                let title = trimmed[6 + colon_pos + 1..].trim().to_string();
                (false, id, title)
            } else {
                continue;
            }
        } else if trimmed.starts_with("- [x] TASK-T") {
            if let Some(colon_pos) = trimmed[6..].find(':') {
                let id = trimmed[6..6 + colon_pos].to_string();
                let title = trimmed[6 + colon_pos + 1..].trim().to_string();
                (true, id, title)
            } else {
                continue;
            }
        } else {
            continue;
        };

        // Parse sub-fields
        let mut task_type = String::new();
        let mut priority = String::new();

        for j in (i + 1)..lines.len() {
            let sub = lines[j].trim();
            if sub.starts_with("- [ ]") || sub.starts_with("- [x]") {
                break;
            }
            if sub.starts_with("- type:") {
                task_type = sub.strip_prefix("- type:").unwrap().trim().to_string();
            } else if sub.starts_with("- priority:") {
                priority = sub.strip_prefix("- priority:").unwrap().trim().to_string();
            }
        }

        items.push(TaskListItem {
            id,
            title,
            r#type: task_type,
            priority,
            status: if is_done {
                "done".to_string()
            } else {
                "pending".to_string()
            },
            file: filename.to_string(),
        });
    }

    items
}

// ─── Show ────────────────────────────────────────────────────────────────────

pub(crate) fn show_value(id: &str, include_files: bool) -> Result<Value, DowError> {
    let id = item_id::normalize_full(id);
    let task_dir = resolve_task_dir()?;
    let all_files = all_task_files_including_done(&task_dir);
    let mut found = None;
    for path in &all_files {
        let filename = path.file_name().unwrap().to_string_lossy().to_string();
        if let Ok(content) = fs::read_to_string(path) {
            if let Some(detail) = parse_task_detail(&content, &id, &filename)? {
                found = Some(detail);
                break;
            }
        }
    }

    let detail = found.ok_or_else(|| DowError::new(format!("task {} not found", id), 1))?;
    let shown = TaskShowOutput {
        id: detail.id,
        title: detail.title,
        r#type: detail.r#type,
        priority: detail.priority,
        status: detail.status,
        refs: detail.refs,
        complexity: detail.complexity,
        depends_on: detail.depends_on,
        parallel: detail.parallel,
        done_when: detail.done_when,
        files: include_files.then(|| compact_task_files(detail.files)),
        test: include_files.then(|| compact_test_list(detail.test)),
    };

    serde_json::to_value(shown)
        .map_err(|error| DowError::new(format!("failed to serialize task {}: {}", id, error), 1))
}

fn compact_task_files(files: TaskFiles) -> TaskFiles {
    TaskFiles {
        create: compact_file_list(files.create),
        modify: compact_file_list(files.modify),
    }
}

/// Compact a `test` list for display, preserving entry order.
/// Consecutive file-path entries are brace-compacted together; command
/// entries are shown verbatim.
fn compact_test_list(items: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut run: Vec<String> = Vec::new();

    fn flush(run: &mut Vec<String>, out: &mut Vec<String>) {
        if !run.is_empty() {
            out.extend(compact_file_list(std::mem::take(run)));
        }
    }

    for item in items {
        if is_test_command(&item) {
            flush(&mut run, &mut out);
            out.push(item);
        } else {
            run.push(strip_test_prefix(&item).to_string());
        }
    }
    flush(&mut run, &mut out);
    out
}

// ─── Done ────────────────────────────────────────────────────────────────────

fn done_multi(ids: &[String], verbose: bool) -> Result<i32, DowError> {
    if ids.is_empty() {
        return Err(DowError::new("dow task done requires at least one ID", 2));
    }

    let mut statuses = Vec::with_capacity(ids.len());
    let mut had_tests = false;
    for id in ids {
        let mut output_needs_newline = false;
        let result = crate::core::task::done_single(id, verbose, |progress| {
            print_verbose_test_progress(id, &mut output_needs_newline, progress)
        })?;
        had_tests |= result.has_tests;
        if let Some(issue_id) = &result.closed_issue {
            println!(
                "[dev-flow] Tests passed; corresponding issue {} was automatically closed.",
                issue_id
            );
        }
        statuses.push((id.as_str(), result.completed));
        if !result.completed {
            if verbose {
                print_task_done_summary(&statuses, had_tests);
            }
            return Ok(result.exit_code);
        }
    }

    if verbose {
        print_task_done_summary(&statuses, had_tests);
    }

    Ok(0)
}

fn print_verbose_test_progress(
    task_id: &str,
    output_needs_newline: &mut bool,
    progress: TestProgress,
) {
    let stdout = io::stdout();
    let mut stdout = stdout.lock();

    match progress {
        TestProgress::Started { label } => {
            if *output_needs_newline {
                let _ = writeln!(stdout);
                *output_needs_newline = false;
            }
            let _ = writeln!(stdout, "[dev-flow] {} {}", task_id, label);
        }
        TestProgress::Output { text } => {
            let _ = stdout.write_all(text.as_bytes());
            *output_needs_newline = !text.ends_with('\n');
        }
        TestProgress::Finished { label, outcome } => {
            if *output_needs_newline {
                let _ = writeln!(stdout);
                *output_needs_newline = false;
            }
            let outcome = match outcome {
                TestOutcome::Pass => "PASS",
                TestOutcome::TestFailed => "FAIL",
                TestOutcome::PreconditionFailed => "PRECONDITION FAILED",
            };
            let _ = writeln!(stdout, "{} {} {}", task_id, label, outcome);
        }
    }

    let _ = stdout.flush();
}

fn print_task_done_summary(statuses: &[(&str, bool)], had_tests: bool) {
    let stdout = io::stdout();
    let mut stdout = stdout.lock();
    if had_tests {
        let _ = writeln!(stdout, "---");
        let completed = statuses
            .iter()
            .filter_map(|(id, completed)| (*completed).then_some(*id))
            .collect::<Vec<_>>();
        let failed = statuses
            .iter()
            .filter_map(|(id, completed)| (!*completed).then_some(*id))
            .collect::<Vec<_>>();
        let mut summary = Vec::with_capacity(2);
        if !completed.is_empty() {
            summary.push(format!("{} completed", completed.join(", ")));
        }
        if !failed.is_empty() {
            summary.push(format!("{} failed", failed.join(", ")));
        }
        let _ = writeln!(stdout, "[dev-flow] {}", summary.join(", "));
    } else {
        let completed = statuses
            .iter()
            .filter_map(|(id, completed)| (*completed).then_some(*id))
            .collect::<Vec<_>>();
        let failed = statuses
            .iter()
            .filter_map(|(id, completed)| (!*completed).then_some(*id))
            .collect::<Vec<_>>();
        if !completed.is_empty() {
            let _ = writeln!(stdout, "[dev-flow] {} completed", completed.join(", "));
        }
        if !failed.is_empty() {
            let _ = writeln!(stdout, "[dev-flow] {} failed", failed.join(", "));
        }
    }
    let _ = stdout.flush();
}

// ─── Reopen ──────────────────────────────────────────────────────────────────

fn reopen(args: TaskReopenArgs, human: bool) -> Result<i32, DowError> {
    if let Some(impact) = crate::core::task::reopen_task(&args.id, args.confirm.as_deref())? {
        if human {
            println!("[dev-flow] Reopen impact for {}", impact.id);
            println!("  title: {}", impact.title);
            println!("  file: {}", impact.file);
            println!(
                "  confirm: dow task reopen {} --confirm {}",
                impact.id, impact.confirm_token
            );
        } else {
            output::print_json(&impact);
        }
    }
    Ok(0)
}

// ─── Schema ──────────────────────────────────────────────────────────────────

fn schema(_human: bool) -> Result<i32, DowError> {
    let mut fields = serde_json::Map::new();
    fields.insert(
        "id".to_string(),
        serde_json::json!({
            "type": "string",
            "pattern": reference_spec::TASK_ID_PATTERN,
            "description": reference_spec::TASK_ID_DESCRIPTION,
        }),
    );
    for field in reference_spec::task_fields() {
        fields.insert(
            field.name.to_string(),
            reference_spec::field_schema_json(field, reference_spec::SchemaStyle::Task),
        );
    }
    let schema = serde_json::json!({ "fields": fields });

    output::print_json(&schema);
    Ok(0)
}

// ─── Helpers ─────────────────────────────────────────────────────────────────
