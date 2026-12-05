// dow/src/core/
// ├── renumber.rs  -- Shared task/issue ID renumber utility
//
// Single function: renumber all IDs sequentially by file date order.
// Used by both doctor --fix and rollback to resolve conflicts/gaps.
//
// Related Docs:
// - [Doctor](../commands/doctor.rs)
// - [Rollback](../commands/rollback.rs)

use crate::core::item_id::{self, ItemKind};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

/// Result of a renumber operation
pub struct RenumberResult {
    /// Number of IDs that were changed
    pub changed: u32,
    /// Mapping of old_num → new_num for reporting changed IDs
    pub renames: Vec<(u32, u32)>,
    /// Mapping for every item, including unchanged IDs and duplicate old IDs
    pub mappings: Vec<(u32, u32)>,
}

/// Renumber all IDs sequentially (1, 2, 3...) ordered by file date, file seq, line index.
/// Resolves both duplicate IDs and gaps. Modifies all matching files (pending + done/closed).
/// No-op if IDs are already sequential and conflict-free.
pub fn renumber(dir: &Path, kind: ItemKind) -> Result<RenumberResult, String> {
    let mut writes = BTreeMap::new();
    let result = plan(dir, kind, &mut writes)?;
    for (path, content) in writes {
        if let Some(content) = content {
            fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
        }
    }
    Ok(result)
}

/// Determine exactly which files need rewriting without modifying them.
pub fn plan(
    dir: &Path,
    kind: ItemKind,
    writes: &mut BTreeMap<std::path::PathBuf, Option<Vec<u8>>>,
) -> Result<RenumberResult, String> {
    if !dir.is_dir() {
        return Ok(RenumberResult {
            changed: 0,
            renames: vec![],
            mappings: vec![],
        });
    }

    let (file_prefix, id_prefix) = match kind {
        ItemKind::Task => ("task_", "TASK-T"),
        ItemKind::Issue => ("issue_", "ISSUE-I"),
    };

    struct ItemEntry {
        file_path: std::path::PathBuf,
        file_date: String,
        line_idx: usize,
        current_num: u32,
    }

    let mut items: Vec<ItemEntry> = Vec::new();
    let mut seen_nums: HashSet<u32> = HashSet::new();
    let mut has_conflict = false;

    let entries: Vec<_> = match fs::read_dir(dir) {
        Ok(e) => e.flatten().collect(),
        Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
    };

    for entry in &entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") {
            continue;
        }
        if !name.starts_with(file_prefix) {
            continue;
        }

        let date = find_date_in_name(name.trim_end_matches(".md")).unwrap_or_default();

        let content = fs::read_to_string(entry.path())
            .map_err(|e| format!("cannot read {}: {e}", entry.path().display()))?;

        for (line_idx, line) in content.lines().enumerate() {
            if !line.starts_with("- [") {
                continue;
            }
            if let Some(parsed) = item_id::extract_from_line(line) {
                if parsed.kind == kind {
                    let num = parsed.num();
                    if !seen_nums.insert(num) {
                        has_conflict = true;
                    }
                    items.push(ItemEntry {
                        file_path: entry.path(),
                        file_date: date.clone(),
                        line_idx,
                        current_num: num,
                    });
                }
            }
        }
    }

    // Skip if already sequential and conflict-free
    if !has_conflict {
        if !items.is_empty() {
            let mut nums: Vec<u32> = items.iter().map(|i| i.current_num).collect();
            nums.sort();
            let is_sequential = nums
                .iter()
                .enumerate()
                .all(|(idx, &n)| n == (idx as u32 + 1));
            if is_sequential {
                return Ok(RenumberResult {
                    changed: 0,
                    renames: vec![],
                    mappings: vec![],
                });
            }
        } else {
            return Ok(RenumberResult {
                changed: 0,
                renames: vec![],
                mappings: vec![],
            });
        }
    }

    // Sort by file date, file name, line index (determines canonical order)
    items.sort_by(|a, b| {
        a.file_date
            .cmp(&b.file_date)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then(a.line_idx.cmp(&b.line_idx))
    });

    // Assign new sequential numbers
    let mut file_renames: HashMap<std::path::PathBuf, Vec<(usize, u32, u32)>> = HashMap::new();
    let mut global_renames: Vec<(u32, u32)> = Vec::new();
    let mut mappings: Vec<(u32, u32)> = Vec::new();

    for (new_idx, item) in items.iter().enumerate() {
        let new_num = (new_idx + 1) as u32;
        mappings.push((item.current_num, new_num));
        if new_num != item.current_num {
            file_renames
                .entry(item.file_path.clone())
                .or_default()
                .push((item.line_idx, item.current_num, new_num));
            global_renames.push((item.current_num, new_num));
        }
    }

    if file_renames.is_empty() {
        return Ok(RenumberResult {
            changed: 0,
            renames: vec![],
            mappings,
        });
    }

    // Apply line-level replacements per file
    let mut total_changed = 0u32;
    for (file_path, changes) in &file_renames {
        let content = fs::read_to_string(file_path)
            .map_err(|e| format!("cannot read {}: {e}", file_path.display()))?;
        let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
        for &(line_idx, old_num, new_num) in changes {
            if line_idx < lines.len() {
                let old_id = format!("{}{:03}", id_prefix, old_num);
                let new_id = format!("{}{:03}", id_prefix, new_num);
                lines[line_idx] = lines[line_idx].replace(&old_id, &new_id);
            }
        }
        let new_content = lines.join("\n");
        let final_content = if content.ends_with('\n') && !new_content.ends_with('\n') {
            format!("{}\n", new_content)
        } else {
            new_content
        };
        writes.insert(file_path.clone(), Some(final_content.into_bytes()));
        total_changed += changes.len() as u32;
    }

    global_renames.sort();
    global_renames.dedup();

    Ok(RenumberResult {
        changed: total_changed,
        renames: global_renames,
        mappings,
    })
}

fn find_date_in_name(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    for i in 0..name.len().saturating_sub(9) {
        if bytes[i + 4] == b'-' && bytes[i + 7] == b'-' {
            let candidate = &name[i..i + 10];
            if candidate.len() == 10
                && candidate[..4].chars().all(|c| c.is_ascii_digit())
                && candidate[5..7].chars().all(|c| c.is_ascii_digit())
                && candidate[8..10].chars().all(|c| c.is_ascii_digit())
            {
                return Some(candidate.to_string());
            }
        }
    }
    None
}
