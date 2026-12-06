// Declare the task or issue associated with the current work.
//
// Related Docs:
// - [Guard Hook](../hooks/guard.rs)
// - [Claim Core](../core/claim.rs)

use crate::cli::ClaimArgs;
use crate::core::{claim, doc_root, doc_validator, item_id};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize)]
struct ClaimStatus {
    active: Vec<ClaimInfo>,
    expired: Vec<ClaimInfo>,
}

#[derive(Serialize)]
struct ClaimInfo {
    id: String,
    ts: u64,
    remaining_secs: i64,
}

pub fn run(args: ClaimArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);

    if args.revoke {
        let normalized_target = args.ids.first().map(|s| item_id::normalize_short(s));
        let target = normalized_target.as_deref();
        claim::revoke_claims(&doc_root_path, target)
            .map_err(|e| DowError::new(format!("Failed to revoke claim: {}", e), 1))?;

        // Silent on success — operator knows what they revoked
        return Ok(0);
    }

    if !args.ids.is_empty() {
        // Report project-wide document issues, but only the requested claim target
        // and claim-specific rules are allowed to block this operation.
        let document_errors = doc_validator::validate_all(&doc_root_path);
        if !document_errors.is_empty() {
            eprintln!(
                "[dev-flow] Found {} document validation issue(s); continuing with claim-target checks:",
                document_errors.len()
            );
            for error in &document_errors {
                let fixable = if error.fixable { " [fixable]" } else { "" };
                eprintln!("  - {}：{}{}", error.file, error.message, fixable);
            }
        }

        let normalized: Vec<String> = args
            .ids
            .iter()
            .map(|id| item_id::normalize_short(id))
            .collect();

        // Validate --timeout
        let ttl_override = match args.timeout {
            Some(t) if t > 1800 => {
                return Err(DowError::new(
                    "--timeout must be <= 1800 seconds".to_string(),
                    1,
                ));
            }
            Some(0) => {
                return Err(DowError::new("--timeout must be > 0".to_string(), 1));
            }
            Some(t) => Some(t),
            None => None,
        };

        // Validate whether each ID corresponds to an incomplete task/issue
        let (invalid, duplicates) = validate_claim_ids(&doc_root_path, &normalized);
        if !duplicates.is_empty() {
            return Err(DowError::new(
                format!("ID is ambiguous (appears in multiple files): {}. Please manually fix the sequence number to make it unique.", duplicates.join(", ")),
                1,
            ));
        }
        if !invalid.is_empty() {
            return Err(DowError::new(
                format!(
                    "Cannot claim completed or non-existent items: {}",
                    invalid.join(", ")
                ),
                1,
            ));
        }

        for id in &normalized {
            let errors = doc_validator::validate_claim_target(&doc_root_path, id);
            if !errors.is_empty() {
                return Err(doc_validator::validation_error(&errors));
            }
        }

        // Check dependencies before allowing claim
        check_dependencies(&doc_root_path, &normalized)?;

        // Check issue files requirement
        check_issue_files(&doc_root_path, &normalized)?;

        claim::add_claims_with_options(
            &doc_root_path,
            &normalized,
            claim::detect_agent_id(),
            ttl_override,
        )
        .map_err(|e| DowError::new(format!("Failed to add claim: {}", e), 1))?;

        for id in &normalized {
            let show_id = item_id::normalize_full(id);
            let show_human = human || args.verbose;
            let kind = item_id::parse(id)
                .map(|parsed| parsed.kind)
                .ok_or_else(|| DowError::new(format!("Invalid claimed item ID: {}", id), 1))?;
            crate::commands::show::run(
                vec![show_id.clone()],
                Some(kind),
                show_human,
                args.verbose,
                None,
            )?;

            if args.verbose {
                let remaining_secs = claim_remaining_seconds(&doc_root_path, id)?;
                println!(
                    "[dev-flow] Claim {}: {} seconds remaining",
                    show_id, remaining_secs
                );
            }
        }

        return Ok(0);
    }

    // No arguments: show current status
    let lock = claim::read_claim_lock(&doc_root_path);
    match lock {
        None => {
            if human {
                println!("[dev-flow] No active claims");
            } else {
                output::print_json(&ClaimStatus {
                    active: vec![],
                    expired: vec![],
                });
            }
        }
        Some(lock) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();

            let mut active = Vec::new();
            let mut expired = Vec::new();

            for c in &lock.claims {
                let elapsed = now.saturating_sub(c.ts);
                let remaining = lock.ttl as i64 - elapsed as i64;
                let info = ClaimInfo {
                    id: c.id.clone(),
                    ts: c.ts,
                    remaining_secs: remaining,
                };
                if remaining > 0 {
                    active.push(info);
                } else {
                    expired.push(info);
                }
            }

            if human {
                if active.is_empty() && expired.is_empty() {
                    println!("[dev-flow] No active claims");
                } else {
                    if !active.is_empty() {
                        println!("[dev-flow] Active claims:");
                        for c in &active {
                            println!("  {} ({}s remaining)", c.id, c.remaining_secs);
                        }
                    }
                    if !expired.is_empty() {
                        println!("[dev-flow] Expired:");
                        for c in &expired {
                            println!("  {} (expired {}s ago)", c.id, -c.remaining_secs);
                        }
                    }
                }
            } else {
                output::print_json(&ClaimStatus { active, expired });
            }
        }
    }

    Ok(0)
}

fn claim_remaining_seconds(doc_root_path: &std::path::Path, id: &str) -> Result<u64, DowError> {
    let lock = claim::read_claim_lock(doc_root_path)
        .ok_or_else(|| DowError::new("claim succeeded but claim.lock could not be read", 1))?;
    let item = lock
        .claims
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| {
            DowError::new(
                format!("claim succeeded but {} is missing from claim.lock", id),
                1,
            )
        })?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let elapsed = now.saturating_sub(item.ts);
    Ok(lock.ttl.saturating_sub(elapsed))
}

/// Validate claim IDs: returns (invalid_ids, duplicate_ids)
/// invalid = completed or non-existent; duplicate = same ID appears in multiple files
fn validate_claim_ids(doc_root: &std::path::Path, ids: &[String]) -> (Vec<String>, Vec<String>) {
    // id → occurrence count
    let mut id_count: std::collections::HashMap<String, u32> = std::collections::HashMap::new();

    // Collect all incomplete task IDs from task files
    let task_dir = doc_root.join("task");
    if task_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&task_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".md") || name.starts_with("done_") {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    for line in content.lines() {
                        if item_id::is_undone_line(line) {
                            if let Some(parsed) = item_id::extract_from_line(line) {
                                if parsed.kind == item_id::ItemKind::Task {
                                    *id_count.entry(parsed.short()).or_insert(0) += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Collect all incomplete issue IDs from issue files
    let issue_dir = doc_root.join("issue");
    if issue_dir.is_dir() {
        if let Ok(entries) = fs::read_dir(&issue_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.ends_with(".md") || name.starts_with("closed_") {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(entry.path()) {
                    for line in content.lines() {
                        if item_id::is_undone_line(line) {
                            if let Some(parsed) = item_id::extract_from_line(line) {
                                if parsed.kind == item_id::ItemKind::Issue {
                                    *id_count.entry(parsed.short()).or_insert(0) += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let invalid: Vec<String> = ids
        .iter()
        .filter(|id| !id_count.contains_key(id.as_str()))
        .cloned()
        .collect();

    let duplicates: Vec<String> = ids
        .iter()
        .filter(|id| id_count.get(id.as_str()).copied().unwrap_or(0) > 1)
        .cloned()
        .collect();

    (invalid, duplicates)
}

/// Check explicit dependencies (depends_on) and implicit file conflicts (already-claimed tasks)
fn check_dependencies(doc_root: &std::path::Path, ids: &[String]) -> Result<(), DowError> {
    // Only check task IDs (not issues)
    let task_ids: Vec<&String> = ids.iter().filter(|id| id.starts_with("T")).collect();
    if task_ids.is_empty() {
        return Ok(());
    }

    // Get currently claimed task IDs (excluding the ones being claimed now)
    let currently_claimed: Vec<String> = claim::get_active_claims(doc_root)
        .into_iter()
        .filter(|c| c.starts_with("T") && !ids.contains(c))
        .collect();

    let mut errors: Vec<String> = Vec::new();

    for target_id in &task_ids {
        let full_id = item_id::normalize_full(target_id);
        let Some(target) = load_task_detail(doc_root, &full_id)? else {
            continue;
        };

        // 1. Check explicit dependencies by loading only the referenced tasks.
        let mut incomplete_deps = Vec::new();
        for dependency_id in &target.depends_on {
            let dependency_id = item_id::normalize_full(dependency_id);
            if let Some(dependency) = load_task_detail(doc_root, &dependency_id)? {
                if dependency.status != "done" {
                    incomplete_deps.push(dependency_id);
                }
            }
        }

        if !incomplete_deps.is_empty() {
            errors.push(format!(
                "cannot claim {}: blocked by incomplete dependencies [{}]",
                full_id,
                incomplete_deps.join(", ")
            ));
        }

        // 2. Check file conflicts against only the currently claimed tasks.
        let target_files: HashSet<&str> = target
            .files
            .create
            .iter()
            .chain(target.files.modify.iter())
            .filter(|f| !f.is_empty())
            .map(|f| f.as_str())
            .collect();

        if target_files.is_empty() {
            continue;
        }

        for claimed_id in &currently_claimed {
            let claimed_full_id = item_id::normalize_full(claimed_id);
            let Some(claimed_task) = load_task_detail(doc_root, &claimed_full_id)? else {
                continue;
            };

            if claimed_task.status == "done" {
                continue;
            }

            let claimed_files: HashSet<&str> = claimed_task
                .files
                .create
                .iter()
                .chain(claimed_task.files.modify.iter())
                .filter(|f| !f.is_empty())
                .map(|f| f.as_str())
                .collect();

            let shared: Vec<&&str> = target_files.intersection(&claimed_files).collect();
            if !shared.is_empty() {
                let shared_list: Vec<&str> = shared.into_iter().copied().collect();
                errors.push(format!(
                    "cannot claim {}: file conflict with currently claimed {} (shared: {})",
                    full_id,
                    claimed_full_id,
                    shared_list.join(", ")
                ));
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(DowError::new(errors.join("\n"), 1))
    }
}

fn load_task_detail(
    doc_root: &std::path::Path,
    target_id: &str,
) -> Result<Option<crate::core::task::TaskDetail>, DowError> {
    let task_dir = doc_root.join("task");
    for path in crate::core::task::all_task_files_including_done(&task_dir) {
        let content = fs::read_to_string(&path).map_err(|error| {
            DowError::new(
                format!("Failed to read task file {}: {}", path.display(), error),
                1,
            )
        })?;
        if !content
            .lines()
            .any(|line| item_id::extract_from_line(line).is_some_and(|id| id.full() == target_id))
        {
            continue;
        }
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        return crate::core::task::parse_task_detail(&content, target_id, &filename);
    }
    Ok(None)
}

/// Check that issue claims have files declared (required for scope tracking)
fn check_issue_files(doc_root: &std::path::Path, ids: &[String]) -> Result<(), DowError> {
    let issue_ids: Vec<&String> = ids.iter().filter(|id| id.starts_with("I")).collect();
    if issue_ids.is_empty() {
        return Ok(());
    }

    let issue_dir = doc_root.join("issue");
    if !issue_dir.is_dir() {
        return Ok(());
    }

    let mut errors: Vec<String> = Vec::new();

    for iid in &issue_ids {
        let full_id = item_id::normalize_full(iid);
        let has_files = check_issue_has_files(&issue_dir, &full_id);
        if !has_files {
            errors.push(format!(
                "cannot claim {}: no files declared. Use `dow issue update {} --file '{{\"modify\":[\"path/to/file\"]}}'` first.",
                full_id, full_id
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(DowError::new(errors.join("\n"), 1))
    }
}

fn check_issue_has_files(issue_dir: &std::path::Path, target_id: &str) -> bool {
    let entries = match fs::read_dir(issue_dir) {
        Ok(e) => e,
        Err(_) => return false,
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") || name.starts_with("closed_") {
            continue;
        }
        if let Ok(content) = fs::read_to_string(entry.path()) {
            let mut in_target = false;
            for line in content.lines() {
                if line.starts_with("- [ ]") && line.contains(target_id) {
                    in_target = true;
                } else if in_target && (line.starts_with("- [ ]") || line.starts_with("- [x]")) {
                    break;
                } else if in_target {
                    let trimmed = line.trim();
                    if trimmed.starts_with("- files_modify:")
                        || trimmed.starts_with("- files_create:")
                    {
                        let after_colon = trimmed.splitn(2, ':').nth(1).unwrap_or("").trim();
                        if after_colon != "[]" && !after_colon.is_empty() {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}
