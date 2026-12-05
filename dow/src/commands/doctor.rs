// Unified doctor command that merges logic from:
// - check.rs: changelog, task completion, issue status, time sync, phase files, spec AC, task nums
// - validate.rs: directory structure, file naming, gitignore
// - doc_validator::validate_all(): frontmatter, field validation, sequence checks
// - fix.rs: auto-fix logic (--fix mode)
//
// Related Docs:
// - [Issue contract](../../references/binary/.dev-doc/issue-spec.toml)
// - [Task contract](../../references/binary/.dev-doc/task-spec.toml)

use crate::cli::DoctorArgs;
use crate::core::file_snapshot::{self, FileChanges, FileSnapshot};
use crate::core::item_id::ItemKind;
use crate::core::{doc_root, doc_validator, reference_spec, yaml};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize)]
struct DoctorOutput {
    pass: bool,
    errors: Vec<String>,
    warnings: Vec<String>,
    ok: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fixed: Vec<String>,
}

pub fn run(args: DoctorArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve_readonly(crate::core::DOC_DIR);
    let status_file = doc_root_path.join("STATUS.yaml");
    let roots = doc_roots(&doc_root_path, args.global);
    let mut unreadable = Vec::new();
    if args.global {
        check_readable_tree(
            &doc_root::project_root().join(crate::core::DOC_DIR),
            &mut unreadable,
        );
    } else {
        for root in &roots {
            check_readable_tree(root, &mut unreadable);
        }
    }
    let archive = doc_root::project_root()
        .join(crate::core::DOC_DIR)
        .join("archive.db");
    if fs::symlink_metadata(&archive).is_ok() {
        if let Err(error) = fs::read(&archive) {
            unreadable.push(format!(
                "{}: file cannot be read: {error}",
                archive.display()
            ));
        }
    }
    if !unreadable.is_empty() {
        unreadable.sort();
        unreadable.dedup();
        let result = DoctorOutput {
            pass: false,
            errors: unreadable,
            warnings: Vec::new(),
            ok: Vec::new(),
            fixed: Vec::new(),
        };
        if human {
            print_human(&result, "");
        } else {
            output::print_json(&result);
        }
        return Ok(1);
    }

    if !status_file.exists() {
        return Err(DowError::new(
            "STATUS.yaml not found — run `dow init` first",
            1,
        ));
    }

    let map = yaml::read(&status_file).map_err(|e| DowError::new(e.to_string(), 1))?;
    let phase = map.get("phase").cloned().unwrap_or_default();

    // Hold the hard repair lock while fixing, so concurrent dow writes to
    // the covered scope are blocked for the whole run. Acquired before the
    // pending-migration gate: even a blocked run must not race a repair.
    let base = doc_root::project_root().join(crate::core::DOC_DIR);
    let lock_scope = if args.global { &base } else { &doc_root_path };
    let _repair_lock = if args.fix {
        match crate::core::repair_lock::acquire(lock_scope, &base) {
            Ok(lock) => Some(lock),
            Err(error) => {
                let message = format!("[dow doctor] {error}");
                if human {
                    eprintln!("{message}");
                } else {
                    let result = serde_json::json!({
                        "pass": false,
                        "errors": [message],
                        "warnings": [],
                        "ok": [],
                    });
                    output::print_json(&result);
                }
                return Ok(2);
            }
        }
    } else {
        None
    };
    doctor_run(args, human, &doc_root_path, &phase)
}

fn doctor_run(
    args: DoctorArgs,
    human: bool,
    doc_root_path: &Path,
    phase: &str,
) -> Result<i32, DowError> {
    let roots = doc_roots(doc_root_path, args.global);
    let prefixed = roots.len() > 1;

    // A plain --fix must not rewrite anything while cross-version migration
    // is pending: normal fixes are safe only after the data reaches the
    // current layout, or when the user explicitly opts out with --force.
    // This runs before every check so a blocked run stays read-only.
    if args.fix && !args.global && !args.force {
        let pending = pending_cross_version_migrations(&doc_root_path);
        if !pending.is_empty() {
            let mut message = String::from(
                "[dow doctor] cross-version migration is pending — fixes are blocked to keep all branches consistent",
            );
            for item in &pending {
                message.push_str(&format!("\n  - {item}"));
            }
            message.push_str(
                "\n  run `dow doctor --fix --global` to migrate and fix, or `dow doctor --fix --force` to run only normal fixes",
            );
            if human {
                eprintln!("{message}");
            } else {
                let result = serde_json::json!({
                    "pass": false,
                    "errors": [message],
                    "warnings": [],
                    "ok": [],
                });
                output::print_json(&result);
            }
            return Ok(2);
        }
    }

    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut ok: Vec<String> = Vec::new();
    let mut fixed: Vec<String> = Vec::new();

    for root in &roots {
        check_doc_root(
            root,
            &prefix_for(root, prefixed),
            &mut errors,
            &mut warnings,
            &mut ok,
        );
    }

    // Project-level checks run once.
    check_directories(&doc_root_path, &mut fixed);
    check_gitignore(&mut fixed);
    check_legacy_doc_dir(&mut warnings);
    check_archive_test_column(&mut warnings);

    if args.fix {
        let mut unfixable: Vec<String> = Vec::new();
        let (fix_fixed, fix_unfixable, failure) = run_auto_fix(&roots, args.global, prefixed);
        fixed.extend(fix_fixed);
        unfixable.extend(fix_unfixable);

        // After fix: reset errors and re-validate from scratch
        errors.clear();
        warnings.clear();
        ok.clear();

        for root in &roots {
            check_doc_root(
                root,
                &prefix_for(root, prefixed),
                &mut errors,
                &mut warnings,
                &mut ok,
            );
        }
        check_legacy_doc_dir(&mut warnings);
        check_archive_test_column(&mut warnings);

        if args.force && !args.global {
            let pending = pending_cross_version_migrations(&doc_root_path);
            if !pending.is_empty() {
                let mut message = String::from(
                    "cross-version migration still pending (skipped by --force); run `dow doctor --fix --global` to migrate:",
                );
                for item in &pending {
                    message.push_str(&format!("\n  - {item}"));
                }
                warnings.push(message);
            }
        }

        // Add unfixable items
        for u in unfixable {
            if !errors.contains(&u) {
                errors.push(u);
            }
        }

        // A mechanically failed step was rolled back; report the failure and
        // what a human needs to inspect, then keep the re-validated state.
        if let Some(step_failure) = failure {
            let rollback = if step_failure.restore_errors.is_empty() {
                "was rolled back to the last successful step"
            } else {
                "could not be fully rolled back"
            };
            let mut message = format!(
                "fix step '{}' failed and {rollback}: {}",
                step_failure.step, step_failure.message
            );
            message.push_str("\n  later steps were skipped; earlier successful steps were kept");
            message.push_str(
                "\n  suggested actions: fix the reported file (check permissions or disk space), then rerun `dow doctor --fix --global`",
            );
            for restore_error in &step_failure.restore_errors {
                message.push_str(&format!("\n  rollback incomplete - {restore_error}"));
            }
            if !step_failure.restore_errors.is_empty() {
                message.push_str(
                    "\n  the files named above were NOT restored; inspect them by hand before rerunning",
                );
            }
            if !errors.contains(&message) {
                errors.push(message);
            }
        }
    }

    let pass = errors.is_empty();

    if !args.verbose {
        fixed = summarize_fixed(&fixed, &roots);
    }

    // Silent principle: if no issues and nothing fixed, exit 0 with no output
    if pass && warnings.is_empty() && fixed.is_empty() {
        return Ok(0);
    }

    let result = DoctorOutput {
        pass,
        errors,
        warnings,
        ok,
        fixed,
    };

    if human {
        print_human(&result, &phase);
    } else {
        output::print_json(&result);
    }

    Ok(if pass { 0 } else { 1 })
}

/// Document roots covered by this run: the current branch, or every branch
/// under `.dev-doc` with `--global`.
fn doc_roots(current: &Path, global: bool) -> Vec<PathBuf> {
    if !global {
        return vec![current.to_path_buf()];
    }
    let base = doc_root::project_root().join(crate::core::DOC_DIR);
    let mut roots = Vec::new();
    collect_doc_roots(&base, &mut roots);
    roots.sort();
    if !roots.iter().any(|path| path == current) {
        roots.push(current.to_path_buf());
    }
    roots
}

fn collect_doc_roots(dir: &Path, roots: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if path.join("STATUS.yaml").exists() {
                    roots.push(path.clone());
                }
                collect_doc_roots(&path, roots);
            }
        }
    }
}

/// Readability is a safety gate, before migrations, directory maintenance or
/// any repair. Text documents must also be decodable by the workflow parsers.
fn check_readable_tree(dir: &Path, errors: &mut Vec<String>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            errors.push(format!("{}: files cannot be read: {error}", dir.display()));
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                errors.push(format!("{}: file cannot be read: {error}", dir.display()));
                continue;
            }
        };
        let path = entry.path();
        if entry.file_name() == ".lock" {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            check_readable_tree(&path, errors);
        } else {
            let read = fs::read(&path).and_then(|bytes| {
                if matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("md" | "yaml")
                ) {
                    String::from_utf8(bytes)
                        .map(|_| ())
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
                } else {
                    Ok(())
                }
            });
            if let Err(error) = read {
                errors.push(format!("{}: file cannot be read: {error}", path.display()));
            }
        }
    }
}

fn prefix_for(root: &Path, prefixed: bool) -> String {
    if !prefixed {
        return String::new();
    }
    match root.file_name() {
        Some(name) => format!("{}: ", name.to_string_lossy()),
        None => String::new(),
    }
}

/// Run the per-document-root checks and append their results.
fn check_doc_root(
    root: &Path,
    prefix: &str,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
    ok: &mut Vec<String>,
) {
    let map = yaml::read(&root.join("STATUS.yaml")).unwrap_or_default();
    let phase = map.get("phase").cloned().unwrap_or_default();
    let mode = map.get("mode").cloned().unwrap_or_default();

    let mut root_errors: Vec<String> = Vec::new();
    let mut root_warnings: Vec<String> = Vec::new();
    let mut root_ok: Vec<String> = Vec::new();

    check_changelog(root, &mut root_warnings, &mut root_ok);
    let (total_tasks, done_tasks) = check_tasks(
        root,
        &phase,
        &mut root_errors,
        &mut root_warnings,
        &mut root_ok,
    );
    check_issues(
        root,
        &phase,
        &mut root_errors,
        &mut root_warnings,
        &mut root_ok,
    );
    check_time_sync(&map, &mut root_warnings, &mut root_ok);
    check_phase_files(root, &phase, &mode, &mut root_warnings);
    check_spec_ac(root, &mode, &mut root_errors, &mut root_warnings);
    check_test_report(root, total_tasks, done_tasks, &mut root_warnings);
    check_task_nums(root, &mut root_errors);
    check_legacy_test_scope(root, &mut root_warnings);
    check_legacy_batch_files(root, &mut root_warnings);
    check_legacy_frontmatter_source(root, &mut root_warnings);
    check_stale_root_files(root, &mut root_warnings);

    for ve in &doc_validator::validate_all(root) {
        let fixable = if ve.fixable { "[fixable] " } else { "" };
        root_errors.push(format!("{}{}: {}", fixable, ve.file, ve.message));
    }

    let add = |dst: &mut Vec<String>, items: Vec<String>, prefix: &str| {
        dst.extend(items.into_iter().map(|msg| format!("{}{}", prefix, msg)));
    };
    add(errors, root_errors, prefix);
    add(warnings, root_warnings, prefix);
    add(ok, root_ok, prefix);
}

// ══════════════════════════════════════════════════════════════════════════════
// Check logic (from check.rs)
// ══════════════════════════════════════════════════════════════════════════════

fn check_changelog(doc_root: &Path, warnings: &mut Vec<String>, ok: &mut Vec<String>) {
    let changelog = doc_root.join("CHANGELOG.md");
    if changelog.exists() {
        if fs::metadata(&changelog)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
        {
            ok.push("CHANGELOG.md exists and is not empty".to_string());
        } else {
            warnings.push("CHANGELOG.md is empty".to_string());
        }
    } else {
        warnings.push("CHANGELOG.md not found".to_string());
    }
}

fn check_tasks(
    doc_root: &Path,
    phase: &str,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
    _ok: &mut Vec<String>,
) -> (usize, usize) {
    let task_dir = doc_root.join("task");
    let mut total = 0usize;
    let mut done = 0usize;

    if !task_dir.is_dir() {
        if matches!(phase, "DEV" | "TEST" | "DONE") {
            warnings.push(format!(
                "Phase is {} but task/ directory has no tasks",
                phase
            ));
        }
        return (0, 0);
    }

    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md") {
                continue;
            }
            if !name.starts_with("task_") && !name.starts_with("done_task_") {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                total += content.lines().filter(|l| l.starts_with("- [")).count();
                done += content.lines().filter(|l| l.starts_with("- [x]")).count();
            }
        }
    }

    if phase == "DEV" && total == 0 {
        warnings.push("Phase is DEV but task/ directory has no task files".to_string());
    }
    if total > 0 && done == total && phase == "DEV" {
        warnings
            .push("All tasks completed but phase is still DEV, consider running /test".to_string());
    }

    let _ = errors; // nums check in separate function

    (total, done)
}

fn check_task_nums(doc_root: &Path, errors: &mut Vec<String>) {
    let task_dir = doc_root.join("task");
    if !task_dir.is_dir() {
        return;
    }

    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md") {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                let actual = content.lines().filter(|l| l.starts_with("- [")).count();
                for line in content.lines() {
                    if line.starts_with("nums:") {
                        if let Some(val) = line.strip_prefix("nums:") {
                            if let Ok(declared) = val.trim().parse::<usize>() {
                                if declared != actual {
                                    errors.push(format!(
                                        "task_nums_mismatch: {} declares nums={}, actual task count={}",
                                        name, declared, actual
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Warn on task files that still declare tests under `files:`.
fn check_legacy_test_scope(doc_root: &Path, warnings: &mut Vec<String>) {
    let task_dir = doc_root.join("task");
    if !task_dir.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&task_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md")
                || !(name.starts_with("task_") || name.starts_with("done_task_"))
            {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                if crate::core::task::has_legacy_test_scope(&content) {
                    warnings.push(format!(
                        "{}: tests declared under files (legacy layout); run `dow doctor --fix --global` to move them to a top-level test list",
                        name
                    ));
                }
            }
        }
    }
}

/// Warn on per-batch issue/task filenames (`issue_<date>_<seq>.md`) in any
/// item directory; only `doctor --fix --global` merges them into per-day files.
fn check_legacy_batch_files(doc_root: &Path, warnings: &mut Vec<String>) {
    for dir_name in ["issue", "task"] {
        let dir = doc_root.join(dir_name);
        if !dir.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if legacy_batch_name(&name).is_some() {
                    warnings.push(format!(
                        "{name}: legacy per-batch filename; run `dow doctor --fix --global` to merge it into the per-day file"
                    ));
                }
            }
        }
    }
}

/// Warn on a frontmatter `source:` line in issue files; only
/// `doctor --fix --global` converts it into per-item `type` fields.
fn check_legacy_frontmatter_source(doc_root: &Path, warnings: &mut Vec<String>) {
    let dir = doc_root.join("issue");
    if !dir.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.ends_with(".md") {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                if extract_frontmatter_source(&content).is_some() {
                    warnings.push(format!(
                        "{name}: frontmatter still uses the legacy `source:` field; run `dow doctor --fix --global` to migrate it to per-item `type`"
                    ));
                }
            }
        }
    }
}

/// Warn when the archive database still uses the legacy `files_test` column.
fn check_archive_test_column(warnings: &mut Vec<String>) {
    let base = crate::core::archive_db::archive_base();
    if !base.join("archive.db").exists() {
        return;
    }
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        base.join("archive.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        return;
    };
    if crate::core::archive_db::has_legacy_test_column(&conn) {
        warnings.push(
            "archive.db: tasks table still uses the legacy files_test column; run `dow doctor --fix --global` to rename it to test".to_string(),
        );
    }
}

fn check_issues(
    doc_root: &Path,
    phase: &str,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
    ok: &mut Vec<String>,
) {
    let issue_dir = doc_root.join("issue");
    if !issue_dir.is_dir() {
        return;
    }

    let mut open_issues = 0usize;
    let mut open_p0 = 0usize;

    if let Ok(entries) = fs::read_dir(&issue_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("issue_") || !name.ends_with(".md") {
                continue;
            }
            if let Ok(content) = fs::read_to_string(entry.path()) {
                let mut in_open = false;
                for line in content.lines() {
                    if line.starts_with("- [ ]") {
                        in_open = true;
                        open_issues += 1;
                    } else if line.starts_with("- [x]") {
                        in_open = false;
                    } else if in_open && line.contains("severity:") && line.contains("P0") {
                        open_p0 += 1;
                        in_open = false;
                    }
                }
            }
        }
    }

    if open_p0 > 0 {
        errors.push(format!(
            "open_p0_issue: {} unclosed P0 issues found",
            open_p0
        ));
    }
    if open_issues > 0 && phase == "DONE" {
        warnings.push(format!(
            "Phase is DONE but {} unclosed issues remain",
            open_issues
        ));
    }
    if open_issues == 0 && issue_dir.exists() {
        ok.push("All issues are closed".to_string());
    }
}

fn check_time_sync(
    map: &BTreeMap<String, String>,
    warnings: &mut Vec<String>,
    ok: &mut Vec<String>,
) {
    let updated = map.get("updated").cloned().unwrap_or_default();
    let status_date = updated.split(' ').next().unwrap_or("");

    let commit_date = Command::new("git")
        .args(["log", "-1", "--format=%ai"])
        .output()
        .ok()
        .and_then(|o| {
            if o.status.success() {
                Some(
                    String::from_utf8_lossy(&o.stdout)
                        .trim()
                        .split(' ')
                        .next()
                        .unwrap_or("")
                        .to_string(),
                )
            } else {
                None
            }
        });

    if let Some(commit_date) = commit_date {
        if !commit_date.is_empty() && !status_date.is_empty() && commit_date.as_str() > status_date
        {
            warnings.push(format!(
                "Latest code commit ({}) is later than STATUS update ({}), documentation may be out of sync",
                commit_date, status_date
            ));
        } else {
            ok.push("STATUS update time is in sync with code".to_string());
        }
    }
}

fn check_phase_files(doc_root: &Path, phase: &str, mode: &str, warnings: &mut Vec<String>) {
    let spec_required =
        phase == "SPEC" || (mode != "fast" && matches!(phase, "TASK" | "DEV" | "TEST" | "DONE"));
    if spec_required && !doc_root.join("SPEC.md").exists() {
        warnings.push(format!("Phase is {} but SPEC.md is missing", phase));
    }
}

fn check_spec_ac(
    doc_root: &Path,
    mode: &str,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let spec_file = doc_root.join("SPEC.md");
    if !spec_file.exists() {
        return;
    }
    if let Ok(content) = fs::read_to_string(&spec_file) {
        let has_ac = content.contains("SPEC-AC-")
            || content.contains("## Acceptance")
            || content.contains("## 5. Acceptance Criteria")
            || content.contains("Acceptance");
        if !has_ac {
            match mode {
                "full" | "quick" => {
                    errors.push(format!(
                        "spec_missing_ac: {} mode SPEC missing testable acceptance criteria",
                        mode
                    ));
                }
                _ => {
                    warnings.push(
                        "SPEC lacks explicit acceptance criteria, consider adding them".to_string(),
                    );
                }
            }
        }
    }
}

fn check_test_report(doc_root: &Path, total: usize, done: usize, warnings: &mut Vec<String>) {
    if total > 0 && done == total {
        let test_file = doc_root.join("TEST.md");
        if !test_file.exists() {
            warnings.push("All tasks completed but TEST.md is missing".to_string());
        } else if let Ok(content) = fs::read_to_string(&test_file) {
            let has_failure = content.contains("FAILED SUITES:")
                || content.contains("FAIL: ")
                || content.contains("FAILED:")
                || content.contains("NOT PASSED:");
            if has_failure {
                warnings.push("TEST.md reports failed tests".to_string());
            }
        }
    }
}

// ══════════════════════════════════════════════════════════════════════════════
// Validate logic (from validate.rs)
// ══════════════════════════════════════════════════════════════════════════════

fn check_directories(doc_root: &Path, fixed: &mut Vec<String>) {
    let project_temp = if Path::new("temp").is_dir() && !Path::new("tmp").is_dir() {
        "temp"
    } else {
        "tmp"
    };

    let dirs = [
        doc_root.join("issue"),
        doc_root.join("task"),
        PathBuf::from("tests"),
        PathBuf::from(project_temp),
    ];

    for dir in &dirs {
        if !dir.exists() {
            if let Err(e) = fs::create_dir_all(dir) {
                eprintln!(
                    "[dow] warning: failed to create directory ({}): {}",
                    dir.display(),
                    e
                );
            } else {
                fixed.push(format!("created_dir:{}", dir.display()));
            }
        }
    }
}

fn check_gitignore(fixed: &mut Vec<String>) {
    let project_temp = if Path::new("temp").is_dir() && !Path::new("tmp").is_dir() {
        "temp/"
    } else {
        "tmp/"
    };
    let claim_lock_entry = ".dev-doc/**/claim.lock";

    let required_entries: &[&str] = &[project_temp, claim_lock_entry];

    if Path::new(".gitignore").exists() {
        let content = match fs::read_to_string(".gitignore") {
            Ok(content) => content,
            Err(error) => {
                eprintln!("[dow] warning: .gitignore cannot be read: {error}");
                return;
            }
        };
        let mut new_content = content.clone();

        for &entry in required_entries {
            if !new_content.lines().any(|l| l.trim() == entry) {
                if !new_content.ends_with('\n') {
                    new_content.push('\n');
                }
                new_content.push_str(entry);
                new_content.push('\n');
            }
        }

        if new_content != content {
            if let Err(e) = fs::write(".gitignore", &new_content) {
                eprintln!("[dow] warning: failed to update .gitignore: {}", e);
            } else {
                fixed.push("gitignore_updated".to_string());
            }
        }
    } else {
        let content = required_entries.join("\n") + "\n";
        if let Err(e) = fs::write(".gitignore", &content) {
            eprintln!("[dow] warning: failed to create .gitignore: {}", e);
        } else {
            fixed.push("gitignore_created".to_string());
        }
    }
}

fn check_stale_root_files(doc_root: &Path, warnings: &mut Vec<String>) {
    let base_path = Path::new(crate::core::DOC_DIR);
    if doc_root == base_path {
        return;
    }

    for subdir in &["issue", "task"] {
        let root_dir = base_path.join(subdir);
        if !root_dir.is_dir() {
            continue;
        }
        let entries = match fs::read_dir(&root_dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".md") {
                warnings.push(format!(
                    "stale file in .dev-doc root: {}/{} (should be in {})",
                    subdir,
                    name,
                    doc_root.display()
                ));
            }
        }
    }
}

/// Detect a legacy `dev-doc/` directory (no leading dot) that still holds
/// dev-flow-managed content (STATUS.yaml). dev-flow has migrated to `.dev-doc/`;
/// such a directory will silently shadow the new layout and should be renamed.
fn check_legacy_doc_dir(warnings: &mut Vec<String>) {
    let legacy = Path::new(crate::core::DOC_DIR_LEGACY);
    if !legacy.is_dir() {
        return;
    }
    // Only flag if it carries dev-flow characteristics (STATUS.yaml anywhere),
    // to avoid misidentifying an unrelated `dev-doc/` directory.
    let has_status = fs::read_dir(legacy)
        .map(|entries| {
            entries
                .flatten()
                .any(|e| e.path().is_dir() && e.path().join("STATUS.yaml").exists())
        })
        .unwrap_or(false);
    let has_top_status = legacy.join("STATUS.yaml").exists();
    if !has_status && !has_top_status {
        return;
    }
    warnings.push(
        "legacy `dev-doc/` directory detected (contains STATUS.yaml); dev-flow now uses `.dev-doc/` — run `mv dev-doc .dev-doc` to migrate".to_string(),
    );
}

// ══════════════════════════════════════════════════════════════════════════════
// Fix logic (from fix.rs)
// ══════════════════════════════════════════════════════════════════════════════

/// Read-only probe for the cross-version migrations that `--fix --global`
/// performs. Each returned line names one pending migration; an empty list
/// lets a plain --fix run normally.
fn pending_cross_version_migrations(doc_root: &Path) -> Vec<String> {
    let mut pending = Vec::new();
    let mut refs_tasks = 0usize;
    let mut legacy_batches = 0usize;
    let mut legacy_tests = 0usize;

    // Migrations cover every branch, not just the current one.
    let mut roots: Vec<PathBuf> = match fs::read_dir(doc_root) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && path.join("STATUS.yaml").exists())
            .collect(),
        Err(_) => Vec::new(),
    };
    roots.sort();
    if !roots.iter().any(|path| path == doc_root) && doc_root.join("STATUS.yaml").exists() {
        roots.push(doc_root.to_path_buf());
    }

    for root in &roots {
        let task_dir = root.join("task");
        let issue_dir = root.join("issue");

        if task_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&task_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !name.ends_with(".md")
                        || !(name.starts_with("task_") || name.starts_with("done_task_"))
                    {
                        continue;
                    }
                    let Ok(content) = fs::read_to_string(entry.path()) else {
                        continue;
                    };
                    if crate::core::task_refs::migrate_task_content(&content)
                        .map(|m| m.is_some())
                        .unwrap_or(true)
                    {
                        refs_tasks += 1;
                    }
                    if crate::core::task::has_legacy_test_scope(&content) {
                        legacy_tests += 1;
                    }
                    if legacy_batch_name(&name).is_some() {
                        legacy_batches += 1;
                    }
                }
            }
        }
        if issue_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&issue_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !name.ends_with(".md") {
                        continue;
                    }
                    let rest = name
                        .strip_prefix("closed_issue_")
                        .or_else(|| name.strip_prefix("issue_"))
                        .unwrap_or("");
                    if find_date_in_name(rest.trim_end_matches(".md")).is_none() {
                        continue;
                    }
                    if legacy_batch_name(&name).is_some() {
                        legacy_batches += 1;
                    }
                }
            }
        }
    }

    if legacy_batches > 0 {
        pending.push(format!(
            "{legacy_batches} legacy per-batch task/issue file(s) to merge into per-day files"
        ));
    }
    if refs_tasks > 0 {
        pending.push(format!(
            "{refs_tasks} task file(s) with legacy refs to migrate to JSON string lists"
        ));
    }
    if legacy_tests > 0 {
        pending.push(format!(
            "{legacy_tests} task file(s) with tests declared under files to move to a top-level test list"
        ));
    }

    let archive = crate::core::archive_db::archive_base().join("archive.db");
    if archive.exists() {
        if let Ok(conn) = rusqlite::Connection::open_with_flags(
            &archive,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ) {
            if crate::core::archive_db::has_legacy_test_column(&conn) {
                pending.push(
                    "archive.db: tasks table still uses the legacy files_test column".to_string(),
                );
            }
            if has_legacy_archive_refs(&conn) {
                pending
                    .push("archive.db: archived refs to migrate to JSON string lists".to_string());
            }
            if has_legacy_archive_source_file(&conn) {
                pending.push(
                    "archive.db: source_file values to normalize to per-day names".to_string(),
                );
            }
        }
    }

    pending
}
/// A per-batch filename carries more than a date after the item prefix.
/// Whether a filename is a legacy per-batch item file. Covers both the
/// plain batch suffix (`issue_<date>_<seq>.md`) and the old source-marked
/// form (`issue_<source>_<date>_<seq>.md`).
fn legacy_batch_name(name: &str) -> Option<String> {
    let stem = name.trim_end_matches(".md");
    let rest = stem
        .strip_prefix("done_task_")
        .or_else(|| stem.strip_prefix("task_"))
        .or_else(|| stem.strip_prefix("closed_issue_"))
        .or_else(|| stem.strip_prefix("issue_"))?;
    // Strip an optional legacy source marker before the date.
    let rest = match find_date_in_name(rest) {
        Some(_) => rest,
        None => {
            let after_marker = rest.split_once('_')?.1;
            find_date_in_name(after_marker)?;
            after_marker
        }
    };
    let date = find_date_in_name(rest)?;
    let tail = rest.strip_prefix(&date)?.trim_start_matches('_');
    (!tail.is_empty()).then(|| name.to_string())
}

/// Whether any archived refs value is not yet a JSON string list.
fn has_legacy_archive_refs(conn: &rusqlite::Connection) -> bool {
    let Ok(mut stmt) = conn.prepare("SELECT refs FROM tasks") else {
        return false;
    };
    let rows: Vec<Option<String>> = stmt
        .query_map([], |row| row.get::<_, Option<String>>(0))
        .map(|rows| rows.filter_map(|row| row.ok()).collect())
        .unwrap_or_default();
    drop(stmt);
    rows.into_iter().flatten().any(|raw| {
        crate::core::task_refs::migrate(&raw)
            .map(|refs| serde_json::to_string(&refs).ok().is_some_and(|e| e != raw))
            .unwrap_or(true)
    })
}

/// Whether any archived source_file value is still per-batch.
fn has_legacy_archive_source_file(conn: &rusqlite::Connection) -> bool {
    let mut found = false;
    for (table, prefix) in [("tasks", "task"), ("issues", "issue")] {
        let Ok(mut stmt) = conn.prepare(&format!("SELECT DISTINCT source_file FROM {table}"))
        else {
            continue;
        };
        let files: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map(|rows| rows.filter_map(|row| row.ok()).collect())
            .unwrap_or_default();
        drop(stmt);
        for file in files {
            if crate::core::archive_db::has_legacy_source_file(&conn, &file, prefix) {
                found = true;
            }
        }
    }
    found
}

/// Run auto-fix on issue and task files, returns (fixed_items, unfixable_items)
// ══════════════════════════════════════════════════════════════════════════════
// Fix logic (from fix.rs) — atomic step engine
// ══════════════════════════════════════════════════════════════════════════════

/// File steps plan their exact writes/deletes before snapshotting or applying
/// them. Archive steps roll back through their own transaction.
struct FixStep {
    name: &'static str,
    global_only: bool,
    tracks_files: bool,
}

/// A fix step failed mechanically. The step's writes were rolled back to
/// the end state of the last successful step; `message` explains the
/// original error and `restore_errors` names files the rollback itself
/// could not bring back.
struct StepFailure {
    step: &'static str,
    message: String,
    restore_errors: Vec<String>,
}

/// Run the atomic fix-step chain. Steps run in order and span every
/// document root, because cross-version migrations must adapt all branches
/// together. On the first mechanical failure the failed step is restored
/// to the end state of the last successful step, all later steps are
/// skipped, and the caller renders the human-intervention report.
/// Data-level unfixable items do not fail a step: they leave the file
/// structure intact and are reported for manual repair.
fn run_auto_fix(
    roots: &[PathBuf],
    global: bool,
    prefixed: bool,
) -> (Vec<String>, Vec<String>, Option<StepFailure>) {
    let steps = [
        FixStep {
            name: "merge legacy per-batch files into per-day files",
            global_only: true,
            tracks_files: true,
        },
        FixStep {
            name: "migrate legacy task refs to JSON string lists",
            global_only: true,
            tracks_files: true,
        },
        FixStep {
            name: "fix issue files",
            global_only: false,
            tracks_files: true,
        },
        FixStep {
            name: "fix task files",
            global_only: false,
            tracks_files: true,
        },
        FixStep {
            name: "renumber tasks",
            global_only: false,
            tracks_files: true,
        },
        FixStep {
            name: "renumber issues",
            global_only: false,
            tracks_files: true,
        },
        FixStep {
            name: "move tests from files to a top-level test list",
            global_only: true,
            tracks_files: true,
        },
        FixStep {
            name: "archive.db refs migration",
            global_only: true,
            tracks_files: false,
        },
        FixStep {
            name: "archive.db files_test column rename",
            global_only: true,
            tracks_files: false,
        },
        FixStep {
            name: "archive.db source_file normalization",
            global_only: true,
            tracks_files: false,
        },
    ];

    let mut fixed = Vec::new();
    let mut unfixable = Vec::new();

    for step in &steps {
        if step.global_only && !global {
            continue;
        }

        let mut changes = FileChanges::new();
        let mut restore_errors = Vec::new();
        let (step_fixed, step_unfixable, mut failed) =
            run_step(step, roots, prefixed, &mut changes, &mut restore_errors);
        if failed.is_none() {
            failed = step_unfixable
                .iter()
                .find(|message| message.contains("file cannot be read"))
                .cloned();
        }
        unfixable.extend(step_unfixable);

        let snapshot = if step.tracks_files && failed.is_none() {
            match FileSnapshot::take(changes.keys()) {
                Ok(snapshot) => Some(snapshot),
                Err(error) => {
                    unfixable.push(error.clone());
                    failed = Some(error);
                    None
                }
            }
        } else {
            None
        };
        if snapshot.is_some() {
            failed = file_snapshot::apply(&changes).err();
        }

        if let Some(message) = failed {
            // The step was rolled back, so its own success messages describe
            // changes that no longer exist and are dropped. Messages from
            // earlier successful steps stay in `fixed`; data-level unfixable
            // items found by this step stay — they reflect real file content
            // that the rollback restores intact.
            if let Some(snapshot) = snapshot {
                restore_errors.extend(snapshot.restore());
            }
            return (
                fixed,
                unfixable,
                Some(StepFailure {
                    step: step.name,
                    message,
                    restore_errors,
                }),
            );
        }
        fixed.extend(step_fixed);
    }

    (fixed, unfixable, None)
}

/// Execute one fix step across all roots. The returned `Option<String>` is
/// `Some(failure)` only on a mechanical write error that leaves the step
/// half-applied.
fn run_step(
    step: &FixStep,
    roots: &[PathBuf],
    prefixed: bool,
    changes: &mut FileChanges,
    restore_errors: &mut Vec<String>,
) -> (Vec<String>, Vec<String>, Option<String>) {
    let mut fixed = Vec::new();
    let mut unfixable = Vec::new();

    match step.name {
        "merge legacy per-batch files into per-day files" => {
            let mut merged_unfixable = Vec::new();
            for root in roots {
                let mut root_fixed = Vec::new();
                migrate_legacy_files(
                    &root.join("issue"),
                    &root.join("task"),
                    &mut root_fixed,
                    &mut merged_unfixable,
                    changes,
                );
                let prefix = prefix_for(root, prefixed);
                fixed.extend(root_fixed.into_iter().map(|msg| format!("{prefix}{msg}")));
            }
            // A merge reports either a write or delete failure, both
            // mechanical: the whole step must roll back.
            if let Some(message) = merged_unfixable.first() {
                return (fixed, unfixable, Some(message.clone()));
            }
        }
        "migrate legacy task refs to JSON string lists" => {
            for root in roots {
                let task_dir = root.join("task");
                let prefix = prefix_for(root, prefixed);
                for path in crate::core::task::all_task_files_including_done(&task_dir) {
                    let migrated = fs::read_to_string(&path)
                        .map_err(|error| format!("file cannot be read: {error}"))
                        .and_then(|content| {
                            crate::core::task_refs::migrate_task_content(&content)
                                .map_err(|error| error.to_string())
                        });
                    match migrated {
                        Ok(Some(content)) => {
                            fixed.push(format!(
                                "{}{}: migrated refs to source and requirement lists",
                                prefix,
                                path.display()
                            ));
                            changes.insert(path, Some(content.into_bytes()));
                        }
                        Ok(None) => {}
                        Err(error) => {
                            unfixable.push(format!("{}{}: {error}", prefix, path.display()))
                        }
                    }
                }
            }
        }
        "fix issue files" => {
            for root in roots {
                let prefix = prefix_for(root, prefixed);
                let issue_dir = root.join("issue");
                if !issue_dir.is_dir() {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&issue_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.ends_with(".md")
                            && (name.starts_with("issue_") || name.starts_with("closed_issue_"))
                        {
                            let (f, u) = fix_issue_file(&entry.path(), changes);
                            fixed.extend(f.into_iter().map(|msg| format!("{prefix}{msg}")));
                            unfixable.extend(u.into_iter().map(|msg| format!("{prefix}{msg}")));
                        }
                    }
                }
            }
        }
        "fix task files" => {
            for root in roots {
                let prefix = prefix_for(root, prefixed);
                let task_dir = root.join("task");
                if !task_dir.is_dir() {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&task_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if name.ends_with(".md")
                            && (name.starts_with("task_") || name.starts_with("done_task_"))
                        {
                            let (f, u) = fix_task_file(&entry.path(), changes);
                            fixed.extend(f.into_iter().map(|msg| format!("{prefix}{msg}")));
                            unfixable.extend(u.into_iter().map(|msg| format!("{prefix}{msg}")));
                        }
                    }
                }
            }
        }
        "renumber tasks" => {
            for root in roots {
                let prefix = prefix_for(root, prefixed);
                match crate::core::renumber::plan(
                    &root.join("task"),
                    crate::core::item_id::ItemKind::Task,
                    changes,
                ) {
                    Ok(result) => {
                        if result.changed > 0 {
                            if let Err(error) =
                                update_task_id_references(root, &result.mappings, changes)
                            {
                                return (
                                    fixed,
                                    unfixable,
                                    Some(format!("task renumbering failed: {error}")),
                                );
                            }
                            fixed.push(format!(
                                "{prefix}task global sequence renumbering: fixed {} items",
                                result.changed
                            ));
                        }
                    }
                    Err(error) => {
                        return (
                            fixed,
                            unfixable,
                            Some(format!("task renumbering failed: {error}")),
                        );
                    }
                }
            }
        }
        "renumber issues" => {
            for root in roots {
                let prefix = prefix_for(root, prefixed);
                match crate::core::renumber::plan(
                    &root.join("issue"),
                    crate::core::item_id::ItemKind::Issue,
                    changes,
                ) {
                    Ok(result) => {
                        if result.changed > 0 {
                            fixed.push(format!(
                                "{prefix}issue global sequence renumbering: fixed {} items",
                                result.changed
                            ));
                        }
                    }
                    Err(error) => {
                        return (
                            fixed,
                            unfixable,
                            Some(format!("issue renumbering failed: {error}")),
                        );
                    }
                }
            }
        }
        "move tests from files to a top-level test list" => {
            for root in roots {
                let prefix = prefix_for(root, prefixed);
                let task_dir = root.join("task");
                if !task_dir.is_dir() {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&task_dir) {
                    for entry in entries.flatten() {
                        let name = entry.file_name().to_string_lossy().to_string();
                        if !name.ends_with(".md")
                            || !(name.starts_with("task_") || name.starts_with("done_task_"))
                        {
                            continue;
                        }
                        let content = match fs::read_to_string(entry.path()) {
                            Ok(content) => content,
                            Err(error) => {
                                return (
                                    fixed,
                                    unfixable,
                                    Some(format!(
                                        "{}: file cannot be read: {error}",
                                        entry.path().display()
                                    )),
                                )
                            }
                        };
                        let Some(migrated) = crate::core::task::migrate_legacy_test_scope(&content)
                        else {
                            continue;
                        };
                        changes.insert(entry.path(), Some(migrated.into_bytes()));
                        fixed.push(format!(
                            "{prefix}{}: moved tests from files to a top-level test list",
                            name
                        ));
                    }
                }
            }
        }
        "archive.db refs migration"
        | "archive.db files_test column rename"
        | "archive.db source_file normalization" => {
            let (failure, note, recovery_errors) = archive_step(|conn| match step.name {
                "archive.db refs migration" => {
                    crate::core::archive_db::migrate_refs(conn).map(|(count, skipped)| {
                        unfixable.extend(skipped);
                        (count > 0).then(|| format!("archive.db: migrated refs for {count} tasks"))
                    })
                }
                "archive.db files_test column rename" => {
                    crate::core::archive_db::migrate_test_column(conn).map(|renamed| {
                        renamed.then(|| "archive.db: renamed files_test column to test".to_string())
                    })
                }
                _ => crate::core::archive_db::migrate_source_file_names(conn).map(|count| {
                    (count > 0).then(|| {
                        format!(
                            "archive.db: normalized {count} source_file value(s) to per-day names"
                        )
                    })
                }),
            });
            unfixable.extend(recovery_errors.iter().cloned());
            restore_errors.extend(recovery_errors);
            if let Some(message) = failure {
                return (fixed, unfixable, Some(message));
            }
            if let Some(note) = note {
                fixed.push(note);
            }
        }
        _ => {}
    }

    (fixed, unfixable, None)
}

/// Run one archive migration with transaction protection and a byte fallback.
/// Backup precedes even opening/initializing the schema. Each step has its own
/// checkpoint so a later failure preserves earlier successful DB migrations.
/// Returns (failure, success note, recovery errors).
fn archive_step<F>(migrate: F) -> (Option<String>, Option<String>, Vec<String>)
where
    F: FnOnce(&rusqlite::Connection) -> Result<Option<String>, DowError>,
{
    let archive_base = crate::core::archive_db::archive_base();
    let backup =
        match crate::core::archive_backup::ArchiveBackup::take(&archive_base.join("archive.db")) {
            Ok(Some(backup)) => backup,
            Ok(None) => return (None, None, Vec::new()),
            Err(error) => return (Some(error), None, Vec::new()),
        };
    let result = crate::core::archive_db::open_or_create(&archive_base).and_then(|conn| {
        let result = migrate(&conn);
        // All statements/transactions and the connection must be closed before
        // hashing or restoring the single-file DELETE-journal database.
        drop(conn);
        result
    });
    match result {
        Ok(note) => (None, note, Vec::new()),
        Err(error) => {
            let recovery_errors = backup.restore_if_changed().err().into_iter().collect();
            (
                Some(format!("archive.db: migration failed - {error}")),
                None,
                recovery_errors,
            )
        }
    }
}

/// Fix a single issue file, returns (fixed, unfixable)
fn fix_issue_file(path: &Path, changes: &mut FileChanges) -> (Vec<String>, Vec<String>) {
    let mut fixed = Vec::new();
    let mut unfixable = Vec::new();
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(error) => {
            return (
                fixed,
                vec![format!("{}: file cannot be read: {error}", path.display())],
            )
        }
    };

    let errors = doc_validator::validate_issue_file(path);
    if errors.is_empty() {
        return (fixed, unfixable);
    }

    let mut new_content = content.clone();
    let mut needs_write = false;

    for error in &errors {
        match error.kind {
            doc_validator::ErrorKind::MissingFrontmatter => {
                let item_count = new_content.lines().filter(|l| l.starts_with("- [")).count();
                let fm = format!("---\nnums: {}\n---\n\n", item_count);
                new_content = format!("{}{}", fm, new_content);
                needs_write = true;
                fixed.push(format!("{}: added frontmatter", filename));
            }
            doc_validator::ErrorKind::MissingRequiredField if error.fixable => {
                if error.message.contains("nums") {
                    let item_count = new_content.lines().filter(|l| l.starts_with("- [")).count();
                    new_content = insert_fm_field(&new_content, "nums", &item_count.to_string());
                    needs_write = true;
                    fixed.push(format!("{}: added nums field", filename));
                }
            }
            _ => {
                unfixable.push(format!("{}: {}", filename, error.message));
            }
        }
    }

    if errors
        .iter()
        .any(|error| error.message.contains("missing type field"))
    {
        let (with_types, inserted) = insert_item_types(&new_content, "other");
        if inserted > 0 {
            new_content = with_types;
            needs_write = true;
            fixed.push(format!(
                "{}: added type (other) to {} item(s)",
                filename, inserted
            ));
        }
    }

    let (with_valid_types, replaced) = replace_invalid_issue_types(&new_content);
    if replaced > 0 {
        new_content = with_valid_types;
        needs_write = true;
        fixed.push(format!(
            "{}: replaced {} invalid type(s) with other",
            filename, replaced
        ));
    }

    if needs_write {
        changes.insert(path.to_path_buf(), Some(new_content.into_bytes()));
    }

    (fixed, unfixable)
}

/// Plan fixes for a single task file, returning (fixed, unfixable).
fn update_task_id_references(
    root: &Path,
    mappings: &[(u32, u32)],
    changes: &mut FileChanges,
) -> Result<(), String> {
    let mut targets = crate::core::task::all_task_files_including_done(&root.join("task"));
    for directory in [root.join("issue")] {
        if let Ok(entries) = fs::read_dir(&directory) {
            targets.extend(entries.flatten().filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                (name.ends_with(".md")
                    && (name.starts_with("issue_") || name.starts_with("closed_issue_")))
                .then(|| entry.path())
            }));
        }
    }

    // Duplicate IDs can be created by manual edits or merges, and an existing
    // reference cannot tell which duplicate the user intended. Do not guess:
    // expose every renumbered candidate so users can resolve it by task meaning.
    let mut mapping: std::collections::BTreeMap<u32, std::collections::BTreeSet<u32>> =
        std::collections::BTreeMap::new();
    for &(old, new) in mappings {
        mapping.entry(old).or_default().insert(new);
    }
    if mapping.is_empty() {
        return Ok(());
    }

    let replacements: Vec<_> = mapping
        .into_iter()
        .map(|(old, candidates)| {
            let new_ids = candidates
                .into_iter()
                .map(|new| format!("TASK-T{new:03}"))
                .collect::<Vec<_>>()
                .join(", ");
            (format!("TASK-T{old:03}"), new_ids)
        })
        .collect();
    for path in targets {
        let original = match changes.get(&path) {
            Some(Some(bytes)) => String::from_utf8(bytes.clone())
                .map_err(|error| format!("cannot decode {}: {error}", path.display()))?,
            Some(None) => continue,
            None => fs::read_to_string(&path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
        };
        let mut updated = String::with_capacity(original.len());
        for line in original.split_inclusive('\n') {
            // The task heading has already received its own ID from the
            // renumber plan. Only rewrite mentions in the remaining content.
            if line.starts_with("- [") {
                updated.push_str(line);
                continue;
            }
            let mut rewritten = line.to_string();
            let mut temporary = Vec::new();
            for (index, (old_id, new_id)) in replacements.iter().enumerate() {
                let marker = format!("\u{1f}dow-task-id-{index}\u{1f}");
                rewritten = rewritten.replace(old_id, &marker);
                temporary.push((marker, new_id));
            }
            for (marker, new_id) in temporary {
                rewritten = rewritten.replace(&marker, new_id);
            }
            updated.push_str(&rewritten);
        }
        if updated != original {
            changes.insert(path, Some(updated.into_bytes()));
        }
    }
    Ok(())
}

fn fix_task_file(path: &Path, changes: &mut FileChanges) -> (Vec<String>, Vec<String>) {
    let mut fixed = Vec::new();
    let mut unfixable = Vec::new();
    let filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    let content = match fs::read_to_string(path) {
        Ok(c) => c,
        Err(error) => {
            return (
                fixed,
                vec![format!("{}: file cannot be read: {error}", path.display())],
            )
        }
    };

    let errors = doc_validator::validate_task_file(path);
    if errors.is_empty() {
        return (fixed, unfixable);
    }

    let mut new_content = content.clone();
    let mut needs_write = false;

    for error in &errors {
        match error.kind {
            doc_validator::ErrorKind::MissingFrontmatter => {
                let item_count = new_content.lines().filter(|l| l.starts_with("- [")).count();
                let fm = format!("---\ntitle: TASK - \nnums: {}\n---\n\n", item_count);
                new_content = format!("{}{}", fm, new_content);
                needs_write = true;
                fixed.push(format!("{}: added frontmatter", filename));
            }
            doc_validator::ErrorKind::MissingRequiredField if error.fixable => {
                if error.message.contains("title") {
                    new_content = insert_fm_field(&new_content, "title", "TASK - ");
                    needs_write = true;
                    fixed.push(format!("{}: added title field", filename));
                } else if error.message.contains("nums") {
                    let item_count = new_content.lines().filter(|l| l.starts_with("- [")).count();
                    new_content = insert_fm_field(&new_content, "nums", &item_count.to_string());
                    needs_write = true;
                    fixed.push(format!("{}: added nums field", filename));
                }
            }
            _ => {
                unfixable.push(format!("{}: {}", filename, error.message));
            }
        }
    }

    if needs_write {
        changes.insert(path.to_path_buf(), Some(new_content.into_bytes()));
    }

    (fixed, unfixable)
}

/// Merge legacy per-batch issue/task files (with source/seq and
/// closed_/done_ segments) into per-day files and migrate issue items to a
/// per-item `type` field.
fn migrate_legacy_files(
    issue_dir: &Path,
    task_dir: &Path,
    fixed: &mut Vec<String>,
    unfixable: &mut Vec<String>,
    changes: &mut FileChanges,
) {
    migrate_legacy_dir(issue_dir, ItemKind::Issue, fixed, unfixable, changes);
    migrate_legacy_dir(task_dir, ItemKind::Task, fixed, unfixable, changes);
}

fn migrate_legacy_dir(
    dir: &Path,
    kind: ItemKind,
    fixed: &mut Vec<String>,
    unfixable: &mut Vec<String>,
    changes: &mut FileChanges,
) {
    if !dir.is_dir() {
        return;
    }
    let prefix = match kind {
        ItemKind::Issue => "issue_",
        ItemKind::Task => "task_",
    };

    let mut entries: Vec<_> = match fs::read_dir(dir) {
        Ok(entries) => entries.flatten().collect(),
        Err(_) => return,
    };
    entries.sort_by_key(|entry| entry.file_name());

    let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".md") {
            continue;
        }
        let rest = match kind {
            ItemKind::Issue => name
                .strip_prefix("closed_issue_")
                .or_else(|| name.strip_prefix("issue_")),
            ItemKind::Task => name
                .strip_prefix("done_task_")
                .or_else(|| name.strip_prefix("task_")),
        };
        let Some(rest) = rest else {
            continue;
        };
        let Some(date) = find_date_in_name(rest.trim_end_matches(".md")) else {
            continue;
        };
        match fs::read_to_string(entry.path()) {
            Ok(content) => groups.entry(date).or_default().push((name, content)),
            Err(error) => unfixable.push(format!(
                "{}: file cannot be read: {error}",
                entry.path().display()
            )),
        }
    }

    for (date, files) in groups {
        let target_name = format!("{}{}.md", prefix, date);
        let target_path = dir.join(&target_name);
        let mut title: Option<String> = None;
        let mut bodies: Vec<String> = Vec::new();
        let mut legacy_names: Vec<String> = Vec::new();
        let mut changed = false;

        for (name, mut content) in files {
            let is_target = name == target_name;
            if kind == ItemKind::Issue {
                // Resolve the issue type before touching the file: the
                // frontmatter `source:` line is part of the decision, so the
                // per-item type is inserted first and the line removed after.
                let issue_type = resolve_issue_type(Some(&name), &content);
                if extract_frontmatter_source(&content).is_some() {
                    let with_types = insert_item_types(&content, &issue_type).0;
                    content = strip_frontmatter_source(&with_types);
                    changed = true;
                } else {
                    let (with_types, inserted) = insert_item_types(&content, &issue_type);
                    if inserted > 0 {
                        content = with_types;
                        changed = true;
                    }
                }
            }
            if kind == ItemKind::Task && title.is_none() {
                title = frontmatter_title(&content);
            }
            if !is_target {
                legacy_names.push(name.clone());
                changed = true;
            }
            bodies.push(content_body(&content));
        }

        if !changed {
            continue;
        }

        let body = bodies
            .into_iter()
            .filter(|body| !body.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let item_count = body.lines().filter(|line| line.starts_with("- [")).count();
        let new_content = match kind {
            ItemKind::Issue => format!("---\nnums: {}\n---\n\n{}\n", item_count, body),
            ItemKind::Task => format!(
                "---\ntitle: {}\nnums: {}\n---\n\n{}\n",
                title.unwrap_or_else(|| format!("TASK - batch {}", date)),
                item_count,
                body
            ),
        };

        changes.insert(target_path, Some(new_content.into_bytes()));
        for name in &legacy_names {
            changes.insert(dir.join(name), None);
        }
        fixed.push(format!(
            "{}: merged {} legacy file(s) into the per-day file",
            target_name,
            legacy_names.len()
        ));
    }
}

fn frontmatter_title(content: &str) -> Option<String> {
    let mut in_frontmatter = false;
    for line in content.lines() {
        if line.trim() == "---" {
            if !in_frontmatter {
                in_frontmatter = true;
            } else {
                break;
            }
            continue;
        }
        if in_frontmatter {
            if let Some(rest) = line.strip_prefix("title:") {
                let value = rest.trim();
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

/// Return the Markdown body after the frontmatter block.
fn content_body(content: &str) -> String {
    if !content.starts_with("---") {
        return content.trim_end().to_string();
    }
    let mut lines = content.lines();
    // Skip the opening delimiter.
    lines.next();
    let mut body = Vec::new();
    let mut closed = false;
    for line in lines {
        if !closed {
            if line.trim() == "---" {
                closed = true;
            }
            continue;
        }
        body.push(line);
    }
    if !closed {
        return content.trim_end().to_string();
    }
    while body.first().is_some_and(|line| line.trim().is_empty()) {
        body.remove(0);
    }
    body.join("\n").trim_end().to_string()
}

/// Find the first `YYYY-MM-DD` date inside a file name.
fn find_date_in_name(name: &str) -> Option<String> {
    if !name.is_ascii() {
        return None;
    }
    for index in 0..=name.len().saturating_sub(10) {
        let candidate = &name[index..index + 10];
        if candidate.as_bytes()[4] == b'-'
            && candidate.as_bytes()[7] == b'-'
            && candidate
                .chars()
                .enumerate()
                .all(|(offset, ch)| matches!(offset, 4 | 7) || ch.is_ascii_digit())
        {
            return Some(candidate.to_string());
        }
    }
    None
}

/// The old source marker embedded in a per-batch filename, e.g. `test` in
/// `issue_test_2026-06-20_1.md`. Plain batch names have no marker.
fn filename_source_marker(name: &str) -> Option<String> {
    let stem = name.trim_end_matches(".md");
    let rest = stem
        .strip_prefix("closed_issue_")
        .or_else(|| stem.strip_prefix("issue_"))
        .or_else(|| stem.strip_prefix("done_task_"))
        .or_else(|| stem.strip_prefix("task_"))?;
    // A leading date means a plain per-batch name: `issue_<date>_<seq>.md`.
    if find_date_in_name(rest).is_some_and(|date| rest.starts_with(&date)) {
        return None;
    }
    let marker = rest.split_once('_')?.0.to_string();
    (!marker.is_empty()).then_some(marker)
}

/// Decide the issue `type` from the old filename marker and frontmatter
/// `source:` value, both optional. Legal values come from the issue spec.
fn resolve_issue_type(filename: Option<&str>, content: &str) -> String {
    let legal = crate::core::reference_spec::issue_types();
    let filename_source = filename
        .and_then(filename_source_marker)
        .map(|m| m.to_string());
    let frontmatter_source = extract_frontmatter_source(content);
    let is_legal = |value: &Option<String>| value.as_deref().is_some_and(|v| legal.contains(&v));
    match (is_legal(&filename_source), is_legal(&frontmatter_source)) {
        (true, true) => match (&filename_source, &frontmatter_source) {
            (Some(f), Some(fm)) if f == fm => f.clone(),
            // Both legal but different: the file's own declaration wins.
            (_, Some(fm)) => fm.clone(),
            _ => filename_source.unwrap_or_else(|| "other".to_string()),
        },
        (true, false) => filename_source.unwrap(),
        (false, true) => frontmatter_source.unwrap(),
        (false, false) => "other".to_string(),
    }
}

fn extract_frontmatter_source(content: &str) -> Option<String> {
    let mut in_frontmatter = false;
    for line in content.lines() {
        if line.trim() == "---" {
            if in_frontmatter {
                return None;
            }
            in_frontmatter = true;
            continue;
        }
        if in_frontmatter {
            if let Some(rest) = line.strip_prefix("source:") {
                let val = rest.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

/// Remove the frontmatter `source` line, keeping the rest of the file intact.
fn strip_frontmatter_source(content: &str) -> String {
    let mut out = Vec::new();
    let mut in_frontmatter = false;
    let mut closed = false;
    for line in content.lines() {
        if line.trim() == "---" {
            if !in_frontmatter {
                in_frontmatter = true;
            } else if !closed {
                closed = true;
            }
            out.push(line.to_string());
            continue;
        }
        if in_frontmatter && !closed && line.starts_with("source:") {
            continue;
        }
        out.push(line.to_string());
    }
    let mut result = out.join("\n");
    if content.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// Insert `- type: <issue_type>` right after the title line of every issue
/// item that lacks it. Returns the new content and how many entries were
/// augmented.
fn insert_item_types(content: &str, issue_type: &str) -> (String, usize) {
    let lines: Vec<&str> = content.lines().collect();
    let is_entry = |line: &str| line.starts_with("- [ ]") || line.starts_with("- [x]");

    let mut out = Vec::new();
    let mut inserted = 0;

    for (index, line) in lines.iter().enumerate() {
        out.push(line.to_string());
        if !is_entry(line) {
            continue;
        }

        let mut has_type = false;
        for next in lines.iter().skip(index + 1) {
            if is_entry(next) {
                break;
            }
            let trimmed = next.trim();
            if trimmed.starts_with("- type:") || trimmed.starts_with("- type：") {
                has_type = true;
                break;
            }
        }

        if !has_type {
            out.push(format!("  - type: {}", issue_type));
            inserted += 1;
        }
    }

    let mut result = out.join("\n");
    if content.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    (result, inserted)
}

fn replace_invalid_issue_types(content: &str) -> (String, usize) {
    let mut in_item = false;
    let mut replaced = 0;
    let mut out = Vec::new();
    for line in content.lines() {
        if line.starts_with("- [ ]") || line.starts_with("- [x]") {
            in_item = true;
        }
        let trimmed = line.trim();
        let value = trimmed
            .strip_prefix("- type:")
            .or_else(|| trimmed.strip_prefix("- type："));
        if in_item
            && value.is_some_and(|value| !reference_spec::issue_types().contains(&value.trim()))
        {
            let indent = &line[..line.len() - line.trim_start().len()];
            out.push(format!("{}- type: other", indent));
            replaced += 1;
        } else {
            out.push(line.to_string());
        }
    }
    let mut result = out.join("\n");
    if content.ends_with('\n') {
        result.push('\n');
    }
    (result, replaced)
}

// ══════════════════════════════════════════════════════════════════════════════
// Utility functions
// ══════════════════════════════════════════════════════════════════════════════

fn insert_fm_field(content: &str, key: &str, value: &str) -> String {
    if !content.starts_with("---") {
        return content.to_string();
    }
    if let Some(end_idx) = content[3..].find("---") {
        let fm_end = 3 + end_idx;
        let mut fm = content[3..fm_end].to_string();
        fm.push_str(&format!("{}: {}\n", key, value));
        format!("---{}---{}", fm, &content[fm_end + 3..])
    } else {
        content.to_string()
    }
}

// ══════════════════════════════════════════════════════════════════════════════
// Human output
// ══════════════════════════════════════════════════════════════════════════════

/// Replace per-file auto-fix details with count summaries for the default
/// (non-verbose) output; `dow doctor -v` prints the raw entries instead.
fn summarize_fixed(fixed: &[String], roots: &[PathBuf]) -> Vec<String> {
    if fixed.is_empty() {
        return Vec::new();
    }
    let suffix = "item(s) auto-fixed (use `dow doctor -v` for details)";
    if roots.len() <= 1 {
        return vec![format!("{} {}", fixed.len(), suffix)];
    }

    let branches: Vec<String> = roots
        .iter()
        .filter_map(|root| {
            root.file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .collect();

    let mut per_branch: BTreeMap<String, usize> = BTreeMap::new();
    let mut other = 0usize;
    for item in fixed {
        match branches
            .iter()
            .find(|branch| item.starts_with(&format!("{}: ", branch)))
        {
            Some(branch) => *per_branch.entry(branch.clone()).or_default() += 1,
            None => other += 1,
        }
    }

    let mut summary = Vec::new();
    for (branch, count) in per_branch {
        summary.push(format!("{}: {} {}", branch, count, suffix));
    }
    if other > 0 {
        summary.push(format!("{} {}", other, suffix));
    }
    summary
}

fn print_human(result: &DoctorOutput, phase: &str) {
    println!("[dow doctor] .dev-doc diagnostic report");
    println!("━━━━━━━━━━━━━━━━━━━━━━");
    println!("Phase: {}", phase);
    println!();

    if !result.fixed.is_empty() {
        println!("Auto-fixed ({} items):", result.fixed.len());
        for item in &result.fixed {
            println!("  + {}", item);
        }
        println!();
    }

    if !result.errors.is_empty() {
        println!("Errors ({} items):", result.errors.len());
        for e in &result.errors {
            println!("  x {}", e);
        }
        println!();
    }

    if !result.warnings.is_empty() {
        println!("Warnings ({} items):", result.warnings.len());
        for w in &result.warnings {
            println!("  ! {}", w);
        }
        println!();
    }

    if !result.ok.is_empty() {
        println!("OK ({} items):", result.ok.len());
        for o in &result.ok {
            println!("  . {}", o);
        }
        println!();
    }

    if result.pass {
        println!("Result: PASS");
    } else {
        println!("Result: FAIL ({} errors)", result.errors.len());
    }
}
