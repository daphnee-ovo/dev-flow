// Related Docs:
// - [CLAUDE.md - Task File Format](../../../CLAUDE.md)

use crate::cli::{
    TaskCommands, TaskCreateArgs, TaskListArgs, TaskRemoveArgs, TaskReopenArgs, TaskUpdateArgs,
};
use crate::commands::test_execution::{TestOutcome, TestProgress};
use crate::commands::test_runner;
use crate::core::collections::{apply_incremental, compact_file_list};
use crate::core::input_validation::{invalid_json_error, ValidationErrors};
use crate::core::task::{
    all_task_files_including_done, count_tasks_in_content, extract_task_id, format_task_entry,
    is_test_command, normalize_task_files, normalize_test_list, parse_task_detail,
    parse_task_files_value, parse_task_num, report_task_issues, resolve_task_dir,
    strip_test_prefix, update_frontmatter_nums, validate_task_create_map, write_task_batch,
    TaskFiles, TaskFilesInput, TaskInput,
};
use crate::core::{claim, doc_root, item_id, reference_spec, task_store};
use crate::error::DowError;
use crate::output;
use chrono::Local;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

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
    refs: String,
    complexity: String,
    depends_on: Vec<String>,
    parallel: bool,
    done_when: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<TaskFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    test: Option<Vec<String>>,
}

#[derive(Serialize)]
struct ReopenImpact {
    id: String,
    title: String,
    file: String,
    confirm_token: String,
    message: String,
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
    let stdin_data = read_stdin_if_available();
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

#[derive(Default)]
struct TaskUpdateInput {
    title: Option<String>,
    task_type: Option<String>,
    priority: Option<String>,
    refs: Option<String>,
    files: Option<TaskFilesInput>,
    test: Option<Vec<String>>,
    depends_on: Option<Vec<String>>,
    parallel: Option<bool>,
    complexity: Option<String>,
    done_when: Option<Vec<String>>,
}

fn update(args: TaskUpdateArgs) -> Result<i32, DowError> {
    let id = args.id.clone();
    let mut input = resolve_update_input(args)?;

    if let Some(files) = input.files.as_mut() {
        normalize_task_files(files);
    }

    let task_dir = resolve_task_dir()?;
    let all_files = all_task_files_including_done(&task_dir);

    // Find the task
    for path in &all_files {
        let filename = path.file_name().unwrap().to_string_lossy().to_string();
        if let Ok(content) = fs::read_to_string(path) {
            if let Some(detail) = parse_task_detail(&content, &id, &filename) {
                if detail.status == "done" {
                    return Err(DowError::new(
                        format!("cannot update completed task {} (use 'reopen' first)", id),
                        1,
                    ));
                }

                // Merge (array fields use incremental logic)
                let new_files_modify =
                    match input.files.as_ref().and_then(|files| files.modify.clone()) {
                        Some(values) => apply_incremental(values, detail.files.modify),
                        None => detail.files.modify,
                    };
                let new_files_create =
                    match input.files.as_ref().and_then(|files| files.create.clone()) {
                        Some(values) => apply_incremental(values, detail.files.create),
                        None => detail.files.create,
                    };
                if input.files.is_some()
                    && new_files_modify.is_empty()
                    && new_files_create.is_empty()
                {
                    return Err(DowError::new(
                        "task update cannot remove the last files.create/files.modify path",
                        2,
                    ));
                }

                let merged = TaskInput {
                    title: input.title.clone().unwrap_or(detail.title),
                    r#type: input.task_type.clone().unwrap_or(detail.r#type),
                    priority: input.priority.clone().unwrap_or(detail.priority),
                    refs: input.refs.clone().unwrap_or(detail.refs),
                    files_modify: new_files_modify,
                    files_create: new_files_create,
                    test: match input.test.clone() {
                        Some(values) => apply_incremental(normalize_test_list(values), detail.test),
                        None => detail.test,
                    },
                    depends_on: match input.depends_on.clone() {
                        Some(values) => apply_incremental(values, detail.depends_on),
                        None => detail.depends_on,
                    },
                    parallel: input.parallel.unwrap_or(detail.parallel),
                    complexity: input.complexity.clone().unwrap_or(detail.complexity),
                    done_when: match input.done_when.clone() {
                        Some(values) => apply_incremental(values, detail.done_when),
                        None => detail.done_when,
                    },
                };

                let new_content = replace_task_entry_in_content(&content, &id, &merged);
                fs::write(path, &new_content)
                    .map_err(|e| DowError::new(format!("cannot write task file: {}", e), 1))?;
                return Ok(0);
            }
        }
    }

    Err(DowError::new(format!("task {} not found", id), 1))
}

fn resolve_update_input(args: TaskUpdateArgs) -> Result<TaskUpdateInput, DowError> {
    let contract = reference_spec::task();
    let cli_input = args.into_input();
    let stdin_data = read_stdin_if_available();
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

    if input.is_empty() && errors.len() == 0 {
        errors.push(
            "no fields to update; provide at least one of title, type, priority, refs, files, test, depends_on, parallel, complexity, or done_when",
        );
    }
    if !input.is_empty() {
        let issues = contract.validate_input(&input, reference_spec::EntryPoint::Update);
        report_task_issues(&contract, "", &input, &issues, &mut errors);
    }

    let files = match input.get("files") {
        Some(reference_spec::InputValue::Raw(raw)) => {
            match serde_json::from_str::<Value>(raw.as_str()) {
                Ok(value) => parse_task_files_value(&value, "files", &mut errors),
                Err(error) => {
                    errors.push(format!(
                        "files: invalid JSON at line {}, column {}: {}",
                        error.line(),
                        error.column(),
                        error
                    ));
                    None
                }
            }
        }
        _ => None,
    };

    errors.finish(
        "task update",
        "provide a JSON object or CLI fields; run 'dow task schema' for task field names and types",
    )?;

    Ok(TaskUpdateInput {
        title: option_text(&input, "title"),
        task_type: option_text(&input, "type"),
        priority: option_text(&input, "priority"),
        refs: option_text(&input, "refs"),
        files,
        test: option_values(&input, "test"),
        depends_on: option_values(&input, "depends_on"),
        parallel: match input.get("parallel") {
            Some(reference_spec::InputValue::Bool(value)) => Some(*value),
            _ => None,
        },
        complexity: option_text(&input, "complexity"),
        done_when: option_values(&input, "done_when"),
    })
}

fn option_text(input: &reference_spec::InputMap, field: &str) -> Option<String> {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => Some(value.clone()),
        _ => None,
    }
}

fn option_values(input: &reference_spec::InputMap, field: &str) -> Option<Vec<String>> {
    match input.get(field) {
        Some(reference_spec::InputValue::Values(values)) => Some(values.clone()),
        _ => None,
    }
}

fn replace_task_entry_in_content(content: &str, target_id: &str, task: &TaskInput) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if let Some(id) = extract_task_id(line) {
            if id == target_id {
                // Write the updated entry
                let entry = format_task_entry(&id, task);
                result.push(entry.trim_end().to_string());
                // Skip old sub-fields
                i += 1;
                while i < lines.len() {
                    let sub = lines[i].trim();
                    if sub.starts_with("- [ ]") || sub.starts_with("- [x]") || sub.is_empty() {
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        result.push(line.to_string());
        i += 1;
    }

    let mut out = result.join("\n");
    if content.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

// ─── Remove ─────────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct RemoveImpact {
    id: String,
    title: String,
    renumber: Vec<RenumberEntry>,
    depends_on_updates: Vec<String>,
    confirm_token: String,
    command: String,
}

#[derive(Serialize)]
struct RenumberEntry {
    from: String,
    to: String,
}

fn remove(args: TaskRemoveArgs, human: bool) -> Result<i32, DowError> {
    let id = &args.id;
    let task_dir = resolve_task_dir()?;
    let all_files = task_store::iter_task_files(&task_dir);

    // Find target task — must be pending
    let mut found_file: Option<PathBuf> = None;
    let mut found_title = String::new();
    let mut target_num: Option<usize> = None;

    for path in &all_files {
        if let Ok(content) = fs::read_to_string(path) {
            if content.contains(&format!("- [ ] {}:", id)) {
                found_file = Some(path.clone());
                for line in content.lines() {
                    if line.contains(&format!("- [ ] {}:", id)) {
                        let after_id = line.split(':').skip(1).collect::<Vec<_>>().join(":");
                        found_title = after_id.trim().to_string();
                        break;
                    }
                }
                target_num = parse_task_num(id);
                break;
            }
        }
    }

    let file_path = match found_file {
        Some(p) => p,
        None => return Err(DowError::new(format!("pending task {} not found", id), 1)),
    };
    let target_num = target_num.unwrap_or(0);

    // Collect all task IDs with higher numbers (they'll be renumbered)
    let all_files_full = all_task_files_including_done(&task_dir);
    let mut higher_ids: Vec<usize> = Vec::new();
    let mut deps_affected: Vec<String> = Vec::new();

    for path in &all_files_full {
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                if let Some(tid) = extract_task_id(line) {
                    if let Some(num) = parse_task_num(&tid) {
                        if num > target_num {
                            higher_ids.push(num);
                        }
                    }
                }
                // Check depends_on references to target
                if line.contains("depends_on:") && line.contains(id) {
                    if let Some(tid) = find_owning_task_id(&content, line) {
                        if !deps_affected.contains(&tid) {
                            deps_affected.push(tid);
                        }
                    }
                }
            }
        }
    }

    higher_ids.sort();
    higher_ids.dedup();

    let renumber: Vec<RenumberEntry> = higher_ids
        .iter()
        .map(|&n| RenumberEntry {
            from: format!("TASK-T{:03}", n),
            to: format!("TASK-T{:03}", n - 1),
        })
        .collect();

    match args.confirm {
        None => {
            let token = generate_trm_token(id);
            let impact = RemoveImpact {
                id: id.to_string(),
                title: found_title,
                renumber,
                depends_on_updates: deps_affected,
                confirm_token: token.clone(),
                command: format!("dow task remove {} --confirm {}", id, token),
            };
            if human {
                println!("[dev-flow] Remove impact for {}", id);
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
            Ok(0)
        }
        Some(ref token) => {
            if !token.starts_with("TRM-") || token.len() != 10 {
                return Err(DowError::new(
                    "invalid confirmation token format (expected TRM-xxxxxx)",
                    2,
                ));
            }
            let expected = generate_trm_token(id);
            if token != &expected {
                return Err(DowError::new("confirmation token mismatch", 1));
            }

            // 1. Remove the task entry from its file
            let content = fs::read_to_string(&file_path)
                .map_err(|e| DowError::new(format!("cannot read file: {}", e), 1))?;
            let new_content = remove_task_entry(&content, id);

            // Update nums in frontmatter
            let new_count = count_tasks_in_content(&new_content);
            let new_content = update_frontmatter_nums(&new_content, new_count);

            if new_count == 0 {
                fs::remove_file(&file_path)
                    .map_err(|e| DowError::new(format!("cannot delete file: {}", e), 1))?;
            } else {
                fs::write(&file_path, &new_content)
                    .map_err(|e| DowError::new(format!("cannot write file: {}", e), 1))?;
            }

            // 2. Purge deleted ID from depends_on in all files, then renumber
            //    Use two-phase replacement to avoid cascade (T003→T002→T001)
            for path in &all_files_full {
                if let Ok(mut content) = fs::read_to_string(path) {
                    let mut changed = false;

                    // Remove references to the deleted task from depends_on
                    let removed_pattern = format!("\"{}\"", id);
                    if content.contains(&removed_pattern) {
                        content = purge_id_from_depends_on(&content, id);
                        changed = true;
                    }

                    // Phase 1: high→placeholder (reverse to avoid overwrite)
                    for &n in higher_ids.iter().rev() {
                        let old_id = format!("TASK-T{:03}", n);
                        let placeholder = format!("TASK-T__{}__", n);
                        if content.contains(&old_id) {
                            content = content.replace(&old_id, &placeholder);
                            changed = true;
                        }
                    }
                    // Phase 2: placeholder→final
                    for &n in &higher_ids {
                        let placeholder = format!("TASK-T__{}__", n);
                        let new_id = format!("TASK-T{:03}", n - 1);
                        content = content.replace(&placeholder, &new_id);
                    }

                    if changed {
                        fs::write(path, &content)
                            .map_err(|e| DowError::new(format!("cannot write file: {}", e), 1))?;
                    }
                }
            }

            Ok(0)
        }
    }
}

fn remove_task_entry(content: &str, target_id: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if let Some(id) = extract_task_id(line) {
            if id == target_id {
                // Skip entire entry (header + sub-fields)
                i += 1;
                while i < lines.len() {
                    let sub = lines[i].trim();
                    if sub.starts_with("- [ ]") || sub.starts_with("- [x]") || sub.is_empty() {
                        break;
                    }
                    i += 1;
                }
                // Skip trailing blank line
                if i < lines.len() && lines[i].trim().is_empty() {
                    i += 1;
                }
                continue;
            }
        }
        result.push(line.to_string());
        i += 1;
    }

    let mut out = result.join("\n");
    if content.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn purge_id_from_depends_on(content: &str, removed_id: &str) -> String {
    content
        .lines()
        .map(|line| {
            if !line.contains("depends_on:") || !line.contains(removed_id) {
                return line.to_string();
            }
            // Parse the inline list and remove the target ID
            if let Some(bracket_start) = line.find('[') {
                if let Some(bracket_end) = line.find(']') {
                    let prefix = &line[..bracket_start + 1];
                    let inner = &line[bracket_start + 1..bracket_end];
                    let items: Vec<&str> = inner
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| {
                            let unquoted = s.trim_matches('"');
                            unquoted != removed_id
                        })
                        .collect();
                    return format!("{}{}]", prefix, items.join(", "));
                }
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_owning_task_id(content: &str, target_line: &str) -> Option<String> {
    let mut current_id: Option<String> = None;
    for line in content.lines() {
        if let Some(id) = extract_task_id(line) {
            current_id = Some(id);
        }
        if line == target_line {
            return current_id;
        }
    }
    None
}

fn generate_trm_token(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let today = Local::now().format("%Y-%m-%d").to_string();
    let input = format!("TRM:{}:{}", id, today);
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hash = hasher.finalize();
    let hex = format!("{:x}", hash);
    format!("TRM-{}", &hex[..6])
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
            if let Some(detail) = parse_task_detail(&content, &id, &filename) {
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

struct DoneResult {
    has_tests: bool,
    completed: bool,
    exit_code: i32,
}

fn done_multi(ids: &[String], verbose: bool) -> Result<i32, DowError> {
    if ids.is_empty() {
        return Err(DowError::new("dow task done requires at least one ID", 2));
    }

    let mut statuses = Vec::with_capacity(ids.len());
    let mut had_tests = false;
    for id in ids {
        let result = done_single(id, verbose)?;
        had_tests |= result.has_tests;
        statuses.push((id.as_str(), result.completed));
        if !result.completed {
            if verbose {
                print_task_done_summary(&statuses, had_tests);
            }
            return Ok(result.exit_code);
        }
    }

    // Auto-revoke claims for completed tasks
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    for id in ids {
        let normalized = item_id::normalize_short(id);
        let _ = claim::revoke_claims(&doc_root_path, Some(&normalized));
    }

    if verbose {
        print_task_done_summary(&statuses, had_tests);
    }

    Ok(0)
}

fn done_single(id: &str, verbose: bool) -> Result<DoneResult, DowError> {
    let task_dir = resolve_task_dir()?;
    let all_files = task_store::iter_task_files(&task_dir);

    for path in &all_files {
        if let Ok(content) = fs::read_to_string(path) {
            if content.contains(&format!("- [ ] {}:", id)) {
                let test_check = if verbose {
                    let mut output_needs_newline = false;
                    Some(test_runner::check_task_test_verbose(id, |progress| {
                        print_verbose_test_progress(id, &mut output_needs_newline, progress)
                    }))
                } else {
                    test_runner::check_task_test(id)?;
                    None
                };

                if let Some(check) = &test_check {
                    if !check.passed {
                        return Ok(DoneResult {
                            has_tests: check.has_tests,
                            completed: false,
                            exit_code: check.exit_code,
                        });
                    }
                }

                let new_content =
                    content.replace(&format!("- [ ] {}:", id), &format!("- [x] {}:", id));

                atomic_write(path, &new_content)?;

                return Ok(DoneResult {
                    has_tests: test_check.map(|check| check.has_tests).unwrap_or(false),
                    completed: true,
                    exit_code: 0,
                });
            }
        }
    }

    Err(DowError::new(format!("pending task {} not found", id), 1))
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

fn atomic_write(path: &Path, content: &str) -> Result<(), DowError> {
    let parent = path
        .parent()
        .ok_or_else(|| DowError::new("cannot determine task file directory", 1))?;
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("task");
    let suffix = format!(
        "{}-{}-{}",
        std::process::id(),
        chrono::Local::now()
            .timestamp_nanos_opt()
            .unwrap_or_default(),
        filename
    );
    let temp_path = parent.join(format!(".dow-task-{}.tmp", suffix));

    if let Err(error) = fs::write(&temp_path, content) {
        return Err(DowError::new(
            format!("cannot write task file: {}", error),
            1,
        ));
    }

    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(DowError::new(
            format!("cannot write task file: {}", error),
            1,
        ));
    }
    Ok(())
}

// ─── Reopen ──────────────────────────────────────────────────────────────────

fn reopen(args: TaskReopenArgs, human: bool) -> Result<i32, DowError> {
    let task_dir = resolve_task_dir()?;
    let id = &args.id;

    // Find the task in done files or active files
    let all_files = all_task_files_including_done(&task_dir);
    let mut found_file: Option<PathBuf> = None;
    let mut found_title = String::new();

    for path in &all_files {
        if let Ok(content) = fs::read_to_string(path) {
            if content.contains(&format!("- [x] {}:", id)) {
                found_file = Some(path.clone());
                // Extract title
                for line in content.lines() {
                    if line.contains(&format!("- [x] {}:", id)) {
                        let after_id = line.split(':').skip(1).collect::<Vec<_>>().join(":");
                        found_title = after_id.trim().to_string();
                        break;
                    }
                }
                break;
            }
        }
    }

    let file_path = match found_file {
        Some(p) => p,
        None => return Err(DowError::new(format!("completed task {} not found", id), 1)),
    };

    let filename = file_path.file_name().unwrap().to_string_lossy().to_string();

    match args.confirm {
        None => {
            // Generate TRO token and output impact info
            let token = generate_tro_token(id);
            let impact = ReopenImpact {
                id: id.to_string(),
                title: found_title,
                file: filename,
                confirm_token: token.clone(),
                message: format!("To reopen, run: dow task reopen {} --confirm {}", id, token),
            };
            if human {
                println!("[dev-flow] Reopen impact for {}", id);
                println!("  title: {}", impact.title);
                println!("  file: {}", impact.file);
                println!(
                    "  confirm: dow task reopen {} --confirm {}",
                    id, impact.confirm_token
                );
            } else {
                output::print_json(&impact);
            }
            Ok(0)
        }
        Some(ref token) => {
            // Verify token format
            if !token.starts_with("TRO-") || token.len() != 10 {
                return Err(DowError::new(
                    "invalid confirmation token format (expected TRO-xxxxxx)",
                    2,
                ));
            }

            // Verify token matches
            let expected = generate_tro_token(id);
            if token != &expected {
                return Err(DowError::new("confirmation token mismatch", 1));
            }

            // Perform reopen: change [x] back to [ ]
            let content = fs::read_to_string(&file_path)
                .map_err(|e| DowError::new(format!("cannot read file: {}", e), 1))?;
            let new_content = content.replace(&format!("- [x] {}:", id), &format!("- [ ] {}:", id));
            fs::write(&file_path, &new_content)
                .map_err(|e| DowError::new(format!("cannot write file: {}", e), 1))?;

            // If file has done_ prefix, remove it
            if filename.starts_with("done_") {
                let new_name = filename.strip_prefix("done_").unwrap();
                let new_path = task_dir.join(new_name);
                fs::rename(&file_path, &new_path)
                    .map_err(|e| DowError::new(format!("cannot rename file: {}", e), 1))?;
            }

            Ok(0)
        }
    }
}

fn generate_tro_token(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let today = Local::now().format("%Y-%m-%d").to_string();
    let input = format!("TRO:{}:{}", id, today);
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let hash = hasher.finalize();
    let hex = format!("{:x}", hash);
    format!("TRO-{}", &hex[..6])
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
