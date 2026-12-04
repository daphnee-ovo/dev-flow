// File-level fallback for archive migration failures. SQLite transactions are
// the primary protection; only a hash mismatch warrants byte restoration.

use super::file_snapshot::FileSnapshot;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub struct ArchiveBackup {
    path: PathBuf,
    snapshot: FileSnapshot,
    hash: [u8; 32],
}

impl ArchiveBackup {
    pub fn take(path: &Path) -> Result<Option<Self>, String> {
        let path = path.to_path_buf();
        let snapshot = FileSnapshot::take([&path])?;
        let Some(bytes) = snapshot.bytes(&path) else {
            return Ok(None);
        };
        let hash = Sha256::digest(bytes).into();
        Ok(Some(Self {
            path,
            snapshot,
            hash,
        }))
    }

    /// Call only after a failed step and after closing its SQLite connection.
    /// Returns false without writing when transaction rollback was sufficient.
    pub fn restore_if_changed(&self) -> Result<bool, String> {
        let current = fs::read(&self.path)
            .map_err(|e| self.manual_repair(format!("cannot verify database hash: {e}")))?;
        let hash: [u8; 32] = Sha256::digest(&current).into();
        if hash == self.hash {
            return Ok(false);
        }
        let errors = self.snapshot.restore();
        if !errors.is_empty() {
            return Err(self.manual_repair(errors.join("; ")));
        }
        // A successful write alone does not prove that recovery is complete.
        let restored = fs::read(&self.path)
            .map_err(|e| self.manual_repair(format!("cannot verify restored database: {e}")))?;
        let hash: [u8; 32] = Sha256::digest(&restored).into();
        if hash != self.hash {
            return Err(self.manual_repair("restored database hash still differs".to_string()));
        }
        Ok(true)
    }

    fn manual_repair(&self, reason: String) -> String {
        format!("{}: byte-backup recovery failed: {reason}; manual intervention required: stop writes, inspect archive.db and restore a known-good backup before rerunning doctor", self.path.display())
    }
}
