// Shared task-source list parsing and explicit legacy migration.

use crate::error::DowError;

pub(crate) fn validate(refs: &[String]) -> Result<(), DowError> {
    if refs.is_empty() || refs.iter().any(|entry| entry.trim().is_empty()) {
        return Err(DowError::new(
            "refs must contain at least one source or requirement; every entry must be a non-empty string",
            2,
        ));
    }
    Ok(())
}

pub(crate) fn parse(raw: &str) -> Result<Vec<String>, DowError> {
    let refs: Vec<String> = serde_json::from_str(raw).map_err(|error| {
        DowError::new(
            format!("refs must be a JSON string list: {error}; run `dow doctor --fix --global` to migrate legacy sources"),
            2,
        )
    })?;
    validate(&refs)?;
    Ok(refs)
}

/// Used only by doctor --fix --global. Preserve prose as one entry, split
/// `;`-separated lists into entries, and split the comma-separated SPEC
/// identifiers understood by the old validator.
pub(crate) fn migrate(raw: &str) -> Result<Vec<String>, DowError> {
    let raw = raw.trim();
    if raw.starts_with('[') {
        return parse(raw);
    }
    let refs = if raw.contains(';') {
        raw.split(';')
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect()
    } else if raw.starts_with("SPEC-") {
        raw.split(',').map(|item| item.trim().to_owned()).collect()
    } else {
        vec![raw.to_owned()]
    };
    validate(&refs)?;
    Ok(refs)
}

/// Used only by doctor --fix --global. Done tasks missing refs get the
/// `["user-request"]` default; open tasks are never touched — their refs
/// must be supplied with `dow task update`.
pub(crate) fn migrate_task_content(content: &str) -> Result<Option<String>, DowError> {
    const DEFAULT_REFS: &str = "[\"user-request\"]";
    let mut result = String::new();
    let mut task = None;
    let mut task_is_done = false;
    let mut has_refs = false;
    for line in content.lines() {
        if line.starts_with("- [") {
            if let Some(title) = task.take() {
                if !has_refs {
                    if task_is_done {
                        result.push_str(&format!("  - refs: {DEFAULT_REFS}\n"));
                    } else {
                        return Err(DowError::new(
                            format!(
                                "{title}: missing refs; supply the actual task source or requirements with `dow task update <ID> --refs '...'`"
                            ),
                            2,
                        ));
                    }
                }
            }
            task = Some(line);
            task_is_done = crate::core::item_id::is_done_line(line);
            has_refs = false;
        }
        if task.is_some() && line.starts_with("  - refs:") {
            let raw = line
                .trim_start()
                .strip_prefix("- refs:")
                .expect("refs field")
                .trim();
            let refs = migrate(raw)?;
            result.push_str(&format!(
                "  - refs: {}",
                serde_json::to_string(&refs).expect("string lists serialize")
            ));
            has_refs = true;
        } else {
            result.push_str(line);
        }
        result.push('\n');
    }
    if let Some(title) = task {
        if !has_refs {
            if task_is_done {
                result.push_str(&format!("  - refs: {DEFAULT_REFS}\n"));
            } else {
                return Err(DowError::new(
                    format!(
                        "{title}: missing refs; supply the actual task source or requirements with `dow task update <ID> --refs '...'`"
                    ),
                    2,
                ));
            }
        }
    }
    if !content.ends_with('\n') {
        result.pop();
    }
    Ok((result != content).then_some(result))
}

/// A definition begins a heading or list item, or a line, with a SPEC-* code.
/// Prose mentions, trace-table references and fenced examples do not define it.
pub(crate) fn spec_definitions(content: &str) -> std::collections::HashSet<String> {
    let mut ids = std::collections::HashSet::new();
    let mut fence = None;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            let marker = &line[..3];
            if fence == Some(marker) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        let heading = line.starts_with('#');
        let definition = line
            .trim_start_matches('#')
            .trim()
            .strip_prefix("- ")
            .unwrap_or_else(|| line.trim_start_matches('#').trim());
        let definition = definition.trim_start_matches('`');
        if !definition.starts_with("SPEC-") {
            continue;
        }
        let end = definition
            .find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '_')
            .unwrap_or(definition.len());
        let (id, rest) = definition.split_at(end);
        let rest = rest.trim_start_matches('`').trim_start();
        if id.len() > 5 && (heading || rest.starts_with([':', '：']) || rest.is_empty()) {
            ids.insert(id.to_owned());
        }
    }
    ids
}
