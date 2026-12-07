// FrameworkTree
// spec_cmd.rs
// ├── run()
// ├── create()
// ├── schema()
// ├── get_current_mode()
// ├── spec_sections_for_mode()
// ├── spec_template()
// ├── spec_template_with_hints()
// ├── spec_template_inner()
// └── filter_json_by_mode()

// dow/src/commands/
// ├── spec_cmd.rs  -- dow spec (create/schema)
//
// Related Docs:
// - [SPEC-FILE spec](../../references/binary/.dev-doc/SPEC-FILE.md)

use crate::cli::SpecCommands;
use crate::core::{doc_root, yaml};
use crate::error::DowError;
use std::fs;

pub fn run(command: SpecCommands, _human: bool) -> Result<i32, DowError> {
    match command {
        SpecCommands::Create => create(),
        SpecCommands::Schema => schema(),
    }
}

fn create() -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let path = doc_root_path.join("SPEC.md");

    if path.exists() {
        return Err(DowError::new(
            format!(
                "{} already exists — run `dow iterate` to archive current iteration first",
                path.display()
            ),
            1,
        ));
    }

    let mode = get_current_mode();
    let content = spec_template(&mode);
    fs::write(&path, content).map_err(|e| DowError::new(e.to_string(), 1))?;

    // Silent on success
    Ok(0)
}

fn schema() -> Result<i32, DowError> {
    let mode = get_current_mode();
    let mut parsed = crate::core::reference_spec::spec_spec();
    filter_json_by_mode(&mut parsed, &mode);
    println!("{}", serde_json::to_string_pretty(&parsed).unwrap());
    Ok(0)
}

// === Mode awareness ===

fn get_current_mode() -> String {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let status_file = doc_root_path.join("STATUS.yaml");
    if !status_file.exists() {
        return "full".to_string();
    }
    let mode = yaml::get(&status_file, "mode")
        .ok()
        .flatten()
        .unwrap_or_default();
    if let Some(orig) = mode.strip_prefix("audit/") {
        orig.to_string()
    } else if mode.is_empty() {
        "full".to_string()
    } else {
        mode
    }
}

// === Template generation ===

fn spec_sections_for_mode(mode: &str) -> Vec<&'static str> {
    match mode {
        "fast" => vec!["Goal", "Acceptance", "Test Plan"],
        "mvp" => vec!["Goal", "Out of scope", "Smoke Test"],
        "quick" => vec!["Goal", "Scope", "Design", "Acceptance", "Test Plan"],
        _ => vec![
            "Goal",
            "Scope",
            "Requirements Trace",
            "Design",
            "Acceptance",
            "Risks",
            "Test Plan",
        ],
    }
}

fn spec_template(mode: &str) -> String {
    spec_template_inner(mode, false)
}

fn spec_template_with_hints(mode: &str) -> String {
    spec_template_inner(mode, true)
}

fn spec_template_inner(mode: &str, with_hints: bool) -> String {
    let sections = spec_sections_for_mode(mode);
    let title_hint = if with_hints { " <topic>" } else { "" };
    let mut out = format!("# SPEC:{}\n\n", title_hint);

    for sec in &sections {
        out.push_str(&format!("## {}\n", sec));
        match *sec {
            "Goal" => {
                if with_hints {
                    out.push_str("<objective>\n");
                }
            }
            "Scope" => {
                out.push_str("### In\n### Out\n");
            }
            "Out of scope" => {
                if with_hints {
                    out.push_str("<explicitly out-of-scope boundary>\n");
                }
            }
            "Requirements Trace" => {
                out.push_str("| Req | AC | Notes |\n| --- | --- | --- |\n");
                if with_hints {
                    out.push_str(
                        "| PRD-FR-001 or user-request | SPEC-AC-001 | ADDED / MODIFIED / REMOVED |\n",
                    );
                }
            }
            "Design" => {
                if with_hints {
                    out.push_str("<necessary design. keep it short.>\n");
                }
            }
            "Acceptance" => {
                if with_hints {
                    out.push_str("- SPEC-AC-001: <testable acceptance criteria>\n- SPEC-AC-002: <testable acceptance criteria>\n");
                } else {
                    out.push_str("- SPEC-AC-001:\n- SPEC-AC-002:\n");
                }
            }
            "Risks" => {
                if with_hints {
                    out.push_str("- <risks and fallback>\n");
                }
            }
            "Test Plan" => {
                if with_hints {
                    out.push_str("- <minimal validation approach>\n");
                } else {
                    out.push_str("- \n");
                }
            }
            "Smoke Test" => {
                if with_hints {
                    out.push_str("- <smoke test>\n");
                } else {
                    out.push_str("- \n");
                }
            }
            _ => {}
        }
        out.push('\n');
    }

    // Self Check always included
    out.push_str("## Self Check\n");
    out.push_str("- [ ] Goal is clear\n");
    if sections.contains(&"Scope") || sections.contains(&"Out of scope") {
        out.push_str("- [ ] Scope is clear\n");
    }
    if sections.contains(&"Acceptance") {
        out.push_str("- [ ] Acceptance criteria are testable\n");
    }
    out.push_str("- [ ] Matches current mode\n");
    out
}
/// Keep the mode-specific requirements and template for the current mode.
fn filter_json_by_mode(parsed: &mut serde_json::Value, mode: &str) {
    use serde_json::json;

    if let Some(arr) = parsed.get("mode_requirements").and_then(|v| v.as_array()) {
        let filtered: Vec<serde_json::Value> = arr
            .iter()
            .filter(|row| {
                if let Some(val) = row.get(mode).and_then(|v| v.as_str()) {
                    val == "\u{2713}" || !val.contains('\u{2014}')
                } else {
                    true
                }
            })
            .cloned()
            .collect();
        parsed["mode_requirements"] = json!(filtered);
    }

    let template = spec_template_with_hints(mode);
    parsed["template"] = json!(template.trim_end());
    parsed["current_mode"] = json!(mode);
}
