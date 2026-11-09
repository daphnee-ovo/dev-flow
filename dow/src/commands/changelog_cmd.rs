// dow/src/commands/
// ├── changelog_cmd.rs  -- dow changelog (list/add/schema)
//
// Related Docs:
// - [CHANGELOG spec](../../references/binary/.dev-doc/CHANGELOG.md)

use crate::cli::{ChangelogAddArgs, ChangelogCommands};
use crate::core::doc_root;
use crate::error::DowError;
use crate::output;
use chrono::Local;
use serde_json::json;
use std::fs;


pub fn run(command: ChangelogCommands, human: bool) -> Result<i32, DowError> {
    match command {
        ChangelogCommands::List => list(human),
        ChangelogCommands::Add(args) => add(args),
        ChangelogCommands::Schema => schema(),
    }
}

fn list(human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let path = doc_root_path.join("CHANGELOG.md");

    if !path.exists() {
        if human {
            println!("[dev-flow] CHANGELOG.md does not exist");
        } else {
            output::print_json(&json!([]));
        }
        return Ok(0);
    }

    let content = fs::read_to_string(&path).map_err(|e| DowError::new(e.to_string(), 1))?;

    let mut entries: Vec<serde_json::Value> = Vec::new();
    let mut current_date: Option<&str> = None;
    for line in content.lines() {
        if line.starts_with("## ") {
            let header = line.strip_prefix("## ").unwrap_or("").trim();
            if header.len() >= 10
                && header.as_bytes()[4] == b'-'
                && header.as_bytes()[7] == b'-'
            {
                current_date = Some(&line[3..13]);
            }
            continue;
        }
        if line.starts_with("- ") {
            let text = line.strip_prefix("- ").unwrap_or(line).trim();
            if text.len() >= 10
                && text.chars().nth(4) == Some('-')
                && text.chars().nth(7) == Some('-')
            {
                let (date_part, rest) = text.split_at(10);
                let message = rest.trim();
                entries.push(json!({ "date": date_part, "text": message }));
            } else if let Some(date) = current_date {
                entries.push(json!({ "date": date, "text": text }));
            } else {
                entries.push(json!({ "date": null, "text": text }));
            }
        }
    }

    if human {
        if entries.is_empty() {
            println!("[dev-flow] CHANGELOG is empty");
        } else {
            for entry in &entries {
                let date = entry
                    .get("date")
                    .and_then(|v| v.as_str())
                    .unwrap_or("????-??-??");
                let text = entry.get("text").and_then(|v| v.as_str()).unwrap_or("");
                println!("  {} {}", date, text);
            }
        }
    } else {
        output::print_json(&entries);
    }

    Ok(0)
}

fn add(args: ChangelogAddArgs) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let path = doc_root_path.join("CHANGELOG.md");

    // Create CHANGELOG.md if it doesn't exist
    if !path.exists() {
        fs::write(&path, "# Changelog\n").map_err(|e| DowError::new(e.to_string(), 1))?;
    }

    let content = fs::read_to_string(&path).map_err(|e| DowError::new(e.to_string(), 1))?;

    let today = Local::now().format("%Y-%m-%d").to_string();
    let new_entry = format!("- {} {}", today, args.text);

    // Append entry after the header (after the first non-empty line following "# Changelog")
    let mut lines: Vec<&str> = content.lines().collect();
    let insert_pos = find_insert_position(&lines);
    lines.insert(insert_pos, &new_entry);

    let result = lines.join("\n");
    // Ensure trailing newline
    let result = if result.ends_with('\n') {
        result
    } else {
        format!("{}\n", result)
    };

    fs::write(&path, result).map_err(|e| DowError::new(e.to_string(), 1))?;

    // Silent on success
    Ok(0)
}

/// Find the position to insert a new changelog entry (after header, before existing entries)
fn find_insert_position(lines: &[&str]) -> usize {
    // Find the first line after the "# Changelog" header and any blank lines
    let mut past_header = false;
    for (i, line) in lines.iter().enumerate() {
        if line.starts_with("# ") {
            past_header = true;
            continue;
        }
        if past_header {
            // Skip blank lines after header
            if line.trim().is_empty() {
                continue;
            }
            // Found the first content line; insert before it
            return i;
        }
    }
    // If no content found, append at end
    lines.len()
}

fn schema() -> Result<i32, DowError> {
    let parsed = crate::core::reference_spec::changelog_spec();
    println!("{}", serde_json::to_string_pretty(&parsed).unwrap());
    Ok(0)
}
