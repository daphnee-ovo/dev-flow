// FrameworkTree
// rollback.rs
// ├── struct RollbackOutput
// ├── struct RemappedId
// ├── struct RollbackListOutput
// ├── struct RollbackListEntry
// ├── run()
// ├── run_list()
// ├── restore_tasks()
// ├── restore_issues()
// ├── collect_used_ids()
// ├── parse_id_num()
// ├── append_restored_entries()
// ├── format_task_entry()
// ├── format_issue_entry()
// └── rebuild_changelog()

// dow/src/commands/
// ├── rollback.rs  -- dow rollback (iterate inverse operation: restore archive → rollback version → mark revoked)
//
// Related Docs:
// - [GitHub issue #10](https://github.com/daphnee-ovo/dev-flow/issues/10)

use crate::cli::RollbackArgs;
use crate::core::item_id::{self, ItemKind};
use crate::core::{archive_db, doc_root, version, yaml};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;

#[derive(Serialize)]
struct RollbackOutput {
    rolled_back_version: String,
    restored_tasks: u32,
    restored_issues: u32,
    remapped_ids: Vec<RemappedId>,
    restored_docs: Vec<String>,
    phase: String,
}

#[derive(Serialize)]
struct RemappedId {
    from: String,
    to: String,
}

#[derive(Serialize)]
struct RollbackListOutput {
    versions: Vec<RollbackListEntry>,
}

#[derive(Serialize)]
struct RollbackListEntry {
    version: String,
    topic: String,
    released_at: String,
}

pub fn run(args: RollbackArgs, human: bool) -> Result<i32, DowError> {
    if args.list {
        return run_list(human);
    }

    let target_version = args.version.ok_or_else(|| {
        DowError::new(
            "Must specify --version <version> (use --list to see available versions)",
            1,
        )
    })?;

    let archive_base = archive_db::archive_base();
    let conn = archive_db::open_or_create(&archive_base)?;

    let iteration_id = archive_db::find_active_iteration(&conn, &target_version)?
        .ok_or_else(|| DowError::new(
            format!("Version {} has no rollback-able archive record (does not exist or all records are already rolled back)", target_version),
            1,
        ))?;

    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);

    // 1. Restore tasks into today's per-day file
    let tasks = archive_db::query_tasks(&conn, Some(&target_version), None)?;
    let (restored_tasks, mut remapped_ids) = restore_tasks(&doc_root_path, &tasks)?;

    // 2. Restore issues into today's per-day file
    let issues = archive_db::query_issues(&conn, Some(&target_version), None)?;
    let (restored_issues, issue_remaps) = restore_issues(&doc_root_path, &issues)?;
    remapped_ids.extend(issue_remaps);

    // 3. Restore documents (PRD/SPEC/TEST/BRAINSTORM)
    let mut restored_docs = Vec::new();
    for doc_type in &["PRD", "SPEC", "TEST", "BRAINSTORM"] {
        if let Ok(Some(content)) = archive_db::get_doc(&conn, &target_version, doc_type) {
            let path = doc_root_path.join(format!("{}.md", doc_type));
            fs::write(&path, &content).map_err(|e| {
                DowError::new(format!("Failed to restore {}.md: {}", doc_type, e), 1)
            })?;
            restored_docs.push(format!("{}.md", doc_type));
        }
    }

    // 4. Restore CHANGELOG
    let changelog_entries = archive_db::query_changelog(&conn, &target_version)?;
    if !changelog_entries.is_empty() {
        let changelog_path = doc_root_path.join("CHANGELOG.md");
        let content = rebuild_changelog(&changelog_entries);
        fs::write(&changelog_path, &content)
            .map_err(|e| DowError::new(format!("Failed to restore CHANGELOG: {}", e), 1))?;
        restored_docs.push("CHANGELOG.md".to_string());
    }

    // 5. Rollback VERSION
    version::write_current(&target_version)?;

    // 6. Rollback STATUS phase to DEV
    let status_file = doc_root_path.join("STATUS.yaml");
    let phase = "DEV";
    if status_file.exists() {
        yaml::set(&status_file, "phase", phase).map_err(|e| DowError::new(e.to_string(), 1))?;
        yaml::touch_updated(&status_file).map_err(|e| DowError::new(e.to_string(), 1))?;
    }

    // 7. Mark iteration as revoked
    archive_db::mark_iteration_revoked(&conn, iteration_id)?;

    let result = RollbackOutput {
        rolled_back_version: target_version.clone(),
        restored_tasks,
        restored_issues,
        remapped_ids: remapped_ids
            .into_iter()
            .map(|(from, to)| RemappedId { from, to })
            .collect(),
        restored_docs: restored_docs.clone(),
        phase: phase.to_string(),
    };

    if human {
        println!("[dev-flow] Version rollback completed");
        println!("━━━━━━━━━━━━━━━━━━━━━━");
        println!("Rolled back version: v{}", target_version);
        println!("Restored tasks: {} items", restored_tasks);
        println!("Restored issues: {} items", restored_issues);
        if !restored_docs.is_empty() {
            println!("Restored documents: {}", restored_docs.join(", "));
        }
        println!("Phase reset: {}", phase);
        println!("Archive marked: rolled back");
        println!();
        println!(
            "Note: Git history unchanged, only workflow state and documents have been restored."
        );
        println!(
            "Tip: Use `dow iterate` to re-deliver, version number {} can be reused.",
            target_version
        );
    } else {
        output::print_json(&result);
    }

    Ok(0)
}

fn run_list(human: bool) -> Result<i32, DowError> {
    let archive_base = archive_db::archive_base();
    let conn = archive_db::open_or_create(&archive_base)?;
    let iterations = archive_db::list_iterations(&conn, None)?;

    // Only show versions with active (not revoked) records
    let active: Vec<_> = iterations
        .into_iter()
        .filter(|i| {
            archive_db::find_active_iteration(&conn, &i.version)
                .unwrap_or(None)
                .is_some()
        })
        .collect();

    if active.is_empty() {
        if human {
            println!("[dev-flow] No rollback-able versions (archive is empty or all records are already rolled back)");
        } else {
            output::print_json(&RollbackListOutput { versions: vec![] });
        }
        return Ok(0);
    }

    let entries: Vec<RollbackListEntry> = active
        .iter()
        .map(|i| RollbackListEntry {
            version: i.version.clone(),
            topic: i.topic.clone(),
            released_at: i.released_at.clone(),
        })
        .collect();

    if human {
        println!("[dev-flow] Rollback-able versions:");
        println!("━━━━━━━━━━━━━━━━━━━━━━");
        for e in &entries {
            println!("  v{} — {} ({})", e.version, e.topic, e.released_at);
        }
    } else {
        output::print_json(&RollbackListOutput { versions: entries });
    }

    Ok(0)
}

fn restore_tasks(
    doc_root: &std::path::Path,
    tasks: &[archive_db::TaskRecord],
) -> Result<(u32, Vec<(String, String)>), DowError> {
    if tasks.is_empty() {
        return Ok((0, Vec::new()));
    }

    let task_dir = doc_root.join("task");
    fs::create_dir_all(&task_dir)
        .map_err(|e| DowError::new(format!("Failed to create task directory: {}", e), 1))?;

    let (mut used, mut next_free) = collect_used_ids(&task_dir, ItemKind::Task);
    let mut entries = String::new();
    let mut remapped = Vec::new();
    let mut count = 0u32;

    for task in tasks {
        let old_num = parse_id_num(&task.task_id).unwrap_or(next_free);
        let num = if used.contains(&old_num) {
            while used.contains(&next_free) {
                next_free += 1;
            }
            next_free
        } else {
            old_num
        };
        used.insert(num);

        let new_id = format!("TASK-T{:03}", num);
        if new_id != task.task_id {
            remapped.push((task.task_id.clone(), new_id.clone()));
        }
        entries.push_str(&format_task_entry(&new_id, task));
        count += 1;
    }

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let path = task_dir.join(format!("task_{}.md", today));
    append_restored_entries(&path, ItemKind::Task, &entries)?;

    Ok((count, remapped))
}

fn restore_issues(
    doc_root: &std::path::Path,
    issues: &[archive_db::IssueRecord],
) -> Result<(u32, Vec<(String, String)>), DowError> {
    if issues.is_empty() {
        return Ok((0, Vec::new()));
    }

    let issue_dir = doc_root.join("issue");
    fs::create_dir_all(&issue_dir)
        .map_err(|e| DowError::new(format!("Failed to create issue directory: {}", e), 1))?;

    let (mut used, mut next_free) = collect_used_ids(&issue_dir, ItemKind::Issue);
    let mut entries = String::new();
    let mut remapped = Vec::new();
    let mut count = 0u32;

    for issue in issues {
        let old_num = parse_id_num(&issue.issue_id).unwrap_or(next_free);
        let num = if used.contains(&old_num) {
            while used.contains(&next_free) {
                next_free += 1;
            }
            next_free
        } else {
            old_num
        };
        used.insert(num);

        let new_id = format!("ISSUE-I{:03}", num);
        if new_id != issue.issue_id {
            remapped.push((issue.issue_id.clone(), new_id.clone()));
        }
        entries.push_str(&format_issue_entry(&new_id, issue));
        count += 1;
    }

    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let path = issue_dir.join(format!("issue_{}.md", today));
    append_restored_entries(&path, ItemKind::Issue, &entries)?;

    Ok((count, remapped))
}

/// Collect every ID number used by current files for the given kind, plus the
/// first free number.
fn collect_used_ids(dir: &std::path::Path, kind: ItemKind) -> (HashSet<u32>, u32) {
    let mut used = HashSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md") {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                for line in content.lines() {
                    if let Some(parsed) = item_id::extract_from_line(line) {
                        if parsed.kind == kind {
                            used.insert(parsed.num());
                        }
                    }
                }
            }
        }
    }
    let mut next_free = 1;
    while used.contains(&next_free) {
        next_free += 1;
    }
    (used, next_free)
}

fn parse_id_num(id: &str) -> Option<u32> {
    item_id::parse(id).map(|parsed| parsed.num())
}

/// Append restored entries into the per-day file, creating it when missing.
fn append_restored_entries(
    path: &std::path::Path,
    kind: ItemKind,
    entries: &str,
) -> Result<(), DowError> {
    let mut content = if path.exists() {
        fs::read_to_string(path)
            .map_err(|e| DowError::new(format!("Failed to read {}: {}", path.display(), e), 1))?
    } else {
        match kind {
            ItemKind::Task => "---\ntitle: TASK - rollback\nnums: 0\n---\n\n".to_string(),
            ItemKind::Issue => "---\nnums: 0\n---\n\n".to_string(),
        }
    };
    if !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(entries);

    let count = content.lines().filter(|line| line.starts_with("- [")).count();
    let mut updated = String::new();
    for line in content.lines() {
        if line.starts_with("nums:") {
            updated.push_str(&format!("nums: {}", count));
        } else {
            updated.push_str(line);
        }
        updated.push('\n');
    }

    fs::write(path, updated)
        .map_err(|e| DowError::new(format!("Failed to write {}: {}", path.display(), e), 1))
}

fn format_task_entry(id: &str, task: &archive_db::TaskRecord) -> String {
    let check = if task.completed { "[x]" } else { "[ ]" };
    let mut out = format!("- {} {}: {}\n", check, id, task.title);

    if let Some(ref p) = task.priority {
        out.push_str(&format!("  - priority: {}\n", p));
    }
    if let Some(ref r) = task.refs {
        out.push_str(&format!("  - refs: {}\n", r));
    }
    out.push_str("  - files:\n");
    out.push_str(&format!(
        "      create: {}\n",
        task.files_create.as_deref().unwrap_or("[]")
    ));
    out.push_str(&format!(
        "      modify: {}\n",
        task.files_modify.as_deref().unwrap_or("[]")
    ));
    out.push_str(&format!(
        "  - test: {}\n",
        task.test.as_deref().unwrap_or("[]")
    ));
    out.push_str(&format!(
        "  - depends_on: {}\n",
        task.depends_on.as_deref().unwrap_or("[]")
    ));
    if let Some(ref c) = task.complexity {
        out.push_str(&format!("  - complexity: {}\n", c));
    }
    if let Some(ref dw) = task.done_when {
        out.push_str(&format!("  - done_when: {}\n", dw));
    }
    out.push('\n');
    out
}

fn format_issue_entry(id: &str, issue: &archive_db::IssueRecord) -> String {
    let check = if issue.resolved { "[x]" } else { "[ ]" };
    let issue_type = issue.source_type.as_deref().unwrap_or("other");
    let mut out = format!("- {} {}: {}\n  - type: {}\n", check, id, issue.title, issue_type);

    if let Some(ref s) = issue.severity {
        out.push_str(&format!("  - severity: {}\n", s));
    }
    if let Some(ref l) = issue.location {
        out.push_str(&format!("  - location: {}\n", l));
    }
    if let Some(ref d) = issue.description {
        out.push_str(&format!("  - description: {}\n", d));
    }
    if let Some(ref e) = issue.expected {
        out.push_str(&format!("  - expected: {}\n", e));
    }
    if let Some(ref a) = issue.actual {
        out.push_str(&format!("  - actual: {}\n", a));
    }
    if let Some(ref r) = issue.reproduce {
        out.push_str(&format!("  - reproduce: {}\n", r));
    }
    if let Some(ref f) = issue.fix {
        out.push_str(&format!("  - fix: {}\n", f));
    }
    out.push('\n');
    out
}

fn rebuild_changelog(entries: &[(Option<String>, String)]) -> String {
    let mut out = String::from("# Changelog\n\n");
    let mut current_date: Option<&str> = None;

    for (date, text) in entries {
        let d = date.as_deref().unwrap_or("");
        if Some(d) != current_date {
            if current_date.is_some() {
                out.push('\n');
            }
            out.push_str(&format!("## {}\n", d));
            current_date = Some(d);
        }
        out.push_str(&format!("- {}\n", text));
    }

    out
}