// Interactive browsing state machine for `dow task tree -i`.
//
// Pure state: no terminal I/O happens here. The key handler drives this
// machine, and the renderer turns its output (the visible row list) into
// terminal frames. Every rule is a pure function of the state so the
// behavior is unit-testable without a TTY.
//
// Core invariant: each task expands at exactly one visible occurrence —
// its "site". Other occurrences render as references (↑). The site is
// explicit state (`sites`), not visit order, so migrating a site to the
// cursor's occurrence never disturbs other rows.
//
// Related Docs:
// - [Task tree command](task.rs)

use crate::core::task::TaskDetail;
use std::collections::{HashMap, HashSet};

/// Which occurrence of a task is its expanded site.
///
/// The path is the chain of task IDs from the root down to (and
/// including) the task at that occurrence — the unique address of one
/// occurrence in the unfolded tree.
pub type Site = Vec<String>;

/// A visible row produced by rendering the tree in its current state.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub task_id: String,
    /// Site (root-to-node ID path) of this occurrence.
    pub site: Site,
    /// Connector prefix, e.g. `"│   "`, `""` for the root row.
    pub prefix: String,
    /// True when this occurrence is the task's expanded site.
    pub is_site: bool,
    /// True when this occurrence closes a dependency cycle (rendered ⟲).
    pub cycle: bool,
    /// True when the task's site is elsewhere (rendered ↑).
    pub reference: bool,
    /// True when the node has children currently folded away.
    pub folded: bool,
    /// True when the listed prerequisite has no matching task.
    pub missing: bool,
    /// Depth of this row (root = 0).
    pub depth: usize,
}

/// A goto request's outcome.
#[derive(Clone, Debug, PartialEq)]
pub enum JumpOutcome {
    /// Target is visible; the cursor should move to this row index.
    Moved(usize),
    /// Target exists but is invisible. The caller confirms; on yes,
    /// `expand_to` makes it visible and returns the row to jump to.
    Confirm { task_id: String },
    /// No task with that ID exists.
    NotFound(String),
}

/// Interactive tree browsing state. Terminal-free by design.
pub struct InteractiveTree<'a> {
    tasks: HashMap<&'a str, &'a TaskDetail>,
    root_id: String,
    /// Occurrences the user folded, keyed by site.
    folded: HashSet<Site>,
    /// Cycle-closing occurrences, keyed by site. Never expand or migrate.
    cycles: HashSet<Site>,
    /// Chosen expansion site per task. Absent means "first DFS
    /// occurrence is the site" (the initial, and post-migration-default).
    sites: HashMap<String, Site>,
    cursor: usize,
}

impl<'a> InteractiveTree<'a> {
    pub fn new(tasks: HashMap<&'a str, &'a TaskDetail>, root_id: String) -> Self {
        Self {
            tasks,
            root_id,
            folded: HashSet::new(),
            cycles: HashSet::new(),
            sites: HashMap::new(),
            cursor: 0,
        }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, row: usize) {
        self.cursor = row;
    }

    /// Render the current visible rows.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        // Track occurrences already emitted so later ones become
        // references, and cycles detected on the current DFS stack.
        let mut emitted: HashSet<String> = HashSet::new();
        self.walk(
            &self.root_id.clone(),
            &self.site_of_root(),
            "",
            "",
            0,
            &mut Vec::new(),
            &mut emitted,
            &mut rows,
        );
        rows
    }

    fn site_of_root(&self) -> Site {
        vec![self.root_id.clone()]
    }

    /// An explicitly selected occurrence is visible only when every ancestor
    /// on its path is unfolded and expanded at that same occurrence.
    fn site_is_visible(&self, site: &[String]) -> bool {
        if site.first() != Some(&self.root_id) {
            return false;
        }
        for prefix_len in 1..site.len() {
            let prefix = &site[..prefix_len];
            if self
                .folded
                .iter()
                .any(|folded| folded.as_slice() == prefix)
            {
                return false;
            }
            let ancestor_id = &site[prefix_len - 1];
            if let Some(chosen) = self.sites.get(ancestor_id) {
                if chosen.as_slice() != prefix {
                    return false;
                }
            }
        }
        true
    }

    /// DFS walk producing visible rows, tracking display and continuation
    /// prefixes separately: `disp` is what the row prints (ends with a
    /// connector like `├── ` for non-root rows), `cont` is the indent its
    /// children inherit (vertical rail while later siblings follow).
    fn walk(
        &self,
        id: &str,
        site: &[String],
        disp: &str,
        cont: &str,
        depth: usize,
        stack: &mut Vec<String>,
        emitted: &mut HashSet<String>,
        rows: &mut Vec<Row>,
    ) {
        let Some(task) = self.tasks.get(id) else {
            rows.push(Row {
                task_id: id.to_string(),
                site: site.to_vec(),
                prefix: disp.to_string(),
                is_site: false,
                cycle: false,
                reference: false,
                folded: false,
                missing: true,
                depth,
            });
            return;
        };

        let is_cycle = stack.iter().any(|s| s == id) || self.cycles.contains(site);
        let chosen = self
            .sites
            .get(id)
            .filter(|chosen| self.site_is_visible(chosen));
        let first = emitted.insert(task.id.clone());
        let is_site = if is_cycle {
            false
        } else if let Some(chosen) = chosen {
            chosen == site
        } else {
            first
        };
        // Any non-site occurrence of a task whose expansion lives
        // elsewhere is a reference — including an occurrence that
        // appears first in DFS order after the site migrated to a
        // later branch.
        let reference = !is_site && !is_cycle;
        let _ = first;

        rows.push(Row {
            task_id: task.id.clone(),
            site: site.to_vec(),
            prefix: disp.to_string(),
            is_site,
            cycle: is_cycle,
            reference,
            folded: self.folded.contains(site),
            missing: false,
            depth,
        });

        if !is_site || self.folded.contains(site) || task.depends_on.is_empty() {
            return;
        }

        stack.push(task.id.clone());
        for (index, child_id) in task.depends_on.iter().enumerate() {
            let is_last = index + 1 == task.depends_on.len();
            let connector = if is_last { "└── " } else { "├── " };
            let rail = if is_last { "    " } else { "│   " };
            let child_disp = format!("{cont}{connector}");
            let child_cont = format!("{cont}{rail}");
            let mut child_site = site.to_vec();
            child_site.push(child_id.clone());
            self.walk(
                child_id,
                &child_site,
                &child_disp,
                &child_cont,
                depth + 1,
                stack,
                emitted,
                rows,
            );
        }
        stack.pop();
    }

    /// Move the cursor by a delta over visible rows, clamped.
    pub fn move_cursor(&mut self, delta: i64) {
        let len = self.rows().len() as i64;
        if len == 0 {
            return;
        }
        let next = (self.cursor as i64 + delta).clamp(0, len - 1);
        self.cursor = next as usize;
    }

    /// Jump to the previous or next sibling of the cursor occurrence.
    /// Siblings are adjacent rows at the same depth, bounded by rows at a
    /// shallower depth. Off either end: no-op.
    pub fn move_sibling(&mut self, forward: bool) {
        let rows = self.rows();
        let Some(current) = rows.get(self.cursor) else {
            return;
        };
        let depth = current.depth;
        if depth == 0 {
            return; // the root has no siblings
        }

        let step: i64 = if forward { 1 } else { -1 };
        let mut i = self.cursor as i64 + step;
        while i >= 0 && (i as usize) < rows.len() {
            let row = &rows[i as usize];
            if row.depth < depth {
                break;
            }
            if row.depth == depth {
                self.cursor = i as usize;
                return;
            }
            i += step;
        }
    }

    /// Fold or unfold the cursor occurrence.
    /// Leaves, cycle rows, and reference rows stay put; the site of a
    /// reference row must be migrated first (`settle_cursor`).
    pub fn toggle_fold(&mut self) {
        let rows = self.rows();
        let Some(current) = rows.get(self.cursor) else {
            return;
        };
        if current.cycle || current.missing || !current.is_site {
            return;
        }
        let Some(task) = self.tasks.get(current.task_id.as_str()) else {
            return;
        };
        if task.depends_on.is_empty() {
            return;
        }
        if self.folded.contains(&current.site) {
            self.folded.remove(&current.site);
        } else {
            self.folded.insert(current.site.clone());
        }
    }

    /// Cursor landed on a reference (↑) row: migrate the expansion site
    /// to this occurrence. Call after every cursor move. Cycle and
    /// missing rows never migrate.
    pub fn settle_cursor(&mut self) {
        let rows = self.rows();
        let Some(current) = rows.get(self.cursor) else {
            return;
        };
        if !current.reference || current.cycle {
            return;
        }
        let task_id = current.task_id.clone();
        let selected_site = current.site.clone();
        self.sites.insert(task_id, selected_site.clone());
        if let Some(row) = self.rows().iter().position(|row| row.site == selected_site) {
            self.cursor = row;
        }
    }

    /// Evaluate a goto request. Does not mutate anything.
    pub fn jump_to(&self, raw_id: &str) -> JumpOutcome {
        let normalized = crate::core::item_id::normalize_full(raw_id);
        let Some(task) = self.tasks.get(normalized.as_str()) else {
            return JumpOutcome::NotFound(normalized);
        };
        if let Some(row) = self.rows().iter().position(|r| r.task_id == task.id) {
            return JumpOutcome::Moved(row);
        }
        JumpOutcome::Confirm {
            task_id: task.id.clone(),
        }
    }

    /// After a confirmed jump to an invisible target: unfold the path
    /// from the root to the target, migrating the site of any task on
    /// that path whose expansion must move to reach the target. Returns
    /// the target's new row index.
    pub fn expand_to(&mut self, task_id: &str) -> Option<usize> {
        let Some(path) = self.path_from_root(task_id) else {
            return None;
        };

        // The target's occurrence site is the root→target path itself.
        let mut site: Site = Vec::with_capacity(path.len());
        for id in &path {
            site.push(id.clone());
            self.folded.remove(&site);
            if let Some(task) = self.tasks.get(id.as_str()) {
                // An ancestor whose chosen site is elsewhere would hide
                // this path; retarget its site here.
                let task_id_str = task.id.clone();
                self.sites.insert(task_id_str, site.clone());
            }
        }

        self.rows().iter().position(|r| r.task_id == task_id)
    }

    /// DFS path (root → target) of task IDs in the unfolded tree,
    /// ignoring folds, sites, and cycles-as-blockers. `None` if the
    /// target is not reachable from the root.
    fn path_from_root(&self, task_id: &str) -> Option<Vec<String>> {
        fn dfs(
            tasks: &HashMap<&str, &TaskDetail>,
            root: &str,
            target: &str,
            path: &mut Vec<String>,
        ) -> bool {
            if path.iter().any(|p| p == root) {
                return false; // cycle guard
            }
            path.push(root.to_string());
            if root == target {
                return true;
            }
            let Some(task) = tasks.get(root) else {
                path.pop();
                return false;
            };
            for child in &task.depends_on {
                if dfs(tasks, child, target, path) {
                    return true;
                }
            }
            path.pop();
            false
        }
        let mut path = Vec::new();
        if dfs(&self.tasks, &self.root_id.clone(), task_id, &mut path) {
            Some(path)
        } else {
            None
        }
    }

}
