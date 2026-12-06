// Validate workflow documents against the generated field contracts.
//
// Related Docs:
// - [Issue contract](../../references/binary/.dev-doc/issue-spec.toml)
// - [Task contract](../../references/binary/.dev-doc/task-spec.toml)

use crate::core::reference_spec;
use crate::error::DowError;
use std::fs;
use std::path::Path;

/// Validation error
#[derive(Debug, Clone)]
pub struct ValidationError {
    pub file: String,
    pub kind: ErrorKind,
    pub message: String,
    /// Whether it can be auto-fixed by `dow doctor --fix`
    pub fixable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErrorKind {
    BadFilename,
    MissingFrontmatter,
    InvalidFrontmatter,
    MissingRequiredField,
    InvalidFieldValue,
}

// ==================== Validation Logic ====================

/// Validate single issue file
pub fn validate_issue_file(path: &Path) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    // 1. Filename validation
    if let Some(e) = validate_issue_filename(&filename) {
        errors.push(e);
    }

    // 2. Content validation
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return errors,
    };

    errors.extend(validate_issue_content(&filename, &content));
    errors
}

/// Validate single task file
pub fn validate_task_file(path: &Path) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    // 1. Filename validation
    if let Some(e) = validate_task_filename(&filename) {
        errors.push(e);
    }

    // 2. Content validation
    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return errors,
    };

    // doc_root = parent of task file's parent (task/)
    let doc_root = path.parent().and_then(|p| p.parent());
    errors.extend(validate_task_content(&filename, &content, doc_root));
    errors
}

/// Validate only the checklist entry that a claim will target.
/// File-level and sibling-entry errors are intentionally left to `validate_all`.
pub fn validate_claim_target(doc_root: &Path, target_id: &str) -> Vec<ValidationError> {
    let Some(parsed_id) = super::item_id::parse(target_id) else {
        return vec![];
    };
    let normalized_id = parsed_id.full();
    let (subdir, active_prefix, closed_prefix) = match parsed_id.kind {
        super::item_id::ItemKind::Task => ("task", "task_", "done_task_"),
        super::item_id::ItemKind::Issue => ("issue", "issue_", "closed_issue_"),
    };
    let item_dir = doc_root.join(subdir);
    let Ok(entries) = fs::read_dir(&item_dir) else {
        return vec![];
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let filename = entry.file_name().to_string_lossy().to_string();
        if !filename.ends_with(".md")
            || !filename.starts_with(active_prefix)
            || filename.starts_with(closed_prefix)
        {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = content.lines().collect();
        let Some(start) = lines.iter().position(|line| {
            super::item_id::extract_from_line(line).is_some_and(|id| id.full() == normalized_id)
        }) else {
            continue;
        };
        let end = lines[start + 1..]
            .iter()
            .position(|line| line.starts_with("- [ ]") || line.starts_with("- [x]"))
            .map(|offset| start + 1 + offset)
            .unwrap_or(lines.len());
        let item = lines[start..end].join("\n");
        let isolated_content = format!("---\ntitle: claim-target\nnums: 1\n---\n\n{}", item);

        let mut errors = match parsed_id.kind {
            super::item_id::ItemKind::Task => {
                validate_task_content(&filename, &isolated_content, Some(doc_root))
            }
            super::item_id::ItemKind::Issue => validate_issue_content(&filename, &isolated_content),
        };
        // The isolated entry is parsed as item 1. Sequence correctness belongs to global validation.
        errors.retain(|error| !error.message.to_lowercase().contains("sequence"));
        return errors;
    }

    vec![]
}

/// Validate issue filename
/// Valid format: issue_<YYYY-MM-DD>.md
fn validate_issue_filename(filename: &str) -> Option<ValidationError> {
    let stem = filename.strip_suffix(".md")?;
    let Some(date) = stem.strip_prefix("issue_") else {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::BadFilename,
            message: "Filename does not conform to specification (should be issue_<YYYY-MM-DD>.md)"
                .into(),
            fixable: false,
        });
    };

    if !is_valid_date(date) {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::BadFilename,
            message: format!("date '{}' is invalid (expected YYYY-MM-DD)", date),
            fixable: false,
        });
    }

    None
}

/// Validate task filename
/// Valid format: task_<YYYY-MM-DD>.md
fn validate_task_filename(filename: &str) -> Option<ValidationError> {
    let stem = filename.strip_suffix(".md")?;
    let Some(date) = stem.strip_prefix("task_") else {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::BadFilename,
            message: "Invalid filename (expected task_<YYYY-MM-DD>.md)".into(),
            fixable: false,
        });
    };

    if !is_valid_date(date) {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::BadFilename,
            message: format!("date '{}' is invalid (expected YYYY-MM-DD)", date),
            fixable: false,
        });
    }

    None
}

/// Validate issue file content
fn validate_issue_content(filename: &str, content: &str) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    // Check YAML frontmatter
    if !content.starts_with("---") {
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::MissingFrontmatter,
            message: "Missing YAML frontmatter (---)".into(),
            fixable: true,
        });
    } else if content[3..].find("---").is_none() {
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFrontmatter,
            message: "Malformed YAML frontmatter: opening `---` has no closing `---`".into(),
            fixable: false,
        });
    } else {
        let fm = extract_frontmatter(content);
        // nums field
        if extract_fm_value(&fm, "nums").is_none() {
            errors.push(ValidationError {
                file: filename.to_string(),
                kind: ErrorKind::MissingRequiredField,
                message: "frontmatter missing nums field".into(),
                fixable: true,
            });
        }
    }
    // Check each issue item against the compile-time contract
    let mut in_item = false;
    let mut item_title = String::new();
    let mut found: reference_spec::InputMap = reference_spec::InputMap::new();
    let mut expected_issue_seq = 1u32;

    for line in content.lines() {
        if line.starts_with("- [ ]") || line.starts_with("- [x]") {
            if in_item {
                check_issue_item(filename, &item_title, &found, &mut errors);
            }
            in_item = true;
            item_title = line[5..].trim().to_string();
            found.clear();
            // Validate issue sequence: ISSUE-I + digits
            if let Some(e) = validate_issue_item_seq(&item_title, expected_issue_seq, filename) {
                errors.push(e);
            }
            expected_issue_seq += 1;
            continue;
        }
        if !in_item {
            continue;
        }
        let trimmed = line.trim().trim_start_matches("- ");
        let Some((key, value)) = trimmed.split_once([':', '：']) else {
            continue;
        };
        let Some(field) = issue_field_spec(key.trim()) else {
            continue;
        };
        found.insert(
            field.name,
            reference_spec::InputValue::Text(value.trim().to_string()),
        );
    }
    if in_item {
        check_issue_item(filename, &item_title, &found, &mut errors);
    }

    errors
}

/// Field names a stored issue entry must carry, per the compile-time contract.
fn issue_field_spec(name: &str) -> Option<&'static reference_spec::FieldSpec> {
    reference_spec::issue().field(name)
}

/// Check one stored issue entry against the contract.
fn check_issue_item(
    filename: &str,
    title: &str,
    found: &reference_spec::InputMap,
    errors: &mut Vec<ValidationError>,
) {
    for issue in reference_spec::issue().validate_entry(found) {
        let fixable = issue.field == "type";
        let message = match issue.problem {
            reference_spec::Problem::Missing => {
                format!("issue item '{}' missing {} field", title, issue.field)
            }
            _ => format!(
                "issue item '{}' has an invalid {} value",
                title, issue.field
            ),
        };
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::MissingRequiredField,
            message,
            fixable,
        });
    }
}

/// Validate task file content
fn validate_task_content(
    filename: &str,
    content: &str,
    doc_root: Option<&Path>,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    // Check YAML frontmatter
    if !content.starts_with("---") {
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::MissingFrontmatter,
            message: "Missing YAML frontmatter (---)".into(),
            fixable: true,
        });
    } else if content[3..].find("---").is_none() {
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFrontmatter,
            message: "Malformed YAML frontmatter: opening `---` has no closing `---`".into(),
            fixable: false,
        });
    } else {
        let fm = extract_frontmatter(content);
        if extract_fm_value(&fm, "title").is_none() {
            errors.push(ValidationError {
                file: filename.to_string(),
                kind: ErrorKind::MissingRequiredField,
                message: "frontmatter missing title field".into(),
                fixable: true,
            });
        }
        if extract_fm_value(&fm, "nums").is_none() {
            errors.push(ValidationError {
                file: filename.to_string(),
                kind: ErrorKind::MissingRequiredField,
                message: "frontmatter missing nums field".into(),
                fixable: true,
            });
        }
    }

    // Check required fields and sequence for each task item
    let mut in_item = false;
    let mut item_title = String::new();
    let mut found: reference_spec::InputMap = reference_spec::InputMap::new();
    let mut expected_task_seq = 1u32;
    let mut task_refs: Vec<String> = Vec::new();
    let mut pending_list: Option<&'static str> = None;
    for line in content.lines() {
        if line.starts_with("- [ ]") || line.starts_with("- [x]") {
            // check previous item
            check_task_item_fields(filename, &item_title, &found, &mut errors);
            in_item = true;
            item_title = line[5..].trim().to_string();
            found.clear();
            pending_list = None;
            // Validate task sequence: TASK-T + digits
            if let Some(e) = validate_task_item_seq(&item_title, expected_task_seq, filename) {
                errors.push(e);
            }
            expected_task_seq += 1;
        } else if in_item {
            let trimmed = line.trim_start().trim_start_matches("- ");
            let parsed = trimmed.split_once([':', '：']);
            if let Some((key, value)) = parsed {
                let key = key.trim();
                let value = value.trim();
                if key == "refs" {
                    match serde_json::from_str::<Vec<String>>(value) {
                        Ok(refs) => {
                            task_refs.extend(
                                refs.iter()
                                    .filter(|entry| entry.trim().starts_with("SPEC-"))
                                    .cloned(),
                            );
                            found.insert("refs", reference_spec::InputValue::Values(refs));
                        }
                        Err(_) => {
                            found.insert(
                                "refs",
                                reference_spec::InputValue::Text(value.to_string()),
                            );
                        }
                    }
                    pending_list = None;
                    continue;
                }
                // Contract fields are collected generically, never by name.
                if let Some(field) = reference_spec::task().field(key) {
                    if field.kind == reference_spec::FieldKind::Array {
                        // List fields are stored either inline or as "- item" lines.
                        let items: Vec<String> = value
                            .split(',')
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(str::to_string)
                            .collect();
                        found.insert(field.name, reference_spec::InputValue::Values(items));
                        pending_list = Some(field.name);
                    } else {
                        found.insert(
                            field.name,
                            reference_spec::InputValue::Text(value.to_string()),
                        );
                        pending_list = None;
                    }
                }
            } else if let Some(name) = pending_list {
                if let Some(reference_spec::InputValue::Values(items)) = found.get_mut(name) {
                    items.push(trimmed.trim().to_string());
                }
            }
        }
    }
    // Last item
    check_task_item_fields(filename, &item_title, &found, &mut errors);

    // Validate all SPEC-* sources against definitions, never mere mentions.
    if !task_refs.is_empty() {
        if let Some(root) = doc_root {
            let spec_path = root.join("SPEC.md");
            match fs::read_to_string(&spec_path) {
                Ok(content) => {
                    let spec_ids = super::task_refs::spec_definitions(&content);
                    for r in &task_refs {
                        if !spec_ids.contains(r.trim()) {
                            errors.push(ValidationError {
                                file: filename.to_string(),
                                kind: ErrorKind::InvalidFieldValue,
                                message: format!(
                                    "refs reference '{}' does not exist in SPEC.md",
                                    r
                                ),
                                fixable: false,
                            });
                        }
                    }
                }
                Err(error) => errors.push(ValidationError {
                    file: filename.to_string(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "cannot validate SPEC-* refs: failed to read SPEC.md: {error}"
                    ),
                    fixable: false,
                }),
            }
        }
    }

    errors
}

/// Check one stored task entry against the compile-time contract.
fn check_task_item_fields(
    filename: &str,
    item_title: &str,
    found: &reference_spec::InputMap,
    errors: &mut Vec<ValidationError>,
) {
    if item_title.is_empty() {
        return;
    }
    for issue in reference_spec::task().validate_entry(found) {
        let message = match issue.problem {
            reference_spec::Problem::Missing => format!(
                "task '{}' missing required field '{}'",
                item_title, issue.field
            ),
            _ if issue.field == "refs" => format!(
                "task '{}' refs must be a JSON string list with at least one non-empty source or requirement and no blank entries; run `dow doctor --fix --global` to migrate legacy sources",
                item_title
            ),
            _ => format!(
                "task '{}' {} value is invalid",
                item_title, issue.field
            ),
        };
        errors.push(ValidationError {
            file: filename.to_string(),
            kind: match issue.problem {
                reference_spec::Problem::Missing => ErrorKind::MissingRequiredField,
                _ => ErrorKind::InvalidFieldValue,
            },
            message,
            fixable: false,
        });
    }
}

/// Validate all issue files in directory
pub fn validate_all_issues(doc_root: &Path) -> Vec<ValidationError> {
    let issue_dir = doc_root.join("issue");
    if !issue_dir.is_dir() {
        return vec![];
    }

    let mut all_errors = Vec::new();
    let mut all_issue_ids: Vec<(u32, String)> = Vec::new();

    if let Ok(entries) = fs::read_dir(&issue_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".md")
                && (name.starts_with("issue_") || name.starts_with("closed_issue_"))
            {
                all_errors.extend(validate_issue_file(&entry.path()));
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    for line in content.lines() {
                        if let Some(parsed) = super::item_id::extract_from_line(line) {
                            if parsed.kind == super::item_id::ItemKind::Issue {
                                all_issue_ids.push((parsed.num(), name.clone()));
                            }
                        }
                    }
                }
            }
        }
    }

    // Global sequence continuity check
    if !all_issue_ids.is_empty() {
        all_issue_ids.sort_by_key(|(num, _)| *num);

        for i in 1..all_issue_ids.len() {
            if all_issue_ids[i].0 == all_issue_ids[i - 1].0 {
                all_errors.push(ValidationError {
                    file: all_issue_ids[i].1.clone(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "Duplicate issue sequence: ISSUE-I{:03} found in {} and {}",
                        all_issue_ids[i].0,
                        all_issue_ids[i - 1].1,
                        all_issue_ids[i].1
                    ),
                    fixable: false,
                });
            }
        }

        for (idx, (num, filename)) in all_issue_ids.iter().enumerate() {
            let expected = idx as u32 + 1;
            if *num != expected {
                all_errors.push(ValidationError {
                    file: filename.clone(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "Issue global sequence not continuous: expected ISSUE-I{:03}, got ISSUE-I{:03}",
                        expected, num
                    ),
                    fixable: false,
                });
                break;
            }
        }
    }

    all_errors
}

/// Validate all task files in directory
pub fn validate_all_tasks(doc_root: &Path) -> Vec<ValidationError> {
    let task_dir = doc_root.join("task");
    if !task_dir.is_dir() {
        return vec![];
    }

    let mut all_errors = Vec::new();
    let mut all_task_ids: Vec<(u32, String)> = Vec::new(); // (id_num, filename)

    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".md")
                && (name.starts_with("task_") || name.starts_with("done_task_"))
            {
                all_errors.extend(validate_task_file(&entry.path()));
                // collect all task IDs
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    for line in content.lines() {
                        if let Some(parsed) = super::item_id::extract_from_line(line) {
                            if parsed.kind == super::item_id::ItemKind::Task {
                                all_task_ids.push((parsed.num(), name.clone()));
                            }
                        }
                    }
                }
            }
        }
    }

    // Global sequence continuity check: verify 1..N after sort
    if !all_task_ids.is_empty() {
        all_task_ids.sort_by_key(|(num, _)| *num);

        // check duplicates
        for i in 1..all_task_ids.len() {
            if all_task_ids[i].0 == all_task_ids[i - 1].0 {
                all_errors.push(ValidationError {
                    file: all_task_ids[i].1.clone(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "Duplicate task sequence: TASK-T{:03} found in {} and {}",
                        all_task_ids[i].0,
                        all_task_ids[i - 1].1,
                        all_task_ids[i].1
                    ),
                    fixable: false,
                });
            }
        }

        // check continuity: from 1 to max
        for (idx, (num, filename)) in all_task_ids.iter().enumerate() {
            let expected = idx as u32 + 1;
            if *num != expected {
                all_errors.push(ValidationError {
                    file: filename.clone(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "Task global sequence not continuous: expected TASK-T{:03}, got TASK-T{:03}",
                        expected, num
                    ),
                    fixable: false,
                });
                break; // report first gap only
            }
        }
    }

    all_errors
}

/// Validate SPEC-AC sequence is monotonically increasing
pub fn validate_spec(doc_root: &Path) -> Vec<ValidationError> {
    let spec_file = doc_root.join("SPEC.md");
    if !spec_file.exists() {
        return vec![];
    }

    let content = match fs::read_to_string(&spec_file) {
        Ok(c) => c,
        Err(_) => return vec![],
    };

    let mut errors = Vec::new();
    let mut expected_seq = 1u32;

    for line in content.lines() {
        let trimmed = line.trim_start_matches("- ").trim();
        if let Some(rest) = trimmed.strip_prefix("SPEC-AC-") {
            // extract sequence number
            let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if num_str.is_empty() {
                errors.push(ValidationError {
                    file: "SPEC.md".into(),
                    kind: ErrorKind::InvalidFieldValue,
                    message: format!(
                        "SPEC-AC sequence format invalid: SPEC-AC-{}",
                        rest.chars().take(10).collect::<String>()
                    ),
                    fixable: false,
                });
                continue;
            }
            if let Ok(actual) = num_str.parse::<u32>() {
                if actual != expected_seq {
                    errors.push(ValidationError {
                        file: "SPEC.md".into(),
                        kind: ErrorKind::InvalidFieldValue,
                        message: format!(
                            "SPEC-AC sequence not continuous: expected SPEC-AC-{:03}, got SPEC-AC-{:03}",
                            expected_seq, actual
                        ),
                        fixable: false,
                    });
                }
                expected_seq = actual + 1;
            }
        }
    }

    errors
}

/// Validate all .dev-doc files
/// Includes: STATUS.yaml, task/issue content, SPEC sequence, illegal files
pub fn validate_all(doc_root: &Path) -> Vec<ValidationError> {
    let mut errors = validate_status_yaml(doc_root);
    errors.extend(validate_all_issues(doc_root));
    errors.extend(validate_all_tasks(doc_root));
    errors.extend(validate_spec(doc_root));
    errors.extend(validate_no_illegal_files(doc_root));
    errors
}

/// Validate STATUS.yaml required fields and enum values
fn validate_status_yaml(doc_root: &Path) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let status_file = doc_root.join("STATUS.yaml");
    if !status_file.exists() {
        errors.push(ValidationError {
            file: "STATUS.yaml".into(),
            kind: ErrorKind::MissingRequiredField,
            message: "STATUS.yaml does not exist".into(),
            fixable: false,
        });
        return errors;
    }

    let content = match fs::read_to_string(&status_file) {
        Ok(c) => c,
        Err(_) => return errors,
    };

    let mut map = std::collections::BTreeMap::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(pos) = trimmed.find(':') {
            let key = trimmed[..pos].trim().to_string();
            let value = trimmed[pos + 1..].trim().to_string();
            map.insert(key, value);
        }
    }

    for field in &["name", "phase", "mode", "updated", "started"] {
        if !map.contains_key(*field) || map[*field].is_empty() {
            errors.push(ValidationError {
                file: "STATUS.yaml".into(),
                kind: ErrorKind::MissingRequiredField,
                message: format!("Missing required field: {}", field),
                fixable: false,
            });
        }
    }

    if let Some(phase) = map.get("phase") {
        let valid = ["PRD", "SPEC", "TASK", "DEV", "TEST", "DONE"];
        if !phase.is_empty() && !valid.contains(&phase.as_str()) {
            errors.push(ValidationError {
                file: "STATUS.yaml".into(),
                kind: ErrorKind::InvalidFieldValue,
                message: format!(
                    "phase '{}' is invalid (valid values: {})",
                    phase,
                    valid.join("/")
                ),
                fixable: false,
            });
        }
    }

    if let Some(mode) = map.get("mode") {
        let valid_pattern = mode == "full"
            || mode == "quick"
            || mode == "fast"
            || mode == "mvp"
            || mode.starts_with("audit/");
        if !mode.is_empty() && !valid_pattern {
            errors.push(ValidationError {
                file: "STATUS.yaml".into(),
                kind: ErrorKind::InvalidFieldValue,
                message: format!(
                    "mode '{}' is invalid (valid values: full/quick/fast/mvp/audit/*)",
                    mode
                ),
                fixable: false,
            });
        }
    }

    errors
}

/// Detect non-workflow files in .dev-doc/<branch>/
fn validate_no_illegal_files(doc_root: &Path) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    let valid_top_files = [
        "PRD.md",
        "SPEC.md",
        "TEST.md",
        "BRAINSTORM.md",
        "CHANGELOG.md",
        "STATUS.yaml",
        "claim.lock",
        ".lock",
    ];
    let valid_subdirs = ["task", "issue"];

    let ignored = build_ignore_set(doc_root);

    if let Ok(entries) = fs::read_dir(doc_root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if should_ignore(&name, &ignored) {
                continue;
            }
            let path = entry.path();

            if path.is_file() {
                if !valid_top_files.contains(&name.as_str()) {
                    errors.push(ValidationError {
                        file: name,
                        kind: ErrorKind::BadFilename,
                        message: "Non-workflow file not allowed in .dev-doc (valid: PRD.md, SPEC.md, TEST.md, BRAINSTORM.md, CHANGELOG.md, STATUS.yaml)".into(),
                        fixable: false,
                    });
                }
            } else if path.is_dir() {
                if !valid_subdirs.contains(&name.as_str()) {
                    errors.push(ValidationError {
                        file: name,
                        kind: ErrorKind::BadFilename,
                        message:
                            "Non-workflow directory not allowed in .dev-doc (valid: task/, issue/)"
                                .into(),
                        fixable: false,
                    });
                }
            }
        }
    }

    // Check task/ file naming
    let task_dir = doc_root.join("task");
    if task_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&task_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if should_ignore(&name, &ignored) {
                    continue;
                }
                if entry.path().is_file() {
                    if !(name.starts_with("task_") && name.ends_with(".md")) {
                        errors.push(ValidationError {
                            file: format!("task/{}", name),
                            kind: ErrorKind::BadFilename,
                            message: "Only task_*.md files allowed in task/".into(),
                            fixable: false,
                        });
                    }
                }
            }
        }
    }

    // Check issue/ file naming
    let issue_dir = doc_root.join("issue");
    if issue_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&issue_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if should_ignore(&name, &ignored) {
                    continue;
                }
                if entry.path().is_file() {
                    if !(name.starts_with("issue_") && name.ends_with(".md")) {
                        errors.push(ValidationError {
                            file: format!("issue/{}", name),
                            kind: ErrorKind::BadFilename,
                            message: "Only issue_*.md files allowed in issue/".into(),
                            fixable: false,
                        });
                    }
                }
            }
        }
    }

    errors
}

/// Format errors as human-readable output
pub fn format_errors_human(errors: &[ValidationError]) -> String {
    if errors.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    out.push_str(&format!(
        "[dev-flow] Document validation failed ({} errors):\n",
        errors.len()
    ));
    for e in errors {
        let fixable_hint = if e.fixable { " [fixable]" } else { "" };
        out.push_str(&format!("  - {}：{}{}\n", e.file, e.message, fixable_hint));
    }
    out.push_str("\nHint: run `dow doctor --fix` to auto-fix fixable issues.\n");
    out
}

/// Build the unified failure for a document validation run.
///
/// Every caller that validates documents returns this error unchanged, so the
/// message text, exit code, and repair hint stay identical across commands.
pub fn validation_error(errors: &[ValidationError]) -> DowError {
    DowError::new(format_errors_human(errors), 1)
}

/// Validate every document under `doc_root` and fail with the unified error.
pub fn ensure_valid(doc_root: &Path) -> Result<(), DowError> {
    let errors = validate_all(doc_root);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(validation_error(&errors))
    }
}

/// Validate the issue documents under `doc_root` and fail with the unified error.
pub fn ensure_valid_issues(doc_root: &Path) -> Result<(), DowError> {
    let errors = validate_all_issues(doc_root);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(validation_error(&errors))
    }
}

// ==================== Utility functions ====================

fn is_valid_date(s: &str) -> bool {
    // YYYY-MM-DD
    if s.len() != 10 {
        return false;
    }
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
}

fn extract_frontmatter(content: &str) -> String {
    if !content.starts_with("---") {
        return String::new();
    }
    if let Some(end) = content[3..].find("---") {
        content[3..3 + end].to_string()
    } else {
        String::new()
    }
}

fn extract_fm_value(fm: &str, key: &str) -> Option<String> {
    for line in fm.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(&format!("{}:", key)) {
            let val = rest.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Validate issue item sequence format (continuity checked globally)
fn validate_issue_item_seq(title: &str, _expected: u32, filename: &str) -> Option<ValidationError> {
    let prefix = "ISSUE-I";
    if !title.starts_with(prefix) {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFieldValue,
            message: format!(
                "Invalid issue item sequence (expected ISSUE-I00N: prefix): '{}'",
                title.chars().take(30).collect::<String>()
            ),
            fixable: false,
        });
    }
    let rest = &title[prefix.len()..];
    let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if num_str.is_empty() {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFieldValue,
            message: format!(
                "Issue item sequence missing number: '{}'",
                title.chars().take(30).collect::<String>()
            ),
            fixable: false,
        });
    }
    None
}

/// Validate task item sequence format (continuity checked globally)
fn validate_task_item_seq(title: &str, _expected: u32, filename: &str) -> Option<ValidationError> {
    let prefix = "TASK-T";
    if !title.starts_with(prefix) {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFieldValue,
            message: format!(
                "Invalid task item sequence (expected TASK-T00N: prefix): '{}'",
                title.chars().take(30).collect::<String>()
            ),
            fixable: false,
        });
    }
    let rest = &title[prefix.len()..];
    let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if num_str.is_empty() {
        return Some(ValidationError {
            file: filename.to_string(),
            kind: ErrorKind::InvalidFieldValue,
            message: format!(
                "Task item sequence missing number: '{}'",
                title.chars().take(30).collect::<String>()
            ),
            fixable: false,
        });
    }
    None
}

// ==================== Ignore rules ====================

const OS_GENERATED_FILES: &[&str] = &[".DS_Store", "Thumbs.db", "desktop.ini", "ehthumbs.db"];

struct IgnoreSet {
    patterns: Vec<String>,
}

/// Parse .gitignore patterns, merge with OS-generated file list
fn build_ignore_set(doc_root: &Path) -> IgnoreSet {
    let mut patterns = Vec::new();

    // Walk up to find .gitignore (ancestor of doc_root)
    let mut search = doc_root.to_path_buf();
    loop {
        let gitignore = search.join(".gitignore");
        if gitignore.is_file() {
            if let Ok(content) = fs::read_to_string(&gitignore) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        continue;
                    }
                    patterns.push(trimmed.to_string());
                }
            }
            break;
        }
        if !search.pop() {
            break;
        }
    }

    IgnoreSet { patterns }
}

/// Check if filename should be ignored
fn should_ignore(name: &str, ignore_set: &IgnoreSet) -> bool {
    // Skip OS-generated files
    if OS_GENERATED_FILES.contains(&name) {
        return true;
    }

    // Match .gitignore patterns (simplified: exact match or suffix wildcard)
    for pattern in &ignore_set.patterns {
        let pat = pattern.trim_end_matches('/');
        if pat == name {
            return true;
        }
        // *.ext wildcard
        if let Some(ext) = pat.strip_prefix("*.") {
            if name.ends_with(&format!(".{}", ext)) {
                return true;
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Regression: a frontmatter block with an opening `---` but no closing
    /// `---` must be reported as InvalidFrontmatter (not misreported as a
    /// missing required field).
    #[test]
    fn test_unclosed_frontmatter_reported_as_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("issue_2026-01-01.md");
        // Opening delimiter present, but no closing `---` anywhere.
        fs::write(
            &path,
            "---\nnums: 1\nthis never closes\n- [ ] ISSUE-I001: x\n",
        )
        .unwrap();

        let errors = validate_issue_file(&path);
        assert!(
            errors
                .iter()
                .any(|e| e.kind == ErrorKind::InvalidFrontmatter),
            "expected InvalidFrontmatter for unclosed frontmatter, got: {:?}",
            errors.iter().map(|e| &e.kind).collect::<Vec<_>>()
        );
    }

    /// Sanity: a well-formed frontmatter (opening + closing `---`) must NOT
    /// be flagged InvalidFrontmatter.
    #[test]
    fn test_well_formed_frontmatter_not_invalid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("issue_2026-01-02.md");
        fs::write(&path, "---\nnums: 1\n---\n\n- [ ] ISSUE-I002: y\n").unwrap();

        let errors = validate_issue_file(&path);
        assert!(
            !errors
                .iter()
                .any(|e| e.kind == ErrorKind::InvalidFrontmatter),
            "well-formed frontmatter must not be InvalidFrontmatter, got: {:?}",
            errors.iter().map(|e| &e.kind).collect::<Vec<_>>()
        );
    }
}
