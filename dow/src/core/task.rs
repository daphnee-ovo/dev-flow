// Shared task validation, storage, and parsing.

use crate::core::collections::{expand_file_list, parse_inline_list};
use crate::core::input_validation::{
    field_path, object, optional_string_array, unknown_fields, ValidationErrors,
};
use crate::core::{doc_root, item_id, reference_spec};
use crate::error::DowError;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Expand brace expressions for entries classified as file paths.
/// Command entries are left untouched so that shell syntax such as `{a,b}`,
/// `${VAR}` or `$var` survives unchanged.
pub(crate) fn normalize_test_list(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .flat_map(|item| {
            if is_test_command(&item) {
                vec![item]
            } else {
                expand_file_list(vec![item])
            }
        })
        .filter(|item| !item.is_empty())
        .collect()
}

/// Classify one `test` entry as a shell command or a test file path.
///
/// Explicit prefixes win: `cmd:` forces a command and `file:` forces a path
/// (both are stripped before execution). Otherwise an entry is treated as a
/// command when it contains whitespace or shell metacharacters, and as a file
/// path when it looks like a plain path.
pub(crate) fn is_test_command(entry: &str) -> bool {
    let trimmed = entry.trim();
    if trimmed.starts_with("cmd:") {
        return true;
    }
    if trimmed.starts_with("file:") {
        return false;
    }
    // A path with no shell metacharacters is a file even if it has no
    // extension; everything containing whitespace or shell syntax runs as a
    // command.
    !trimmed.is_empty()
        && trimmed
            .chars()
            .any(|c| c.is_whitespace() || "|&;<>$`()*?!~\\\"'".contains(c))
}

/// Strip an explicit `cmd:` / `file:` prefix from a `test` entry.
pub(crate) fn strip_test_prefix(entry: &str) -> &str {
    entry
        .strip_prefix("cmd:")
        .or_else(|| entry.strip_prefix("file:"))
        .unwrap_or(entry)
}

/// Rewrite legacy `files.test` declarations into a top-level `test` block.
/// Returns the rewritten content when at least one entry was migrated.
pub(crate) fn migrate_legacy_test_scope(content: &str) -> Option<String> {
    let lines: Vec<&str> = content.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    let mut changed = false;

    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("  - files:") {
            out.push(line.to_string());
            i += 1;
            let mut entries = Vec::new();
            let mut had_legacy_test = false;
            while i < lines.len() && lines[i].starts_with("      ") {
                let trimmed = lines[i].trim_start();
                if let Some(rest) = trimmed.strip_prefix("test:") {
                    entries = parse_inline_list(rest);
                    had_legacy_test = true;
                    changed = true;
                } else {
                    out.push(lines[i].to_string());
                }
                i += 1;
            }
            if had_legacy_test {
                out.push("  - test:".to_string());
                for entry in &entries {
                    out.push(format!("      - {}", format_test_entry(entry)));
                }
            }
            continue;
        }
        out.push(line.to_string());
        i += 1;
    }

    if !changed {
        return None;
    }
    let mut result = out.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }
    Some(result)
}

/// Whether a task file still declares tests under `files:`.
pub(crate) fn has_legacy_test_scope(content: &str) -> bool {
    migrate_legacy_test_scope(content).is_some()
}

#[derive(Clone)]
pub(crate) struct TaskInput {
    pub(crate) title: String,
    pub(crate) r#type: String,
    pub(crate) priority: String,
    pub(crate) refs: String,
    pub(crate) files_modify: Vec<String>,
    pub(crate) files_create: Vec<String>,
    pub(crate) test: Vec<String>,
    pub(crate) depends_on: Vec<String>,
    pub(crate) parallel: bool,
    pub(crate) complexity: String,
    pub(crate) done_when: Vec<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct TaskFilesInput {
    pub(crate) create: Option<Vec<String>>,
    pub(crate) modify: Option<Vec<String>>,
}

#[derive(Serialize)]
pub(crate) struct TaskDetail {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) r#type: String,
    pub(crate) priority: String,
    pub(crate) status: String,
    pub(crate) refs: String,
    pub(crate) files: TaskFiles,
    pub(crate) test: Vec<String>,
    pub(crate) depends_on: Vec<String>,
    pub(crate) parallel: bool,
    pub(crate) complexity: String,
    pub(crate) done_when: Vec<String>,
    pub(crate) file: String,
}

#[derive(Serialize)]
pub(crate) struct TaskFiles {
    pub(crate) create: Vec<String>,
    pub(crate) modify: Vec<String>,
}

pub(crate) fn write_task_batch(tasks: &[TaskInput]) -> Result<Vec<String>, DowError> {
    let task_dir = resolve_task_dir()?;
    fs::create_dir_all(&task_dir)
        .map_err(|e| DowError::new(format!("cannot create task directory: {}", e), 1))?;

    let next_id = scan_next_id(&task_dir);
    let today = Local::now().format("%Y-%m-%d").to_string();
    let batch_file = find_or_create_batch_file(&task_dir, &today)?;

    let mut content = fs::read_to_string(&batch_file)
        .map_err(|e| DowError::new(format!("cannot read task file: {}", e), 1))?;

    // Update nums in frontmatter
    let existing_count = count_tasks_in_content(&content);
    let new_total = existing_count + tasks.len();

    let mut created_ids = Vec::new();
    for (i, task) in tasks.iter().enumerate() {
        let id_num = next_id + i;
        let id_str = format!("TASK-T{:03}", id_num);
        let entry = format_task_entry(&id_str, task);
        content.push_str(&entry);
        created_ids.push(id_str);
    }

    // Update frontmatter nums
    content = update_frontmatter_nums(&content, new_total);

    fs::write(&batch_file, &content)
        .map_err(|e| DowError::new(format!("cannot write task file: {}", e), 1))?;

    Ok(created_ids)
}

pub(crate) fn validate_task_create_map(
    path: &str,
    input: &reference_spec::InputMap,
    errors: &mut ValidationErrors,
) -> Option<TaskInput> {
    let before = errors.len();
    let contract = reference_spec::task();
    let issues = contract.validate_input(input, reference_spec::EntryPoint::Create);
    report_task_issues(&contract, path, input, &issues, errors);
    if input.contains_key("title") && task_text(input, "title").trim().is_empty() {
        errors.push(format!(
            "{}: title cannot be empty",
            field_path(path, "title")
        ));
    }
    if errors.len() != before {
        return None;
    }
    task_input_from_map(path, input, errors)
}

/// Validate and create a task from a programmatic JSON request.
pub(crate) fn create_task_from_json(
    object: &serde_json::Map<String, Value>,
) -> Result<Vec<String>, DowError> {
    let contract = reference_spec::task();
    let mut errors = ValidationErrors::default();
    let (input, issues) = contract.input_from_json(object, reference_spec::EntryPoint::Create);
    report_task_issues(&contract, "", &input, &issues, &mut errors);
    let task = validate_task_create_map("", &input, &mut errors);
    errors.finish(
        "task create",
        "run 'dow task schema' for the complete field contract",
    )?;
    let task = task.ok_or_else(|| DowError::new("task input could not be validated", 2))?;
    write_task_batch(&[task])
}

pub(crate) fn report_task_issues(
    contract: &reference_spec::Contract,
    path: &str,
    input: &reference_spec::InputMap,
    issues: &[reference_spec::InputIssue],
    errors: &mut ValidationErrors,
) {
    for message in contract.format_issues("task", path, input, issues) {
        errors.push(message);
    }
}

fn task_input_from_map(
    path: &str,
    input: &reference_spec::InputMap,
    errors: &mut ValidationErrors,
) -> Option<TaskInput> {
    let before = errors.len();
    let (files_create, files_modify) = task_files_from_input(path, input, errors);
    if errors.len() != before {
        return None;
    }
    Some(TaskInput {
        title: task_text(input, "title"),
        r#type: task_text(input, "type"),
        priority: task_text(input, "priority"),
        refs: task_text(input, "refs"),
        files_modify,
        files_create,
        test: task_values(input, "test"),
        depends_on: task_values(input, "depends_on"),
        parallel: matches!(
            input.get("parallel"),
            Some(reference_spec::InputValue::Bool(true))
        ),
        complexity: task_text(input, "complexity"),
        done_when: task_values(input, "done_when"),
    })
}

fn task_text(input: &reference_spec::InputMap, field: &str) -> String {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => value.clone(),
        Some(reference_spec::InputValue::Bool(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn task_values(input: &reference_spec::InputMap, field: &str) -> Vec<String> {
    match input.get(field) {
        Some(reference_spec::InputValue::Values(values)) => values.clone(),
        Some(reference_spec::InputValue::Text(value)) if !value.is_empty() => {
            vec![value.clone()]
        }
        _ => Vec::new(),
    }
}

fn task_files_from_input(
    path: &str,
    input: &reference_spec::InputMap,
    errors: &mut ValidationErrors,
) -> (Vec<String>, Vec<String>) {
    let Some(reference_spec::InputValue::Raw(raw)) = input.get("files") else {
        return (Vec::new(), Vec::new());
    };
    let value: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(error) => {
            errors.push(format!(
                "{}: invalid JSON at line {}, column {}: {}",
                field_path(path, "files"),
                error.line(),
                error.column(),
                error
            ));
            return (Vec::new(), Vec::new());
        }
    };
    let Some(mut files) = parse_task_files_value(&value, "files", errors) else {
        return (Vec::new(), Vec::new());
    };
    normalize_task_files(&mut files);
    (
        files.create.unwrap_or_default(),
        files.modify.unwrap_or_default(),
    )
}

pub(crate) fn parse_task_files_value(
    value: &Value,
    path: &str,
    errors: &mut ValidationErrors,
) -> Option<TaskFilesInput> {
    let object = object(value, path, errors)?;
    unknown_fields(object, &["create", "modify"], path, errors);
    let before = errors.len();
    let files = TaskFilesInput {
        create: optional_string_array(object, "create", path, errors),
        modify: optional_string_array(object, "modify", path, errors),
    };
    if errors.len() == before {
        Some(files)
    } else {
        None
    }
}

pub(crate) fn normalize_task_files(files: &mut TaskFilesInput) {
    if let Some(values) = files.create.take() {
        files.create = Some(expand_file_list(values));
    }
    if let Some(values) = files.modify.take() {
        files.modify = Some(expand_file_list(values));
    }
}

fn scan_next_id(task_dir: &Path) -> usize {
    let mut max_id: usize = 0;

    let all_files = all_task_files_including_done(task_dir);
    for path in all_files {
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                if let Some(id) = extract_task_id(line) {
                    if let Some(num) = parse_task_num(&id) {
                        if num > max_id {
                            max_id = num;
                        }
                    }
                }
            }
        }
    }

    max_id + 1
}

pub(crate) fn all_task_files_including_done(task_dir: &Path) -> Vec<PathBuf> {
    if !task_dir.is_dir() {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(task_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (name.starts_with("task_") || name.starts_with("done_task_")) && name.ends_with(".md")
        })
        .map(|e| e.path())
        .collect()
}

pub(crate) fn extract_task_id(line: &str) -> Option<String> {
    let parsed = item_id::extract_from_line(line)?;
    if parsed.kind == item_id::ItemKind::Task {
        Some(parsed.full())
    } else {
        None
    }
}

pub(crate) fn parse_task_num(id: &str) -> Option<usize> {
    let parsed = item_id::parse(id)?;
    Some(parsed.num() as usize)
}

fn find_or_create_batch_file(task_dir: &Path, today: &str) -> Result<PathBuf, DowError> {
    let path = task_dir.join(format!("task_{}.md", today));
    if path.exists() {
        return Ok(path);
    }

    let frontmatter = format!("---\ntitle: TASK - batch {}\nnums: 0\n---\n\n", today);
    fs::write(&path, &frontmatter)
        .map_err(|e| DowError::new(format!("cannot create batch file: {}", e), 1))?;
    Ok(path)
}

pub(crate) fn format_task_entry(id: &str, task: &TaskInput) -> String {
    let mut lines = Vec::new();
    lines.push(format!("- [ ] {}: {}", id, task.title));
    lines.push(format!("  - type: {}", task.r#type));
    lines.push(format!("  - priority: {}", task.priority));
    if !task.refs.is_empty() {
        lines.push(format!("  - refs: {}", task.refs));
    }
    lines.push("  - files:".to_string());
    lines.push(format!(
        "      create: [{}]",
        format_string_list(&task.files_create)
    ));
    lines.push(format!(
        "      modify: [{}]",
        format_string_list(&task.files_modify)
    ));
    lines.push("  - test:".to_string());
    for entry in &task.test {
        lines.push(format!("      - {}", format_test_entry(entry)));
    }
    lines.push(format!(
        "  - depends_on: [{}]",
        format_string_list(&task.depends_on)
    ));
    lines.push(format!("  - parallel: {}", task.parallel));
    lines.push(format!("  - complexity: {}", task.complexity));
    lines.push("  - done_when:".to_string());
    if task.done_when.is_empty() {
        lines.push("      - task completed".to_string());
    } else {
        for criterion in &task.done_when {
            lines.push(format!("      - {}", criterion));
        }
    }
    lines.push(String::new()); // trailing newline between tasks
    lines.join("\n")
}

fn format_string_list(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    items
        .iter()
        .map(|s| format!("\"{}\"", s))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Render a `test` entry for the task file block list.
/// Entries are written verbatim unless they carry surrounding whitespace, a
/// newline or a leading quote, in which case they are JSON-quoted so the
/// parser can round-trip them.
pub(crate) fn format_test_entry(item: &str) -> String {
    let needs_quoting = item.trim() != item || item.contains('\n') || item.starts_with('"');
    if needs_quoting {
        serde_json::to_string(item).unwrap_or_else(|_| format!("\"{}\"", item))
    } else {
        item.to_string()
    }
}

pub(crate) fn count_tasks_in_content(content: &str) -> usize {
    content
        .lines()
        .filter(|l| {
            let t = l.trim();
            t.starts_with("- [ ] TASK-T") || t.starts_with("- [x] TASK-T")
        })
        .count()
}

pub(crate) fn update_frontmatter_nums(content: &str, new_count: usize) -> String {
    let mut result = String::new();
    for line in content.lines() {
        if line.starts_with("nums:") {
            result.push_str(&format!("nums: {}", new_count));
        } else {
            result.push_str(line);
        }
        result.push('\n');
    }
    result
}

pub(crate) fn parse_task_detail(
    content: &str,
    target_id: &str,
    filename: &str,
) -> Option<TaskDetail> {
    let lines: Vec<&str> = content.lines().collect();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let (is_done, id, title) = if trimmed.starts_with("- [ ] ") {
            let after = &trimmed[6..];
            if let Some(colon_pos) = after.find(':') {
                let id = after[..colon_pos].trim().to_string();
                let title = after[colon_pos + 1..].trim().to_string();
                (false, id, title)
            } else {
                continue;
            }
        } else if trimmed.starts_with("- [x] ") {
            let after = &trimmed[6..];
            if let Some(colon_pos) = after.find(':') {
                let id = after[..colon_pos].trim().to_string();
                let title = after[colon_pos + 1..].trim().to_string();
                (true, id, title)
            } else {
                continue;
            }
        } else {
            continue;
        };

        if id != target_id {
            continue;
        }

        // Parse all sub-fields for this task
        let mut task_type = String::new();
        let mut priority = String::new();
        let mut refs = String::new();
        let mut files_create = Vec::new();
        let mut files_modify = Vec::new();
        let mut test = Vec::new();
        let mut depends_on = Vec::new();
        let mut parallel = false;
        let mut complexity = String::new();
        let mut done_when = Vec::new();
        let mut in_files = false;
        let mut in_test = false;
        let mut in_done_when = false;

        for j in (i + 1)..lines.len() {
            let sub = lines[j];
            let sub_trimmed = sub.trim();

            // Stop at next task item
            if sub_trimmed.starts_with("- [ ]") || sub_trimmed.starts_with("- [x]") {
                break;
            }

            if in_done_when {
                if sub_trimmed.starts_with("- ")
                    && !sub_trimmed.starts_with("- type:")
                    && !sub_trimmed.starts_with("- priority:")
                    && !sub_trimmed.starts_with("- refs:")
                    && !sub_trimmed.starts_with("- files:")
                    && !sub_trimmed.starts_with("- test:")
                    && !sub_trimmed.starts_with("- depends_on:")
                    && !sub_trimmed.starts_with("- parallel:")
                    && !sub_trimmed.starts_with("- complexity:")
                    && !sub_trimmed.starts_with("- done_when:")
                {
                    // This is a sub-item at done_when indentation level
                    if sub.starts_with("      - ") || sub.starts_with("      -") {
                        done_when.push(sub.trim().trim_start_matches("- ").to_string());
                        continue;
                    }
                }
                in_done_when = false;
            }

            if in_test {
                if let Some(value) = sub.strip_prefix("      - ") {
                    let entry = parse_test_entry(value);
                    if !entry.is_empty() {
                        test.push(entry);
                    }
                    continue;
                }
                if sub.starts_with("      -") {
                    let entry = parse_test_entry(sub.trim_start_matches("      - "));
                    if !entry.is_empty() {
                        test.push(entry);
                    }
                    continue;
                }
                in_test = false;
            }

            if in_files {
                if sub_trimmed.starts_with("create:") {
                    files_create = parse_inline_list(sub_trimmed.strip_prefix("create:").unwrap());
                    continue;
                } else if sub_trimmed.starts_with("modify:") {
                    files_modify = parse_inline_list(sub_trimmed.strip_prefix("modify:").unwrap());
                    continue;
                } else if !sub_trimmed.is_empty() && !sub.starts_with("      ") {
                    in_files = false;
                }
            }

            if sub_trimmed.starts_with("- type:") {
                task_type = sub_trimmed
                    .strip_prefix("- type:")
                    .unwrap()
                    .trim()
                    .to_string();
            } else if sub_trimmed.starts_with("- priority:") {
                priority = sub_trimmed
                    .strip_prefix("- priority:")
                    .unwrap()
                    .trim()
                    .to_string();
            } else if sub_trimmed.starts_with("- refs:") {
                refs = sub_trimmed
                    .strip_prefix("- refs:")
                    .unwrap()
                    .trim()
                    .to_string();
            } else if sub_trimmed.starts_with("- files:") {
                in_files = true;
            } else if sub_trimmed.starts_with("- test:") {
                let rest = sub_trimmed.strip_prefix("- test:").unwrap().trim();
                if rest.is_empty() {
                    in_test = true;
                } else {
                    test = parse_inline_list(rest);
                }
            } else if sub_trimmed.starts_with("- depends_on:") {
                depends_on = parse_inline_list(sub_trimmed.strip_prefix("- depends_on:").unwrap());
            } else if sub_trimmed.starts_with("- parallel:") {
                parallel = sub_trimmed.strip_prefix("- parallel:").unwrap().trim() == "true";
            } else if sub_trimmed.starts_with("- complexity:") {
                complexity = sub_trimmed
                    .strip_prefix("- complexity:")
                    .unwrap()
                    .trim()
                    .to_string();
            } else if sub_trimmed.starts_with("- done_when:") {
                in_done_when = true;
            }
        }

        return Some(TaskDetail {
            id,
            title,
            r#type: task_type,
            priority,
            status: if is_done {
                "done".to_string()
            } else {
                "pending".to_string()
            },
            refs,
            files: TaskFiles {
                create: files_create,
                modify: files_modify,
            },
            test,
            depends_on,
            parallel,
            complexity,
            done_when,
            file: filename.to_string(),
        });
    }

    None
}

/// Parse one block-list `test` entry (`- <entry>`).
/// Entries written as a JSON string literal are unquoted so quotes and
/// surrounding whitespace survive a write/read round trip.

pub(crate) fn parse_test_entry(entry: &str) -> String {
    let trimmed = entry.trim();
    if trimmed.starts_with('"') {
        if let Ok(value) = serde_json::from_str::<String>(trimmed) {
            return value;
        }
    }
    trimmed.to_string()
}

pub(crate) fn resolve_task_dir() -> Result<PathBuf, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    if !doc_root_path.join("STATUS.yaml").exists() {
        return Err(DowError::new("no .dev-doc found (run `dow init` first)", 1));
    }
    Ok(doc_root_path.join("task"))
}

/// Get all task details from a doc_root (used by claim dependency checking)
pub(crate) fn get_all_task_details(doc_root: &Path) -> Vec<TaskDetail> {
    let task_dir = doc_root.join("task");
    if !task_dir.is_dir() {
        return Vec::new();
    }
    let all_files = all_task_files_including_done(&task_dir);
    let mut results = Vec::new();

    for path in &all_files {
        let filename = path.file_name().unwrap().to_string_lossy().to_string();
        if let Ok(content) = fs::read_to_string(path) {
            // Extract all task IDs from this file
            for line in content.lines() {
                let trimmed = line.trim();
                let id = if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
                    rest.split(':').next().map(|s| s.trim().to_string())
                } else if let Some(rest) = trimmed.strip_prefix("- [x] ") {
                    rest.split(':').next().map(|s| s.trim().to_string())
                } else {
                    None
                };
                if let Some(id) = id {
                    if id.starts_with("TASK-T") {
                        if let Some(detail) = parse_task_detail(&content, &id, &filename) {
                            results.push(detail);
                        }
                    }
                }
            }
        }
    }

    results
}
