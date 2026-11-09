// Shared issue validation, storage, and parsing.

use crate::core::collections::{expand_file_list, parse_inline_list};
use crate::core::input_validation::{
    field_path, object, optional_string_array, unknown_fields, ValidationErrors,
};
use crate::core::{doc_root, item_id, reference_spec};
use crate::error::DowError;
use chrono::Local;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

#[derive(Default, Clone)]
pub(crate) struct IssueFilesInput {
    pub(crate) create: Option<Vec<String>>,
    pub(crate) modify: Option<Vec<String>>,
}

pub(crate) struct IssueCreateRecord {
    pub(crate) title: String,
    pub(crate) severity: String,
    pub(crate) location: String,
    pub(crate) desc: String,
    pub(crate) issue_type: String,
    pub(crate) reproduce: String,
    pub(crate) files_modify: Vec<String>,
    pub(crate) files_create: Vec<String>,
}

pub(crate) fn validate_issue_create_map(
    path: &str,
    input: &reference_spec::InputMap,
    errors: &mut ValidationErrors,
) -> Option<IssueCreateRecord> {
    let before = errors.len();
    let contract = reference_spec::issue();
    let issues = contract.validate_input(input, reference_spec::EntryPoint::Create);
    report_input_issues(&contract, path, input, &issues, errors);
    if input.contains_key("title") && value_text(input, "title").trim().is_empty() {
        errors.push(format!(
            "{}: title cannot be empty",
            field_path(path, "title")
        ));
    }
    if errors.len() != before {
        return None;
    }
    record_from_input(path, input, errors)
}

pub(crate) fn create_issue_from_json(
    object: &serde_json::Map<String, Value>,
) -> Result<Vec<String>, DowError> {
    let contract = reference_spec::issue();
    let mut errors = ValidationErrors::default();
    let (input, issues) = contract.input_from_json(object, reference_spec::EntryPoint::Create);
    report_input_issues(&contract, "", &input, &issues, &mut errors);
    let record = validate_issue_create_map("", &input, &mut errors);
    errors.finish(
        "issue create",
        "run 'dow issue schema' for the complete field contract",
    )?;
    let record = record.ok_or_else(|| DowError::new("issue input could not be validated", 2))?;
    create_issue_batch(vec![record])
}

pub(crate) fn value_text(input: &reference_spec::InputMap, field: &str) -> String {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => value.clone(),
        Some(reference_spec::InputValue::Values(values)) => values.join(", "),
        Some(reference_spec::InputValue::Raw(raw)) => raw.clone(),
        Some(reference_spec::InputValue::Bool(value)) => value.to_string(),
        None => String::new(),
    }
}

pub(crate) fn report_input_issues(
    contract: &reference_spec::Contract,
    path: &str,
    input: &reference_spec::InputMap,
    issues: &[reference_spec::InputIssue],
    errors: &mut ValidationErrors,
) {
    for message in contract.format_issues("issue", path, input, issues) {
        errors.push(message);
    }
}

fn record_from_input(
    path: &str,
    input: &reference_spec::InputMap,
    errors: &mut ValidationErrors,
) -> Option<IssueCreateRecord> {
    let before = errors.len();
    let (files_create, files_modify) = files_from_input(path, input, errors);
    if errors.len() != before {
        return None;
    }
    Some(IssueCreateRecord {
        title: value_text(input, "title"),
        severity: value_text(input, "severity"),
        location: value_text(input, "location"),
        desc: value_text(input, "desc"),
        issue_type: value_text(input, "type"),
        reproduce: value_text(input, "reproduce"),
        files_modify,
        files_create,
    })
}

fn files_from_input(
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
    let Some(mut files) = parse_issue_files_value(&value, "files", errors) else {
        return (Vec::new(), Vec::new());
    };
    normalize_issue_files(&mut files);
    (
        files.create.unwrap_or_default(),
        files.modify.unwrap_or_default(),
    )
}

pub(crate) fn normalize_issue_files(files: &mut IssueFilesInput) {
    if let Some(values) = files.create.take() {
        files.create = Some(expand_file_list(values));
    }
    if let Some(values) = files.modify.take() {
        files.modify = Some(expand_file_list(values));
    }
}

pub(crate) fn parse_issue_files_value(
    value: &Value,
    path: &str,
    errors: &mut ValidationErrors,
) -> Option<IssueFilesInput> {
    let object = object(value, path, errors)?;
    unknown_fields(object, &["create", "modify"], path, errors);
    let before = errors.len();
    let files = IssueFilesInput {
        create: optional_string_array(object, "create", path, errors),
        modify: optional_string_array(object, "modify", path, errors),
    };
    if errors.len() == before {
        Some(files)
    } else {
        None
    }
}

fn render_issue_entry(id: &str, issue: &IssueCreateRecord) -> String {
    let desc_formatted = format_multiline_field(&issue.desc, "  - description：");
    let reproduce_formatted = format_multiline_field(&issue.reproduce, "  - reproduce：");
    let mut files = String::new();
    if !issue.files_modify.is_empty() {
        files.push_str(&format!(
            "  - files_modify: [{}]\n",
            issue.files_modify.join(", ")
        ));
    }
    if !issue.files_create.is_empty() {
        files.push_str(&format!(
            "  - files_create: [{}]\n",
            issue.files_create.join(", ")
        ));
    }

    format!(
        "- [ ] {}：{}\n  - type: {}\n  - severity: {}\n  - location：{}\n{}\n{}\n  - fix：\n{}",
        id,
        issue.title,
        issue.issue_type,
        issue.severity,
        issue.location,
        desc_formatted,
        reproduce_formatted,
        files
    )
}

pub(crate) fn create_issue_batch(records: Vec<IssueCreateRecord>) -> Result<Vec<String>, DowError> {
    if records.is_empty() {
        return Err(DowError::new("at least one issue is required", 2));
    }

    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");
    if !issue_dir.is_dir() {
        fs::create_dir_all(&issue_dir)
            .map_err(|e| DowError::new(format!("Failed to create issue directory: {}", e), 1))?;
    }

    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut next_id = next_issue_id(&issue_dir);
    let mut ids = Vec::new();
    let mut entries = String::new();

    for item in records {
        let id = format!("ISSUE-I{:03}", next_id);
        next_id += 1;
        ids.push(id.clone());
        entries.push_str(&render_issue_entry(&id, &item));
    }

    let filename = format!("issue_{}.md", today);
    let path = issue_dir.join(&filename);
    let mut content = if path.exists() {
        fs::read_to_string(&path)
            .map_err(|e| DowError::new(format!("Failed to read issue file: {}", e), 1))?
    } else {
        String::from("---\nnums: 0\n---\n\n")
    };
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&entries);
    let item_count = content
        .lines()
        .filter(|line| line.starts_with("- ["))
        .count();
    content = update_issue_frontmatter_nums(&content, item_count);

    let temp_path = issue_dir.join(format!(".{}.tmp", filename));
    if let Err(error) = fs::write(&temp_path, &content) {
        let _ = fs::remove_file(&temp_path);
        return Err(DowError::new(
            format!("Failed to stage issue file: {}", error),
            1,
        ));
    }
    if let Err(error) = fs::rename(&temp_path, &path) {
        let _ = fs::remove_file(&temp_path);
        return Err(DowError::new(
            format!("Failed to commit issue file: {}", error),
            1,
        ));
    }

    Ok(ids)
}

/// 多行字段格式化：第一行紧跟 prefix，后续行用 4 空格缩进续行
pub(crate) fn format_multiline_field(value: &str, prefix: &str) -> String {
    let lines: Vec<&str> = value.lines().collect();
    if lines.len() <= 1 {
        return format!("{}{}", prefix, value);
    }
    let mut result = format!("{}{}", prefix, lines[0]);
    for line in &lines[1..] {
        result.push('\n');
        if line.is_empty() {
            result.push_str("    ");
        } else {
            result.push_str(&format!("    {}", line));
        }
    }
    result
}

pub(crate) fn update_issue_frontmatter_nums(content: &str, new_count: usize) -> String {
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

/// Parsed issue item fields
pub(crate) struct ParsedIssueItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) issue_type: String,
    pub(crate) severity: String,
    pub(crate) location: String,
    pub(crate) description: String,
    pub(crate) reproduce: String,
    pub(crate) fix: String,
    pub(crate) files_modify: Vec<String>,
    pub(crate) files_create: Vec<String>,
}

pub(crate) fn parse_issue_detail(
    content: &str,
    normalized_id: &str,
) -> Option<(String, ParsedIssueItem)> {
    // Search for the matching ID line
    let mut found_line: Option<String> = None;
    let mut issue_type = String::new();
    let mut severity = String::new();
    let mut location = String::new();
    let mut description = String::new();
    let mut reproduce = String::new();
    let mut fix = String::new();
    let mut files_modify: Vec<String> = Vec::new();
    let mut files_create: Vec<String> = Vec::new();
    let mut in_target = false;
    let mut last_field = "";

    for line in content.lines() {
        if item_id::extract_from_line(line).is_some_and(|id| id.full() == normalized_id) {
            found_line = Some(line.to_string());
            in_target = true;
            last_field = "";
        } else if in_target && (line.starts_with("- [ ]") || line.starts_with("- [x]")) {
            break;
        } else if in_target {
            let trimmed = line.trim();
            if trimmed.starts_with("- type:") || trimmed.starts_with("- type：") {
                issue_type = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                last_field = "";
            } else if trimmed.starts_with("- severity:") || trimmed.starts_with("- severity：") {
                severity = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                last_field = "severity";
            } else if trimmed.starts_with("- location") {
                let val = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                location = val;
                last_field = "location";
            } else if trimmed.starts_with("- description") {
                let val = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                description = val;
                last_field = "description";
            } else if trimmed.starts_with("- reproduce") {
                let val = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                reproduce = val;
                last_field = "reproduce";
            } else if trimmed.starts_with("- fix") {
                let val = trimmed
                    .splitn(2, |c| c == '：' || c == ':')
                    .nth(1)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                fix = val;
                last_field = "fix";
            } else if trimmed.starts_with("- files_modify:") {
                files_modify = parse_inline_list(trimmed.splitn(2, ':').nth(1).unwrap_or(""));
                last_field = "";
            } else if trimmed.starts_with("- files_create:") {
                files_create = parse_inline_list(trimmed.splitn(2, ':').nth(1).unwrap_or(""));
                last_field = "";
            } else if !last_field.is_empty() {
                // 续行：非已知字段头的行属于上一个字段
                let continuation = if line.starts_with("    ") {
                    &line[4..]
                } else {
                    trimmed
                };
                match last_field {
                    "description" => {
                        description.push('\n');
                        description.push_str(continuation);
                    }
                    "reproduce" => {
                        reproduce.push('\n');
                        reproduce.push_str(continuation);
                    }
                    "fix" => {
                        fix.push('\n');
                        fix.push_str(continuation);
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(ref line) = found_line {
        // Extract title from the line: "- [ ] ISSUE-I001：title" or "- [x] ISSUE-I001：title"
        let after_checkbox = &line[5..].trim().to_string();
        let title = after_checkbox
            .splitn(2, |c| c == '：' || c == ':')
            .nth(1)
            .unwrap_or("")
            .trim()
            .to_string();

        return Some((
            line.clone(),
            ParsedIssueItem {
                id: normalized_id.to_string(),
                title,
                issue_type,
                severity,
                location,
                description,
                reproduce,
                fix,
                files_modify,
                files_create,
            },
        ));
    }
    None
}

/// Parse issue entries with the same field rules used by CLI show and update.
pub(crate) fn parse_issue_details(content: &str) -> Vec<(String, ParsedIssueItem)> {
    let mut entries = Vec::new();
    let mut start: Option<(usize, String)> = None;
    for (offset, line) in content.split_inclusive('\n').scan(0, |offset, line| {
        let current = *offset;
        *offset += line.len();
        Some((current, line))
    }) {
        if let Some(id) = item_id::extract_from_line(line) {
            if let Some((previous, previous_id)) = start.take() {
                if let Some(detail) = parse_issue_detail(&content[previous..offset], &previous_id) {
                    entries.push(detail);
                }
            }
            if id.kind == item_id::ItemKind::Issue {
                start = Some((offset, id.full()));
            }
        }
    }
    if let Some((previous, previous_id)) = start {
        if let Some(detail) = parse_issue_detail(&content[previous..], &previous_id) {
            entries.push(detail);
        }
    }
    entries
}

/// Get next available issue ID number across all issue files
fn next_issue_id(issue_dir: &PathBuf) -> u32 {
    let mut max_id: u32 = 0;

    if !issue_dir.is_dir() {
        return 1;
    }

    if let Ok(entries) = fs::read_dir(issue_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md") {
                continue;
            }
            if !(name.starts_with("issue_") || name.starts_with("closed_issue_")) {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                for line in content.lines() {
                    if let Some(parsed) = item_id::extract_from_line(line) {
                        if parsed.kind == item_id::ItemKind::Issue && parsed.num() > max_id {
                            max_id = parsed.num();
                        }
                    }
                }
            }
        }
    }

    max_id + 1
}
