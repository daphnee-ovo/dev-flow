// FrameworkTree
// prd.rs
// ├── run()
// ├── create()
// ├── schema()
// ├── get_current_mode()
// ├── prd_sections_for_mode()
// ├── prd_template()
// ├── prd_template_with_hints()
// └── filter_json_by_mode()

// dow/src/commands/
// ├── prd.rs  -- dow prd (create/schema)
//
// Related Docs:
// - [PRD-FILE spec](../../references/binary/.dev-doc/PRD-FILE.md)

use crate::cli::PrdCommands;
use crate::core::{doc_root, yaml};
use crate::error::DowError;
use std::fs;

pub fn run(command: PrdCommands, _human: bool) -> Result<i32, DowError> {
    match command {
        PrdCommands::Create => create(),
        PrdCommands::Schema => schema(),
    }
}

fn create() -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let path = doc_root_path.join("PRD.md");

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
    let content = prd_template(&mode);
    fs::write(&path, content).map_err(|e| DowError::new(e.to_string(), 1))?;

    // Silent on success
    Ok(0)
}

fn schema() -> Result<i32, DowError> {
    let mode = get_current_mode();
    let mut parsed = crate::core::reference_spec::prd_spec();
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

fn prd_sections_for_mode(mode: &str) -> Vec<&'static str> {
    match mode {
        "fast" | "mvp" => vec![],
        "quick" => vec![
            "Background & Motivation",
            "Goals & Non-Goals",
            "Feature Requirements",
            "Success Metrics",
            "Open Questions",
        ],
        _ => vec![
            "Background & Motivation",
            "Goals & Non-Goals",
            "User Persona",
            "Feature Requirements",
            "User Flow",
            "Success Metrics",
            "Constraints & Assumptions",
            "Open Questions",
        ],
    }
}

fn prd_template(mode: &str) -> String {
    let sections = prd_sections_for_mode(mode);
    if sections.is_empty() {
        return format!(
            "# Product Requirements Document (PRD)\n\n> {} mode skips PRD phase.\n",
            mode
        );
    }

    let mut out = String::from("# Product Requirements Document (PRD)\n\n");
    for (i, sec) in sections.iter().enumerate() {
        out.push_str(&format!("## {}. {}\n", i + 1, sec));
        if *sec == "Feature Requirements" {
            out.push_str("### Must Have\n### Should Have\n### Could Have\n### Won't Have\n");
        }
        if *sec == "Goals & Non-Goals" {
            out.push_str("### Goals\n### Non-Goals (Explicitly out of scope)\n");
        }
        out.push('\n');
    }
    out
}

fn prd_template_with_hints(mode: &str) -> String {
    let sections = prd_sections_for_mode(mode);
    if sections.is_empty() {
        return format!(
            "# Product Requirements Document (PRD)\n\n> {} mode skips PRD phase.\n",
            mode
        );
    }

    let mut out = String::from("# Product Requirements Document (PRD)\n\n");
    for (i, sec) in sections.iter().enumerate() {
        out.push_str(&format!("## {}. {}\n", i + 1, sec));
        if *sec == "Feature Requirements" {
            out.push_str("### Must Have\n### Should Have\n### Could Have\n### Won't Have\n");
        }
        if *sec == "Goals & Non-Goals" {
            out.push_str("### Goals\n### Non-Goals (Explicitly out of scope)\n");
        }
        match *sec {
            "Background & Motivation" => {
                out.push_str("<Why are we doing this>\n");
            }
            "User Persona" => {
                out.push_str("<Who are the target users>\n");
            }
            "User Flow" => {
                out.push_str("<How users will use it>\n");
            }
            "Success Metrics" => {
                out.push_str("<How to measure success>\n");
            }
            "Constraints & Assumptions" => {
                out.push_str("<Prerequisites and limitations>\n");
            }
            "Open Questions" => {
                out.push_str("<Items to confirm>\n");
            }
            _ => {}
        }
        out.push('\n');
    }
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

    let template = prd_template_with_hints(mode);
    parsed["template"] = json!(template.trim_end());
    parsed["current_mode"] = json!(mode);
}
