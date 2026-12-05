// Shared issue validation, storage, and parsing.

use crate::core::collections::{apply_incremental, expand_file_list, parse_inline_list};
use crate::core::input_validation::{
    field_path, object, optional_string_array, unknown_fields, ValidationErrors,
};
use crate::core::{claim, doc_root, item_id, reference_spec};
use crate::error::DowError;
use chrono::Local;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

pub(crate) fn close_issue(id: &str, fix: Option<&str>) -> Result<(), DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, mut parsed) = find_issue_by_id(&issue_dir, id)?;

    // Must be open (not already closed)
    if line_content.starts_with("- [x]") {
        return Err(DowError::new(format!("Issue {} is already closed", id), 1));
    }

    if let Some(value) = fix {
        if value.trim().is_empty() {
            return Err(DowError::new("fix description cannot be empty", 2));
        }
        parsed.fix = value.to_string();
    }

    // fix field must be filled before closing
    if parsed.fix.trim().is_empty() {
        return Err(DowError::new(
            format!("cannot close {}: fix is empty. Resolve the issue first, then run 'dow issue update {} --fix \"...\"' to record the resolution, and run 'dow issue close {}' again.", id, id, id),
            2,
        ));
    }

    // Read file, change "- [ ] ISSUE-I###" to "- [x] ISSUE-I###" for matching ID
    let mut content = fs::read_to_string(&file_path)
        .map_err(|e| DowError::new(format!("Failed to read issue file: {}", e), 1))?;
    if fix.is_some() {
        content = replace_issue_entry_in_content(
            &content,
            &parsed.id,
            &parsed.title,
            &parsed.issue_type,
            &parsed.severity,
            &parsed.location,
            &parsed.description,
            &parsed.reproduce,
            &parsed.fix,
            &parsed.files_modify,
            &parsed.files_create,
        );
    }

    let id_prefix = format!("{}：", parsed.id);
    let id_prefix_alt = format!("{}: ", parsed.id);
    let new_content = content
        .lines()
        .map(|line| {
            if line.starts_with("- [ ]")
                && (line.contains(&id_prefix) || line.contains(&id_prefix_alt))
            {
                line.replacen("- [ ]", "- [x]", 1)
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");

    // Write back
    let final_content = if content.ends_with('\n') && !new_content.ends_with('\n') {
        format!("{}\n", new_content)
    } else {
        new_content
    };
    fs::write(&file_path, &final_content)
        .map_err(|e| DowError::new(format!("Failed to write issue file: {}", e), 1))?;

    let normalized = item_id::normalize_short(id);
    claim::revoke_claims(&doc_root_path, Some(&normalized)).map_err(|error| {
        DowError::new(
            format!("issue {} closed but failed to revoke claim: {}", id, error),
            1,
        )
    })?;
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct IssueReopenPreview {
    pub(crate) id: String,
    pub(crate) impact: String,
    pub(crate) confirm_token: String,
    pub(crate) command: String,
}

pub(crate) fn reopen_issue(
    id: &str,
    confirm: Option<&str>,
) -> Result<Option<IssueReopenPreview>, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, id)?;

    // Must be closed
    let is_checked = line_content.starts_with("- [x]");
    if !is_checked {
        return Err(DowError::new(
            format!("Issue {} is not closed, cannot reopen", id),
            1,
        ));
    }

    match confirm {
        None => {
            let token = generate_iro_token(id);
            Ok(Some(IssueReopenPreview {
                id: parsed.id.clone(),
                impact: format!(
                    "Reopening {} will change its status from closed to open",
                    parsed.id
                ),
                confirm_token: token.clone(),
                command: format!("dow issue reopen {} --confirm {}", id, token),
            }))
        }
        Some(token) => {
            // Verify token format
            if !token.starts_with("IRO-") || token.len() != 10 {
                return Err(DowError::new(
                    format!("Invalid confirmation token: {}", token),
                    2,
                ));
            }

            // Verify token matches expected
            let expected_token = generate_iro_token(id);
            if token != expected_token {
                return Err(DowError::new(
                    format!("Token mismatch: expected {}, got {}", expected_token, token),
                    1,
                ));
            }

            // Change "- [x]" to "- [ ]" for matching ID
            let content = fs::read_to_string(&file_path)
                .map_err(|e| DowError::new(format!("Failed to read issue file: {}", e), 1))?;

            let id_prefix = format!("{}：", parsed.id);
            let id_prefix_alt = format!("{}: ", parsed.id);
            let new_content = content
                .lines()
                .map(|line| {
                    if line.starts_with("- [x]")
                        && (line.contains(&id_prefix) || line.contains(&id_prefix_alt))
                    {
                        line.replacen("- [x]", "- [ ]", 1)
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");

            let final_content = if content.ends_with('\n') && !new_content.ends_with('\n') {
                format!("{}\n", new_content)
            } else {
                new_content
            };
            fs::write(&file_path, &final_content)
                .map_err(|e| DowError::new(format!("Failed to write issue file: {}", e), 1))?;

            // Silent on success
            Ok(None)
        }
    }
}

/// Generate deterministic IRO token from issue ID
fn generate_iro_token(id: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    // Mix with a salt for uniqueness
    "iro-salt".hash(&mut hasher);
    let hash = hasher.finish();
    format!("IRO-{:06x}", hash & 0xFFFFFF)
}

#[derive(Serialize)]
pub(crate) struct IssueRemoveImpact {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) renumber: Vec<IssueRenumberEntry>,
    pub(crate) confirm_token: String,
    pub(crate) command: String,
}

#[derive(Serialize)]
pub(crate) struct IssueRenumberEntry {
    pub(crate) from: String,
    pub(crate) to: String,
}

pub(crate) fn remove_issue(
    id: &str,
    confirm: Option<&str>,
) -> Result<Option<IssueRemoveImpact>, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, id)?;

    if line_content.starts_with("- [x]") {
        return Err(DowError::new(
            format!(
                "cannot remove closed issue {} (only open issues can be removed)",
                id
            ),
            1,
        ));
    }

    let target_num = item_id::parse(&parsed.id).map(|id| id.num()).unwrap_or(0);

    // Collect higher issue IDs for renumbering
    let mut higher_nums: Vec<u32> = Vec::new();
    if issue_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&issue_dir) {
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
                            if parsed.kind == item_id::ItemKind::Issue && parsed.num() > target_num
                            {
                                higher_nums.push(parsed.num());
                            }
                        }
                    }
                }
            }
        }
    }

    higher_nums.sort();
    higher_nums.dedup();

    let renumber: Vec<IssueRenumberEntry> = higher_nums
        .iter()
        .map(|&n| IssueRenumberEntry {
            from: format!("ISSUE-I{:03}", n),
            to: format!("ISSUE-I{:03}", n - 1),
        })
        .collect();

    match confirm {
        None => {
            let token = generate_irm_token(id);
            Ok(Some(IssueRemoveImpact {
                id: parsed.id.clone(),
                title: parsed.title.clone(),
                renumber,
                confirm_token: token.clone(),
                command: format!("dow issue remove {} --confirm {}", id, token),
            }))
        }
        Some(token) => {
            if !token.starts_with("IRM-") || token.len() != 10 {
                return Err(DowError::new(
                    "invalid confirmation token format (expected IRM-xxxxxx)",
                    2,
                ));
            }
            let expected = generate_irm_token(id);
            if token != &expected {
                return Err(DowError::new("confirmation token mismatch", 1));
            }

            // 1. Remove the issue entry from its file
            let content = fs::read_to_string(&file_path)
                .map_err(|e| DowError::new(format!("cannot read file: {}", e), 1))?;
            let new_content = remove_issue_entry(&content, &parsed.id);

            // Check if file is now empty of items
            let remaining = new_content.lines().filter(|l| l.starts_with("- [")).count();
            if remaining == 0 {
                fs::remove_file(&file_path)
                    .map_err(|e| DowError::new(format!("cannot delete file: {}", e), 1))?;
            } else {
                // Update nums in frontmatter
                let new_content = update_issue_frontmatter_nums(&new_content, remaining);
                fs::write(&file_path, &new_content)
                    .map_err(|e| DowError::new(format!("cannot write file: {}", e), 1))?;
            }

            // 2. Renumber higher issues across all files (two-phase to avoid cascade)
            if !higher_nums.is_empty() {
                if let Ok(entries) = fs::read_dir(&issue_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !name.ends_with(".md") {
                            continue;
                        }
                        if !(name.starts_with("issue_") || name.starts_with("closed_issue_")) {
                            continue;
                        }
                        if let Ok(mut content) = fs::read_to_string(entry.path()) {
                            let mut changed = false;
                            // Phase 1: old → placeholder
                            for &n in higher_nums.iter().rev() {
                                let old_id = format!("ISSUE-I{:03}", n);
                                let placeholder = format!("ISSUE-I__{}__", n);
                                if content.contains(&old_id) {
                                    content = content.replace(&old_id, &placeholder);
                                    changed = true;
                                }
                            }
                            // Phase 2: placeholder → final
                            for &n in &higher_nums {
                                let placeholder = format!("ISSUE-I__{}__", n);
                                let new_id = format!("ISSUE-I{:03}", n - 1);
                                content = content.replace(&placeholder, &new_id);
                            }
                            if changed {
                                fs::write(entry.path(), &content).map_err(|e| {
                                    DowError::new(format!("cannot write file: {}", e), 1)
                                })?;
                            }
                        }
                    }
                }
            }

            Ok(None)
        }
    }
}

fn remove_issue_entry(content: &str, target_id: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if (line.starts_with("- [ ]") || line.starts_with("- [x]")) && line.contains(target_id) {
            // Skip entry + sub-fields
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
        result.push(line.to_string());
        i += 1;
    }

    let mut out = result.join("\n");
    if content.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn generate_irm_token(id: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    "irm-salt".hash(&mut hasher);
    let hash = hasher.finish();
    format!("IRM-{:06x}", hash & 0xFFFFFF)
}

/// Find issue by ID across all issue files. Returns (file_path, matching_line, parsed_fields).
pub(crate) fn find_issue_by_id(
    issue_dir: &PathBuf,
    id: &str,
) -> Result<(PathBuf, String, ParsedIssueItem), DowError> {
    if !issue_dir.is_dir() {
        return Err(DowError::new("Issue directory does not exist", 1));
    }

    let entries = fs::read_dir(issue_dir)
        .map_err(|e| DowError::new(format!("Failed to read issue directory: {}", e), 1))?;

    let normalized_id = item_id::normalize_full(id);

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") {
            continue;
        }
        if !(name.starts_with("issue_") || name.starts_with("closed_issue_")) {
            continue;
        }

        let content = match fs::read_to_string(entry.path()) {
            Ok(c) => c,
            Err(_) => continue,
        };

        if let Some((line, parsed)) = parse_issue_detail(&content, &normalized_id) {
            return Ok((entry.path(), line, parsed));
        }
    }

    Err(DowError::new(format!("Issue {} not found", id), 1))
}

/// Keep one generated test-failure issue per target and update it from the latest run.
pub(crate) fn sync_test_issue(
    target: &str,
    record: Option<IssueCreateRecord>,
) -> Result<Option<String>, DowError> {
    let issue_dir = doc_root::resolve(crate::core::DOC_DIR).join("issue");
    let title_prefix = format!("Test {} fail:", target);
    let mut existing = None;

    if issue_dir.is_dir() {
        for entry in fs::read_dir(&issue_dir)
            .map_err(|e| DowError::new(format!("Failed to read issue directory: {}", e), 1))?
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md")
                || !(name.starts_with("issue_") || name.starts_with("closed_issue_"))
            {
                continue;
            }
            let Ok(content) = fs::read_to_string(entry.path()) else {
                continue;
            };
            for line in content
                .lines()
                .filter(|line| line.starts_with("- [ ]") || line.starts_with("- [x]"))
            {
                let Some(id) = item_id::extract_from_line(line) else {
                    continue;
                };
                let Some((status_line, parsed)) = parse_issue_detail(&content, &id.full()) else {
                    continue;
                };
                if parsed.issue_type == "test" && parsed.title.starts_with(&title_prefix) {
                    existing = Some((entry.path(), status_line, parsed));
                    break;
                }
            }
            if existing.is_some() {
                break;
            }
        }
    }

    match (record, existing) {
        (Some(record), Some((path, status_line, parsed))) => {
            let content = fs::read_to_string(&path)
                .map_err(|e| DowError::new(format!("Failed to read issue file: {}", e), 1))?;
            let content = content
                .lines()
                .map(|line| {
                    if line == status_line {
                        line.replacen("- [x]", "- [ ]", 1)
                    } else {
                        line.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let content = replace_issue_entry_in_content(
                &content,
                &parsed.id,
                &record.title,
                &record.issue_type,
                &record.severity,
                &record.location,
                &record.desc,
                &record.reproduce,
                "",
                &record.files_modify,
                &record.files_create,
            );
            fs::write(path, content)
                .map(|_| None)
                .map_err(|e| DowError::new(format!("Failed to update test issue: {}", e), 1))
        }
        (Some(record), None) => create_issue_batch(vec![record]).map(|_| None),
        (None, Some((_path, status_line, parsed))) => {
            if status_line.starts_with("- [x]") {
                return Ok(None);
            }
            close_issue(
                &parsed.id,
                Some("The corresponding test issue has been fixed."),
            )?;
            Ok(Some(parsed.id))
        }
        (None, None) => Ok(None),
    }
}

#[derive(Default)]
pub(crate) struct IssueUpdateInput {
    title: Option<String>,
    severity: Option<String>,
    location: Option<String>,
    desc: Option<String>,
    reproduce: Option<String>,
    fix: Option<String>,
    files: Option<IssueFilesInput>,
}

pub(crate) fn update_issue(id: &str, mut input: IssueUpdateInput) -> Result<(), DowError> {
    if let Some(files) = input.files.as_mut() {
        normalize_issue_files(files);
    }

    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, id)?;

    if line_content.starts_with("- [x]") {
        return Err(DowError::new(
            format!("cannot update closed issue {} (use 'reopen' first)", id),
            1,
        ));
    }

    // Merge fields (array fields use incremental logic)
    let new_title = input.title.clone().unwrap_or(parsed.title.clone());
    let new_severity = input.severity.clone().unwrap_or(parsed.severity.clone());
    let new_location = input.location.clone().unwrap_or(parsed.location.clone());
    let new_desc = input.desc.clone().unwrap_or(parsed.description.clone());
    let new_reproduce = input.reproduce.clone().unwrap_or(parsed.reproduce.clone());
    let new_fix = input.fix.clone().unwrap_or(parsed.fix.clone());
    let new_files_modify = match input.files.as_ref().and_then(|files| files.modify.clone()) {
        Some(values) => apply_incremental(values, parsed.files_modify.clone()),
        None => parsed.files_modify.clone(),
    };
    let new_files_create = match input.files.as_ref().and_then(|files| files.create.clone()) {
        Some(values) => apply_incremental(values, parsed.files_create.clone()),
        None => parsed.files_create.clone(),
    };
    if input.files.is_some() && new_files_modify.is_empty() && new_files_create.is_empty() {
        return Err(DowError::new(
            "issue update cannot remove the last files.create/files.modify path",
            2,
        ));
    }

    // Rebuild the entry
    let content = fs::read_to_string(&file_path)
        .map_err(|e| DowError::new(format!("cannot read issue file: {}", e), 1))?;

    let new_content = replace_issue_entry_in_content(
        &content,
        &parsed.id,
        &new_title,
        &parsed.issue_type,
        &new_severity,
        &new_location,
        &new_desc,
        &new_reproduce,
        &new_fix,
        &new_files_modify,
        &new_files_create,
    );

    fs::write(&file_path, &new_content)
        .map_err(|e| DowError::new(format!("cannot write issue file: {}", e), 1))?;

    Ok(())
}

pub(crate) fn parse_issue_update_input(
    input: &reference_spec::InputMap,
    mut errors: ValidationErrors,
) -> Result<IssueUpdateInput, DowError> {
    let contract = reference_spec::issue();
    if input.is_empty() && errors.len() == 0 {
        errors.push(
            "no fields to update; provide at least one of title, severity, location, desc, reproduce, fix, or files",
        );
    }
    if !input.is_empty() {
        let issues = contract.validate_input(&input, reference_spec::EntryPoint::Update);
        report_input_issues(&contract, "", input, &issues, &mut errors);
    }

    let files = match input.get("files") {
        Some(reference_spec::InputValue::Raw(raw)) => match serde_json::from_str::<Value>(raw) {
            Ok(value) => parse_issue_files_value(&value, "files", &mut errors),
            Err(error) => {
                errors.push(format!(
                    "files: invalid JSON at line {}, column {}: {}",
                    error.line(),
                    error.column(),
                    error
                ));
                None
            }
        },
        _ => None,
    };

    errors.finish(
        "issue update",
        "provide a JSON object or CLI fields; run 'dow issue schema' for the accepted issue field names and types",
    )?;

    Ok(IssueUpdateInput {
        title: text_option(input, "title"),
        severity: text_option(input, "severity"),
        location: text_option(input, "location"),
        desc: text_option(input, "desc"),
        reproduce: text_option(input, "reproduce"),
        fix: text_option(input, "fix"),
        files,
    })
}

fn text_option(input: &reference_spec::InputMap, field: &str) -> Option<String> {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => Some(value.clone()),
        _ => None,
    }
}

fn replace_issue_entry_in_content(
    content: &str,
    target_id: &str,
    title: &str,
    issue_type: &str,
    severity: &str,
    location: &str,
    desc: &str,
    reproduce: &str,
    fix: &str,
    files_modify: &[String],
    files_create: &[String],
) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if (line.starts_with("- [ ]") || line.starts_with("- [x]")) && line.contains(target_id) {
            // Preserve checkbox state
            let checkbox = if line.starts_with("- [x]") {
                "- [x]"
            } else {
                "- [ ]"
            };
            result.push(format!("{} {}：{}", checkbox, target_id, title));
            result.push(format!("  - type: {}", issue_type));
            result.push(format!("  - severity: {}", severity));
            result.push(format!("  - location：{}", location));
            result.push(format_multiline_field(desc, "  - description："));
            result.push(format_multiline_field(reproduce, "  - reproduce："));
            result.push(format_multiline_field(fix, "  - fix："));
            if !files_modify.is_empty() || !files_create.is_empty() {
                let modify_str = if files_modify.is_empty() {
                    "[]".to_string()
                } else {
                    format!("[{}]", files_modify.join(", "))
                };
                let create_str = if files_create.is_empty() {
                    "[]".to_string()
                } else {
                    format!("[{}]", files_create.join(", "))
                };
                result.push(format!("  - files_modify: {}", modify_str));
                result.push(format!("  - files_create: {}", create_str));
            }
            // Skip all old content until next issue entry or EOF
            i += 1;
            while i < lines.len() {
                if lines[i].starts_with("- [ ]") || lines[i].starts_with("- [x]") {
                    break;
                }
                i += 1;
            }
            continue;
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

pub(crate) fn update_issue_from_json(
    id: &str,
    object: &serde_json::Map<String, Value>,
) -> Result<(), DowError> {
    let contract = reference_spec::issue();
    let mut errors = ValidationErrors::default();
    let (input, issues) = contract.input_from_json(object, reference_spec::EntryPoint::Update);
    report_input_issues(&contract, "", &input, &issues, &mut errors);
    let input = parse_issue_update_input(&input, errors)?;
    update_issue(id, input)
}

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
