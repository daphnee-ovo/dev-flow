// dow/src/core/task_store.rs
// Task file traversal and status check utilities

use std::fs;
use std::path::{Path, PathBuf};

/// Traverse task directory, return all task_ prefixed .md file paths
pub fn iter_task_files(task_dir: &Path) -> Vec<PathBuf> {
    if !task_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = fs::read_dir(task_dir) else {
        return Vec::new();
    };

    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with("task_") && name.ends_with(".md")
        })
        .map(|e| e.path())
        .collect()
}

/// Check if file content has uncompleted checklist items
pub fn has_undone_items(content: &str) -> bool {
    content.lines().any(|l| l.starts_with("- [ ]"))
}

/// Count checklist item completion in file content
/// Returns (done_count, total_count)
pub fn count_checklist(content: &str) -> (usize, usize) {
    let done = content.lines().filter(|l| l.starts_with("- [x]")).count();
    let total = content.lines().filter(|l| l.starts_with("- [")).count();
    (done, total)
}

/// Check if task directory has any uncompleted checklist items
pub fn has_active_work(task_dir: &Path) -> bool {
    let task_files = iter_task_files(task_dir);

    for path in task_files {
        if let Ok(content) = fs::read_to_string(&path) {
            if has_undone_items(&content) {
                return true;
            }
        }
    }

    false
}

/// Count total uncompleted checklist items across all active task files
pub fn count_undone_items(task_dir: &Path) -> u32 {
    let task_files = iter_task_files(task_dir);
    let mut undone = 0u32;

    for path in task_files {
        if let Ok(content) = fs::read_to_string(&path) {
            undone += content.lines().filter(|l| l.starts_with("- [ ]")).count() as u32;
        }
    }

    undone
}

/// Count checklist completion across all active task files
/// Returns (done_total, item_total)
pub fn count_all_checklist(task_dir: &Path) -> (u32, u32) {
    let task_files = iter_task_files(task_dir);
    let mut done = 0u32;
    let mut total = 0u32;

    for path in task_files {
        if let Ok(content) = fs::read_to_string(&path) {
            let (d, t) = count_checklist(&content);
            done += d as u32;
            total += t as u32;
        }
    }

    (done, total)
}
