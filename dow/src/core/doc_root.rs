// dow/src/core/
// ├── doc_root.rs  -- doc_root resolution logic (corresponds to devflow_resolve_doc_root)
//
// Related Docs:
// - [CLAUDE.md - Directory Structure Convention](../../../CLAUDE.md#directory-structure-convention)

use crate::core::version;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Resolve actual doc_root path
/// Enforce .dev-doc/<branch>/ format (including main/master)
/// Automatically create directory and STATUS.yaml for new branches
/// If base is relative, anchors it to project_root().
pub fn resolve(base: &str) -> PathBuf {
    resolve_inner(base, true)
}

/// Resolve the intended write scope without initializing a new branch.
pub fn resolve_readonly(base: &str) -> PathBuf {
    resolve_inner(base, false)
}

fn resolve_inner(base: &str, initialize: bool) -> PathBuf {
    let raw = Path::new(base);
    let base_path = if raw.is_relative() {
        project_root().join(raw)
    } else {
        raw.to_path_buf()
    };

    if let Some(branch) = current_branch() {
        let branch_path = base_path.join(&branch);
        if branch_path.join("STATUS.yaml").exists() {
            return branch_path;
        }
        // Even nominally read-only commands may initialize a new branch.
        // Never perform that implicit write while a repair covers the scope.
        if !initialize
            || crate::core::repair_lock::blocked_reason(&branch_path, &base_path).is_some()
        {
            return branch_path;
        }
        // Automatically create branch directory
        if base_path.is_dir() {
            if let Ok(()) = fs::create_dir_all(&branch_path) {
                let status_content = format!(
                    "name: {}\nphase: PRD\nmode: fast\nupdated: {}\nstarted: {}\n",
                    read_project_name(&base_path).unwrap_or_else(|| "project".to_string()),
                    now_str(),
                    now_str(),
                );
                let _ = fs::write(branch_path.join("STATUS.yaml"), &status_content);
                // Initialize version in VERSION for new branch (inherit from main)
                let _ = version::init_branch(&branch);
                return branch_path;
            }
        }
    }

    // Fallback: search subdirectories (when no branch info available)
    if base_path.is_dir() {
        if let Ok(entries) = fs::read_dir(&base_path) {
            let mut found: Vec<PathBuf> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .filter(|e| e.path().join("STATUS.yaml").exists())
                .map(|e| e.path())
                .collect();
            found.sort();
            if let Some(first) = found.first() {
                return first.clone();
            }
        }
    }

    base_path.to_path_buf()
}

/// Get the dev-flow project root directory.
///
/// A project is identified by the nearest ancestor containing `.dev-doc`.
/// This keeps nested projects isolated while still allowing commands to run
/// from a project's subdirectories. If no workflow root exists yet, use the
/// current directory so commands cannot accidentally write to a parent Git
/// repository.
pub fn project_root() -> PathBuf {
    let current_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut candidate = current_dir.as_path();

    loop {
        if candidate.join(crate::core::DOC_DIR).is_dir() {
            return candidate.to_path_buf();
        }

        let Some(parent) = candidate.parent() else {
            break;
        };
        if parent == candidate {
            break;
        }
        candidate = parent;
    }

    current_dir
}

/// Get current git branch name
pub fn current_branch() -> Option<String> {
    let output = Command::new("git")
        .args(["branch", "--show-current"])
        .output()
        .ok()?;
    if output.status.success() {
        let branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if branch.is_empty() {
            None
        } else {
            Some(branch)
        }
    } else {
        None
    }
}

/// Read project name from STATUS.yaml of existing branch directory
fn read_project_name(base_path: &Path) -> Option<String> {
    if let Ok(entries) = fs::read_dir(base_path) {
        for entry in entries.flatten() {
            let status = entry.path().join("STATUS.yaml");
            if status.exists() {
                if let Ok(content) = fs::read_to_string(&status) {
                    for line in content.lines() {
                        if let Some(name) = line.strip_prefix("name:") {
                            return Some(name.trim().to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

fn now_str() -> String {
    let output = Command::new("date").args(["+%Y-%m-%d %H:%M"]).output().ok();
    output
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}
