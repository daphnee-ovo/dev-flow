// Hard repair locks, independent of task/issue claims.
// Write pre-checks probe only the current doc root and .dev-doc (short-circuiting).
// An interrupted process may leave a lock; it must not be silently taken over.

use crate::error::DowError;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Ownership guard: normal returns, errors and panic unwinding release the lock.
pub struct RepairLock {
    path: PathBuf,
}

impl Drop for RepairLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn occupied(root: &Path) -> bool {
    // Fail closed on inaccessible paths and dangling symlinks as well.
    !matches!(fs::symlink_metadata(root.join(".lock")), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// At most two probes, even for nested branch names such as feature/topic.
pub fn blocked_reason(doc_root: &Path, base: &Path) -> Option<String> {
    if occupied(doc_root) {
        return Some(format!(
            "doctor repair in progress: {}; writes are blocked",
            doc_root.join(".lock").display()
        ));
    }
    if doc_root != base && occupied(base) {
        return Some(format!(
            "global doctor repair in progress: {}; writes are blocked",
            base.join(".lock").display()
        ));
    }
    None
}

pub fn acquire(scope: &Path, base: &Path) -> Result<RepairLock, DowError> {
    if let Some(reason) = blocked_reason(scope, base) {
        return Err(DowError::new(reason, 2));
    }
    let path = scope.join(".lock");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            DowError::new(
                format!("cannot acquire repair lock {}: {e}", path.display()),
                2,
            )
        })?;
    let guard = RepairLock { path };
    writeln!(file, "pid: {}", std::process::id())
        .map_err(|e| DowError::new(format!("cannot write repair lock: {e}"), 2))?;

    if scope == base {
        // Only global acquisition needs to inspect other branches. Ordinary
        // write pre-checks never enumerate directories. Publishing the global
        // lock first also prevents new branch repairs from starting meanwhile.
        if let Some(path) = branch_lock(base)? {
            return Err(DowError::new(
                format!("doctor repair in progress: {}", path.display()),
                2,
            ));
        }
    } else if occupied(base) {
        // Close the race with a global repair acquiring after our pre-check.
        return Err(DowError::new(
            "global doctor repair in progress; writes are blocked",
            2,
        ));
    }
    Ok(guard)
}

fn branch_lock(dir: &Path) -> Result<Option<PathBuf>, DowError> {
    let entries = fs::read_dir(dir).map_err(|e| {
        DowError::new(
            format!("cannot inspect repair scope {}: {e}", dir.display()),
            2,
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| DowError::new(e.to_string(), 2))?;
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|e| DowError::new(e.to_string(), 2))?
            .is_dir()
        {
            if occupied(&path) {
                return Ok(Some(path.join(".lock")));
            }
            if !matches!(
                entry.file_name().to_str(),
                Some("task" | "issue" | "archive")
            ) {
                if let Some(lock) = branch_lock(&path)? {
                    return Ok(Some(lock));
                }
            }
        }
    }
    Ok(None)
}
