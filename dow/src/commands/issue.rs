// Related Docs:
// - [ISSUE Specification](../../references/binary/.dev-doc/ISSUE.md)

use crate::cli::{
    IssueCommands, IssueCreateArgs, IssueListArgs, IssueRemoveArgs, IssueReopenArgs,
    IssueUpdateArgs,
};
use crate::core::collections::compact_file_list;
use crate::core::input_validation::{invalid_json_error, ValidationErrors};
use crate::core::issue::{
    create_issue_batch, find_issue_by_id, report_input_issues, validate_issue_create_map,
    IssueCreateRecord, IssueUpdateInput,
};
use crate::core::{doc_root, doc_validator, item_id, reference_spec};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Read as IoRead;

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

// ─── Update ─────────────────────────────────────────────────────────────────

fn update(args: IssueUpdateArgs) -> Result<i32, DowError> {
    let id = args.id.clone();
    let input = resolve_issue_update_input(args)?;
    crate::core::issue::update_issue(&id, input)?;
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

    crate::core::issue::parse_issue_update_input(&input, errors)
}

// ─── Remove ─────────────────────────────────────────────────────────────────

fn remove(args: IssueRemoveArgs, human: bool) -> Result<i32, DowError> {
    if let Some(impact) = crate::core::issue::remove_issue(&args.id, args.confirm.as_deref())? {
        if human {
            println!("[dev-flow] Remove impact for {}", impact.id);
            println!("  title: {}", impact.title);
            if !impact.renumber.is_empty() {
                println!("  renumber:");
                for entry in &impact.renumber {
                    println!("    {} → {}", entry.from, entry.to);
                }
            }
            println!("  confirm: {}", impact.command);
        } else {
            output::print_json(&impact);
        }
    }
    Ok(0)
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
                create: compact_file_list(parsed.files_create.clone()),
                modify: compact_file_list(parsed.files_modify.clone()),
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
        crate::core::issue::close_issue(id, None)?;
    }

    Ok(0)
}

fn reopen(args: IssueReopenArgs, human: bool) -> Result<i32, DowError> {
    if let Some(result) = crate::core::issue::reopen_issue(&args.id, args.confirm.as_deref())? {
        if human {
            println!("[dev-flow] Reopen preview: {}", result.id);
            println!("━━━━━━━━━━━━━━━━━━━━━━");
            println!("  Impact: {}", result.impact);
            println!("  Confirm with: {}", result.command);
        } else {
            output::print_json(&result);
        }
    }
    Ok(0)
}

fn schema(_human: bool) -> Result<i32, DowError> {
    output::print_json(&reference_spec::issue().schema_json());
    Ok(0)
}

// ==================== Helpers ====================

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
