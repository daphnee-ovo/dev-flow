// FrameworkTree
// issue.rs
// ├── struct IssueListItem
// ├── struct IssueFilesOutput
// ├── struct IssueShowOutput
// ├── struct IssueReopenPreview
// ├── struct IssueFilesInput
// ├── struct IssueCreateRecord
// ├── run()
// ├── create()
// ├── resolve_issue_create_input()
// ├── value_text()
// ├── report_input_issues()
// ├── record_from_input()
// ├── files_from_input()
// ├── normalize_issue_files()
// ├── parse_issue_files_value()
// ├── read_issue_stdin_if_available()
// ├── render_issue_entry()
// ├── create_issue_batch()
// ├── struct IssueUpdateInput
// ├── update()
// ├── resolve_issue_update_input()
// ├── text_option()
// ├── format_multiline_field()
// ├── replace_issue_entry_in_content()
// ├── struct IssueRemoveImpact
// ├── struct IssueRenumberEntry
// ├── remove()
// ├── remove_issue_entry()
// ├── update_issue_frontmatter_nums()
// ├── generate_irm_token()
// ├── list()
// ├── show_value()
// ├── close_multi()
// ├── close()
// ├── reopen()
// ├── schema()
// ├── struct ParsedIssueItem
// ├── find_issue_by_id()
// ├── next_issue_id()
// ├── generate_iro_token()
// └── parse_issue_items()

// dow/src/commands/
// ├── issue.rs  -- dow issue (issue resource management)
//    ├── run()             -- dispatch subcommands
//    ├── create()          -- create issue from flags or stdin JSON
//    ├── list()            -- list open/all issues
//    ├── show()            -- show issue details by ID
//    ├── close()           -- close issue by ID
//    ├── reopen()          -- reopen closed issue (with token confirmation)
//    ├── schema()          -- output issue field JSON schema
//    ├── parse_issue_items()
//    ├── find_issue_by_id()
//    ├── next_issue_id()
//    ├── next_file_seq()
//    ├── generate_iro_token()
//
// Related Docs:
// - [ISSUE Specification](../../references/binary/.dev-doc/ISSUE.md)

use crate::cli::{
    IssueCommands, IssueCreateArgs, IssueListArgs, IssueRemoveArgs, IssueReopenArgs,
    IssueUpdateArgs,
};
use crate::commands::input_validation::{
    field_path, invalid_json_error, object, optional_string_array, unknown_fields, ValidationErrors,
};
use crate::commands::task::{expand_file_list, parse_inline_list};
use crate::core::{claim, doc_root, doc_validator, item_id, reference_spec};
use crate::error::DowError;
use crate::output;
use chrono::Local;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Read as IoRead;
use std::path::PathBuf;

#[derive(Serialize)]
struct IssueListItem {
    #[serde(skip_serializing_if = "String::is_empty")]
    id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    title: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    issue_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    severity: String,
    #[serde(skip)]
    closed: bool,
}

#[derive(Serialize)]
struct IssueFilesOutput {
    create: Vec<String>,
    modify: Vec<String>,
}

#[derive(Serialize)]
struct IssueShowOutput {
    id: String,
    title: String,
    #[serde(rename = "type")]
    issue_type: String,
    severity: String,
    location: String,
    description: String,
    reproduce: String,
    fix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<IssueFilesOutput>,
    status: String,
    file: String,
}

#[derive(Serialize)]
struct IssueReopenPreview {
    id: String,
    impact: String,
    confirm_token: String,
    command: String,
}

#[derive(Default, Clone)]
struct IssueFilesInput {
    create: Option<Vec<String>>,
    modify: Option<Vec<String>>,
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

pub fn run(command: IssueCommands, human: bool) -> Result<i32, DowError> {
    match command {
        IssueCommands::Create(args) => create(args, human),
        IssueCommands::Update(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            update(args)
        }
        IssueCommands::Remove(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            remove(args, human)
        }
        IssueCommands::List(args) => list(args, human),
        IssueCommands::Show {
            ids,
            verbose,
            fields,
        } => {
            crate::commands::show::run(ids, Some(item_id::ItemKind::Issue), human, verbose, fields)
        }
        IssueCommands::Close { ids } => {
            let ids: Vec<String> = ids.iter().map(|id| item_id::normalize_full(id)).collect();
            close_multi(&ids)
        }
        IssueCommands::Reopen(args) => {
            let mut args = args;
            args.id = item_id::normalize_full(&args.id);
            reopen(args, human)
        }
        IssueCommands::Schema => schema(human),
    }
}

fn create(args: IssueCreateArgs, _human: bool) -> Result<i32, DowError> {
    let records = resolve_issue_create_input(args)?;
    if records.is_empty() {
        return Err(DowError::new(
            "no issue input provided; use CLI options (--title, --severity, --location, --desc, --reproduce, --type, --file) or pipe an issue JSON object/array to stdin",
            2,
        ));
    }

    let ids = create_issue_batch(records)?;

    for id in ids {
        println!("{}", id);
    }

    Ok(0)
}

fn resolve_issue_create_input(args: IssueCreateArgs) -> Result<Vec<IssueCreateRecord>, DowError> {
    let contract = reference_spec::issue();
    let cli_input = args.into_input();
    let stdin_data = read_issue_stdin_if_available();
    if stdin_data.is_some() && !cli_input.is_empty() {
        return Err(DowError::new(
            "cannot combine issue CLI options with stdin JSON; use one input source",
            2,
        ));
    }

    let mut errors = ValidationErrors::default();
    let mut records = Vec::new();

    if let Some(data) = stdin_data {
        let value: Value = serde_json::from_str(&data).map_err(|error| {
            invalid_json_error(
                "issue create stdin",
                &error,
                "expected one issue object or an array of issue objects; run 'dow issue schema' for the required fields",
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
            report_input_issues(&contract, &path, &input, &conversion_issues, &mut errors);
            let record = validate_issue_create_map(&path, &input, &mut errors);
            if errors.len() == before {
                if let Some(record) = record {
                    records.push(record);
                }
            }
        }
    } else if !cli_input.is_empty() {
        if let Some(record) = validate_issue_create_map("", &cli_input, &mut errors) {
            records.push(record);
        }
    }

    errors.finish(
        "issue create",
        "run 'dow issue schema' for the complete field contract, or pipe a JSON object with the required fields to stdin",
    )?;
    Ok(records)
}

fn validate_issue_create_map(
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

fn value_text(input: &reference_spec::InputMap, field: &str) -> String {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => value.clone(),
        Some(reference_spec::InputValue::Values(values)) => values.join(", "),
        Some(reference_spec::InputValue::Raw(raw)) => raw.clone(),
        Some(reference_spec::InputValue::Bool(value)) => value.to_string(),
        None => String::new(),
    }
}

fn report_input_issues(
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

fn normalize_issue_files(files: &mut IssueFilesInput) {
    if let Some(values) = files.create.take() {
        files.create = Some(expand_file_list(values));
    }
    if let Some(values) = files.modify.take() {
        files.modify = Some(expand_file_list(values));
    }
}

fn parse_issue_files_value(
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

fn read_issue_stdin_if_available() -> Option<String> {
    use std::io::IsTerminal;

    if std::io::stdin().is_terminal() {
        return None;
    }

    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).ok()?;
    if buf.trim().is_empty() {
        None
    } else {
        Some(buf)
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

// ─── Update ─────────────────────────────────────────────────────────────────

#[derive(Default)]
struct IssueUpdateInput {
    title: Option<String>,
    severity: Option<String>,
    location: Option<String>,
    desc: Option<String>,
    reproduce: Option<String>,
    fix: Option<String>,
    files: Option<IssueFilesInput>,
}

fn update(args: IssueUpdateArgs) -> Result<i32, DowError> {
    let id = args.id.clone();
    let mut input = resolve_issue_update_input(args)?;

    if let Some(files) = input.files.as_mut() {
        normalize_issue_files(files);
    }

    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, &id)?;

    if line_content.starts_with("- [x]") {
        return Err(DowError::new(
            format!("cannot update closed issue {} (use 'reopen' first)", id),
            1,
        ));
    }

    // Merge fields (array fields use incremental logic)
    use crate::commands::task::apply_incremental;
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

    Ok(0)
}

fn resolve_issue_update_input(args: IssueUpdateArgs) -> Result<IssueUpdateInput, DowError> {
    let contract = reference_spec::issue();
    let cli_input = args.into_input();
    let stdin_data = read_issue_stdin_if_available();
    if stdin_data.is_some() && !cli_input.is_empty() {
        return Err(DowError::new(
            "cannot combine issue update CLI options with stdin JSON; use one input source",
            2,
        ));
    }

    let mut errors = ValidationErrors::default();
    let input = if let Some(data) = stdin_data {
        let value: Value = serde_json::from_str(&data).map_err(|error| {
            invalid_json_error(
                "issue update stdin",
                &error,
                "expected one JSON object containing only fields to update",
            )
        })?;
        match value {
            Value::Object(object) => {
                let (input, issues) =
                    contract.input_from_json(&object, reference_spec::EntryPoint::Update);
                report_input_issues(&contract, "", &input, &issues, &mut errors);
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
            "no fields to update; provide at least one of title, severity, location, desc, reproduce, fix, or files",
        );
    }
    if !input.is_empty() {
        let issues = contract.validate_input(&input, reference_spec::EntryPoint::Update);
        report_input_issues(&contract, "", &input, &issues, &mut errors);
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
        title: text_option(&input, "title"),
        severity: text_option(&input, "severity"),
        location: text_option(&input, "location"),
        desc: text_option(&input, "desc"),
        reproduce: text_option(&input, "reproduce"),
        fix: text_option(&input, "fix"),
        files,
    })
}

fn text_option(input: &reference_spec::InputMap, field: &str) -> Option<String> {
    match input.get(field) {
        Some(reference_spec::InputValue::Text(value)) => Some(value.clone()),
        _ => None,
    }
}

/// 多行字段格式化：第一行紧跟 prefix，后续行用 4 空格缩进续行
fn format_multiline_field(value: &str, prefix: &str) -> String {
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

// ─── Remove ─────────────────────────────────────────────────────────────────

#[derive(Serialize)]
struct IssueRemoveImpact {
    id: String,
    title: String,
    renumber: Vec<IssueRenumberEntry>,
    confirm_token: String,
    command: String,
}

#[derive(Serialize)]
struct IssueRenumberEntry {
    from: String,
    to: String,
}

fn remove(args: IssueRemoveArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, &args.id)?;

    if line_content.starts_with("- [x]") {
        return Err(DowError::new(
            format!(
                "cannot remove closed issue {} (only open issues can be removed)",
                args.id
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

    match args.confirm {
        None => {
            let token = generate_irm_token(&args.id);
            let impact = IssueRemoveImpact {
                id: parsed.id.clone(),
                title: parsed.title.clone(),
                renumber,
                confirm_token: token.clone(),
                command: format!("dow issue remove {} --confirm {}", args.id, token),
            };
            if human {
                println!("[dev-flow] Remove impact for {}", parsed.id);
                println!("  title: {}", impact.title);
                if !impact.renumber.is_empty() {
                    println!("  renumber:");
                    for r in &impact.renumber {
                        println!("    {} → {}", r.from, r.to);
                    }
                }
                println!("  confirm: {}", impact.command);
            } else {
                output::print_json(&impact);
            }
            Ok(0)
        }
        Some(ref token) => {
            if !token.starts_with("IRM-") || token.len() != 10 {
                return Err(DowError::new(
                    "invalid confirmation token format (expected IRM-xxxxxx)",
                    2,
                ));
            }
            let expected = generate_irm_token(&args.id);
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

            Ok(0)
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

fn update_issue_frontmatter_nums(content: &str, new_count: usize) -> String {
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

fn generate_irm_token(id: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    "irm-salt".hash(&mut hasher);
    let hash = hasher.finish();
    format!("IRM-{:06x}", hash & 0xFFFFFF)
}

// ─── List ────────────────────────────────────────────────────────────────────

fn list(args: IssueListArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let validation_errors = doc_validator::validate_all_issues(&doc_root_path);
    if !validation_errors.is_empty() {
        let msg = doc_validator::format_errors_human(&validation_errors);
        return Err(DowError::new(msg, 1));
    }

    let mut items: Vec<IssueListItem> = Vec::new();

    if issue_dir.is_dir() {
        if let Ok(files) = fs::read_dir(&issue_dir) {
            let mut file_list: Vec<_> = files
                .flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    if args.all {
                        (name.starts_with("issue_") || name.starts_with("closed_issue_"))
                            && name.ends_with(".md")
                    } else {
                        name.starts_with("issue_") && name.ends_with(".md")
                    }
                })
                .collect();
            file_list.sort_by_key(|e| e.file_name());

            for entry in file_list {
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    for item in parse_issue_items(&content) {
                        if args.all || !item.closed {
                            items.push(item);
                        }
                    }
                }
            }
        }
    }

    items.sort_by(|a, b| a.id.cmp(&b.id));

    if human {
        if items.is_empty() {
            if args.all {
                println!("[dev-flow] No issues found");
            } else {
                println!("[dev-flow] No open issues");
            }
        } else {
            if args.all {
                println!("[dev-flow] Issues: {}", items.len());
            } else {
                println!("[dev-flow] Open issues: {}", items.len());
            }
            println!("{}", "━".repeat(40));
            for item in &items {
                let marker = if item.closed { "x" } else { " " };
                let mut line = format!("[{}] ", marker);
                if !item.id.is_empty() {
                    line.push_str(&item.id);
                    if !item.title.is_empty() {
                        line.push_str(": ");
                        line.push_str(&item.title);
                    }
                } else {
                    line.push_str(&item.title);
                }
                if !item.severity.is_empty() {
                    line.push_str(&format!(" [{}]", item.severity));
                }
                if !item.issue_type.is_empty() {
                    line.push_str(&format!("({})", item.issue_type));
                }
                println!("{}", line);
            }
        }
    } else {
        output::print_json(&items);
    }

    Ok(0)
}

pub(crate) fn show_value(id: &str, include_files: bool) -> Result<Value, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, id)?;
    let filename = file_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    let status = if line_content.starts_with("- [x]") {
        "closed"
    } else {
        "open"
    };

    let result = IssueShowOutput {
        id: parsed.id.clone(),
        title: parsed.title.clone(),
        issue_type: parsed.issue_type.clone(),
        severity: parsed.severity.clone(),
        location: parsed.location.clone(),
        description: parsed.description.clone(),
        reproduce: parsed.reproduce.clone(),
        fix: parsed.fix.clone(),
        files: if !include_files && parsed.files_modify.is_empty() && parsed.files_create.is_empty()
        {
            None
        } else {
            Some(IssueFilesOutput {
                create: crate::commands::task::compact_file_list(parsed.files_create.clone()),
                modify: crate::commands::task::compact_file_list(parsed.files_modify.clone()),
            })
        },
        status: status.to_string(),
        file: filename,
    };

    serde_json::to_value(result)
        .map_err(|error| DowError::new(format!("failed to serialize issue {}: {}", id, error), 1))
}

fn close_multi(ids: &[String]) -> Result<i32, DowError> {
    if ids.is_empty() {
        return Err(DowError::new("dow issue close requires at least one ID", 2));
    }
    for id in ids {
        close(id)?;
    }

    // Auto-revoke claims for closed issues
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    for id in ids {
        let normalized = item_id::normalize_short(id);
        let _ = claim::revoke_claims(&doc_root_path, Some(&normalized));
    }

    Ok(0)
}

fn close(id: &str) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, id)?;

    // Must be open (not already closed)
    if line_content.starts_with("- [x]") {
        return Err(DowError::new(format!("Issue {} is already closed", id), 1));
    }

    // fix field must be filled before closing
    if parsed.fix.trim().is_empty() {
        return Err(DowError::new(
            format!("cannot close {}: fix is empty. Resolve the issue first, then run 'dow issue update {} --fix \"...\"' to record the resolution, and run 'dow issue close {}' again.", id, id, id),
            2,
        ));
    }

    // Read file, change "- [ ] ISSUE-I###" to "- [x] ISSUE-I###" for matching ID
    let content = fs::read_to_string(&file_path)
        .map_err(|e| DowError::new(format!("Failed to read issue file: {}", e), 1))?;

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

    // Silent on success
    Ok(0)
}

fn reopen(args: IssueReopenArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let issue_dir = doc_root_path.join("issue");

    let (file_path, line_content, parsed) = find_issue_by_id(&issue_dir, &args.id)?;

    // Must be closed
    let is_checked = line_content.starts_with("- [x]");
    if !is_checked {
        return Err(DowError::new(
            format!("Issue {} is not closed, cannot reopen", args.id),
            1,
        ));
    }

    match args.confirm {
        None => {
            // Preview mode: output impact + generate token
            let token = generate_iro_token(&args.id);
            let result = IssueReopenPreview {
                id: parsed.id.clone(),
                impact: format!(
                    "Reopening {} will change its status from closed to open",
                    parsed.id
                ),
                confirm_token: token.clone(),
                command: format!("dow issue reopen {} --confirm {}", args.id, token),
            };

            if human {
                println!("[dev-flow] Reopen preview: {}", result.id);
                println!("━━━━━━━━━━━━━━━━━━━━━━");
                println!("  Impact: {}", result.impact);
                println!("  Confirm with: {}", result.command);
            } else {
                output::print_json(&result);
            }

            Ok(0)
        }
        Some(ref token) => {
            // Verify token format
            if !token.starts_with("IRO-") || token.len() != 10 {
                return Err(DowError::new(
                    format!("Invalid confirmation token: {}", token),
                    2,
                ));
            }

            // Verify token matches expected
            let expected_token = generate_iro_token(&args.id);
            if *token != expected_token {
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
            Ok(0)
        }
    }
}

fn schema(_human: bool) -> Result<i32, DowError> {
    output::print_json(&reference_spec::issue().schema_json());
    Ok(0)
}

// ==================== Helpers ====================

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

/// Find issue by ID across all issue files. Returns (file_path, matching_line, parsed_fields).
fn find_issue_by_id(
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

fn parse_issue_detail(content: &str, normalized_id: &str) -> Option<(String, ParsedIssueItem)> {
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

/// Parse every issue entry (`- [ ]` / `- [x]`) in a file into list items.
fn parse_issue_items(content: &str) -> Vec<IssueListItem> {
    let mut items = Vec::new();
    let mut current: Option<IssueListItem> = None;

    for line in content.lines() {
        let (closed, rest) = if let Some(rest) = line.strip_prefix("- [ ]") {
            (false, rest)
        } else if let Some(rest) = line.strip_prefix("- [x]") {
            (true, rest)
        } else {
            if let Some(item) = current.as_mut() {
                let trimmed = line.trim();
                if item.severity.is_empty()
                    && (trimmed.starts_with("- severity:") || trimmed.starts_with("- severity："))
                {
                    item.severity = trimmed
                        .splitn(2, |c| c == ':' || c == '：')
                        .nth(1)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                } else if item.issue_type.is_empty()
                    && (trimmed.starts_with("- type:") || trimmed.starts_with("- type："))
                {
                    item.issue_type = trimmed
                        .splitn(2, |c| c == ':' || c == '：')
                        .nth(1)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
            }
            continue;
        };

        if let Some(item) = current.take() {
            items.push(item);
        }

        let rest = rest.trim();
        let (id, title) = match rest.find(|c| c == ':' || c == '：') {
            Some(pos) => (
                rest[..pos].trim().to_string(),
                rest[pos..]
                    .trim_start_matches(|c| c == ':' || c == '：')
                    .trim()
                    .to_string(),
            ),
            None => (String::new(), rest.to_string()),
        };

        current = Some(IssueListItem {
            id,
            title,
            issue_type: String::new(),
            severity: String::new(),
            closed,
        });
    }

    if let Some(item) = current.take() {
        items.push(item);
    }

    items
}
