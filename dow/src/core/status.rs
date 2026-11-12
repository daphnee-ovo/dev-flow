use std::path::Path;

use crate::core::{doc_validator, task_store, yaml};
use crate::error::DowError;

#[derive(Default, serde::Deserialize)]
pub(crate) struct StatusUpdate {
    pub phase: Option<String>,
    pub mode: Option<String>,
    pub exec_mode: Option<String>,
    pub name: Option<String>,
    pub goals_minor: Option<String>,
    pub goals_major: Option<String>,
}

fn phase_chain(mode: &str) -> Vec<&'static str> {
    match mode {
        "full" => vec!["PRD", "SPEC", "TASK", "DEV", "TEST", "DONE"],
        "quick" => vec!["SPEC", "TASK", "DEV", "TEST", "DONE"],
        "fast" => vec!["TASK", "DEV", "TEST", "DONE"],
        "mvp" => vec!["SPEC", "TASK", "DEV", "DONE"],
        _ => vec!["DEV"],
    }
}

fn validate_phase_transition(current: &str, target: &str, mode: &str) -> Result<(), DowError> {
    if current == "TEST" && target == "DEV" {
        return Ok(());
    }
    let chain = phase_chain(mode);
    match (
        chain.iter().position(|&p| p == current),
        chain.iter().position(|&p| p == target),
    ) {
        (Some(ci), Some(ti)) if ti == ci + 1 => Ok(()),
        (Some(ci), Some(_)) => Err(DowError::new(
            format!(
            "Illegal transition: {} → {} (in {} mode, only one step forward is allowed: {} → {})",
            current, target, mode, current, chain.get(ci + 1).unwrap_or(&"DONE")
        ),
            1,
        )),
        (None, Some(_)) => Ok(()),
        (_, None) => Err(DowError::new(
            format!(
                "Invalid phase: {} (valid values: {})",
                target,
                chain.join("/")
            ),
            1,
        )),
    }
}

pub(crate) fn update(doc_root: &Path, input: StatusUpdate) -> Result<Option<String>, DowError> {
    let path = doc_root.join("STATUS.yaml");
    let content = std::fs::read_to_string(&path).map_err(|e| DowError::new(e.to_string(), 2))?;
    let fields = yaml::parse(&content);
    let current = fields.get("phase").map(String::as_str).unwrap_or("");
    let mode = fields.get("mode").map(String::as_str).unwrap_or("quick");
    let phase = input.phase.as_ref().map(|value| value.to_uppercase());
    if let Some(target) = &phase {
        validate_phase_transition(current, target, mode.strip_prefix("audit/").unwrap_or(mode))?;
        if target == "DEV" {
            let has_tasks = task_store::has_active_work(&doc_root.join("task"));
            let issue_dir = doc_root.join("issue");
            let has_issues = if issue_dir.is_dir() {
                let mut found = false;
                for entry in
                    std::fs::read_dir(issue_dir).map_err(|e| DowError::new(e.to_string(), 2))?
                {
                    let entry = entry.map_err(|e| DowError::new(e.to_string(), 2))?;
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("issue_") && name.ends_with(".md") {
                        let content = std::fs::read_to_string(entry.path())
                            .map_err(|e| DowError::new(e.to_string(), 2))?;
                        if content.lines().any(|l| l.starts_with("- [ ]")) {
                            found = true;
                            break;
                        }
                    }
                }
                found
            } else {
                false
            };
            if !has_tasks && !has_issues {
                return Err(DowError::new("Cannot enter DEV: no open tasks or issues exist. Please create them first using `dow task create` or `dow issue create`.", 1));
            }
            let errors = doc_validator::validate_all(doc_root);
            if !errors.is_empty() {
                return Err(DowError::new(
                    format!(
                        "Cannot enter DEV: .dev-doc files have format errors.\n{}",
                        doc_validator::format_errors_human(&errors)
                    ),
                    1,
                ));
            }
        }
    }
    if let Some(mode) = &input.mode {
        if mode.starts_with("audit") {
            return Err(DowError::new(
                "audit mode is auto-triggered and does not support manual setting",
                1,
            ));
        }
        if !["full", "quick", "fast", "mvp"].contains(&mode.as_str()) {
            return Err(DowError::new(
                format!("Invalid mode: {} (options: full/quick/fast/mvp)", mode),
                1,
            ));
        }
    }
    if let Some(value) = &input.exec_mode {
        if !["step", "continuous"].contains(&value.as_str()) {
            return Err(DowError::new(
                format!("Invalid exec_mode: {} (options: step/continuous)", value),
                1,
            ));
        }
    }
    if input
        .name
        .as_ref()
        .is_some_and(|name| name.trim().is_empty())
    {
        return Err(DowError::new("name cannot be empty", 1));
    }
    let warning = input.mode.as_ref().and_then(|mode| {
        let effective_phase = phase.as_deref().unwrap_or(current);
        let chain = phase_chain(mode);
        (!chain.contains(&effective_phase)).then(|| format!("[dow] Warning: current phase {} is not in the workflow chain of {} mode ({}), manual adjustment recommended", effective_phase, mode, chain.join(" → ")))
    });
    let mut output = content;
    for (key, value) in [
        ("phase", phase),
        ("mode", input.mode),
        ("exec_mode", input.exec_mode),
        ("name", input.name),
        ("goals_minor", input.goals_minor),
        ("goals_major", input.goals_major),
    ] {
        if let Some(value) = value {
            output = yaml::set_in_content(&output, key, &value);
        }
    }
    output = yaml::set_in_content(
        &output,
        "updated",
        &chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    );
    std::fs::write(path, output).map_err(|e| DowError::new(e.to_string(), 2))?;
    Ok(warning)
}
