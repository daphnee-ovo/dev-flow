// Byte snapshots of explicit write/delete targets. No directory-wide restore.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub type FileChanges = BTreeMap<PathBuf, Option<Vec<u8>>>;

pub struct FileSnapshot {
    files: FileChanges,
}

/// None means genuinely absent, never a placeholder for a failed read.
fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            _ => Err(e),
        },
        Err(e) => Err(e),
    }
}

impl FileSnapshot {
    pub fn take<'a>(targets: impl IntoIterator<Item = &'a PathBuf>) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        for path in targets {
            let bytes = read_optional(path)
                .map_err(|e| format!("{}: file cannot be read: {e}", path.display()))?;
            files.insert(path.clone(), bytes);
        }
        Ok(Self { files })
    }

    /// Borrow the original bytes for integrity checks without another read.
    pub fn bytes(&self, path: &Path) -> Option<&[u8]> {
        self.files.get(path).and_then(|bytes| bytes.as_deref())
    }

    /// Restore only the declared targets; unrelated files are never enumerated.
    pub fn restore(&self) -> Vec<String> {
        let mut errors = Vec::new();
        for (path, before) in &self.files {
            let current = match read_optional(path) {
                Ok(current) => current,
                Err(e) => {
                    errors.push(format!(
                        "could not read {} for rollback: {e}",
                        path.display()
                    ));
                    continue;
                }
            };
            if current == *before {
                continue;
            }
            let result = match before {
                Some(bytes) => fs::write(path, bytes),
                None => fs::remove_file(path),
            };
            if let Err(e) = result {
                errors.push(format!("could not restore {}: {e}", path.display()));
            }
        }
        errors
    }
}

pub fn apply(changes: &FileChanges) -> Result<(), String> {
    // Writes precede deletes, so a failed output never removes its input.
    for (path, bytes) in changes {
        if let Some(bytes) = bytes {
            fs::write(path, bytes).map_err(|e| format!("write {} failed: {e}", path.display()))?;
        }
    }
    for (path, bytes) in changes {
        if bytes.is_none() {
            fs::remove_file(path).map_err(|e| format!("delete {} failed: {e}", path.display()))?;
        }
    }
    Ok(())
}
