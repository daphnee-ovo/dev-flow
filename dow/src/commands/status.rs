// dow/src/commands/
// ├── status.rs  -- dow status subcommand (read/write STATUS.yaml + mode coordination)
//
// Related Docs:
// - [STATUS specification](../../docs/dev-docs-spec/STATUS.md)
// - [CLAUDE.md - dow CLI](../../../CLAUDE.md#dow-cli)

use crate::cli::{StatusArgs, StatusCommands, StatusSetArgs};
use crate::core::{doc_root, status, yaml};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize)]
struct StatusOutput {
    version: String,
    version_tag: String,
    name: String,
    phase: String,
    mode: String,
    exec_mode: String,
    doc_root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    goals_minor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    goals_major: Option<String>,
    updated: String,
    started: String,
}

pub fn run(args: StatusArgs, human: bool) -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let status_file = doc_root_path.join("STATUS.yaml");

    if !status_file.exists() {
        return Err(DowError::new(
            format!("STATUS.yaml does not exist: {}", status_file.display()),
            1,
        ));
    }

    // Dispatch: `dow status set ...` vs `dow status [--field]`
    match args.command {
        Some(StatusCommands::Set(set_args)) => handle_write(&status_file, &set_args),
        None => handle_read(&status_file, &doc_root_path, args.field, human),
    }
}

fn handle_write(status_file: &PathBuf, args: &StatusSetArgs) -> Result<i32, DowError> {
    let input = status::StatusUpdate {
        phase: args.phase.clone(),
        mode: args.mode.clone(),
        exec_mode: args.exec_mode.clone(),
        name: args.name.clone(),
        goals_minor: args.goals_minor.clone(),
        goals_major: args.goals_major.clone(),
    };
    if let Some(warning) = status::update(status_file.parent().unwrap(), input)? {
        eprintln!("{}", warning);
    }
    Ok(0)
}

fn handle_read(
    status_file: &PathBuf,
    doc_root_path: &PathBuf,
    field: Option<String>,
    human: bool,
) -> Result<i32, DowError> {
    let map = yaml::read(status_file).map_err(|e| DowError::new(e.to_string(), 1))?;

    // Get only a specific field
    if let Some(ref key) = field {
        // Special handling for array fields
        if key == "docs" {
            let items =
                yaml::get_list(status_file, key).map_err(|e| DowError::new(e.to_string(), 1))?;
            if human {
                for item in &items {
                    println!("{}", item);
                }
            } else {
                output::print_json(&items);
            }
            return Ok(0);
        }
        let value = map.get(key).cloned().unwrap_or_default();
        println!("{}", value);
        return Ok(0);
    }

    // Read VERSION file
    let (version, version_tag) = read_version_info();

    let status = StatusOutput {
        version,
        version_tag,
        name: map.get("name").cloned().unwrap_or_default(),
        phase: map.get("phase").cloned().unwrap_or_default(),
        mode: map.get("mode").cloned().unwrap_or_default(),
        exec_mode: map
            .get("exec_mode")
            .cloned()
            .unwrap_or_else(|| "step".to_string()),
        doc_root: doc_root_path.to_string_lossy().to_string(),
        goals_minor: map.get("goals_minor").cloned().filter(|s| !s.is_empty()),
        goals_major: map.get("goals_major").cloned().filter(|s| !s.is_empty()),
        updated: map.get("updated").cloned().unwrap_or_default(),
        started: map.get("started").cloned().unwrap_or_default(),
    };

    if human {
        print_human(&status);
    } else {
        output::print_json(&status);
    }

    Ok(0)
}

fn read_version_info() -> (String, String) {
    use crate::core::version;

    let version = version::read_current().unwrap_or_else(|_| "0.0.0".to_string());

    let tag_status = std::process::Command::new("git")
        .args(["tag", "-l", &format!("v{}", version)])
        .output()
        .map(|o| {
            let output = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if output.is_empty() {
                "no-tag".to_string()
            } else {
                "tagged".to_string()
            }
        })
        .unwrap_or_else(|_| "no-tag".to_string());

    (version, tag_status)
}

fn print_human(status: &StatusOutput) {
    let branch = crate::core::doc_root::current_branch().unwrap_or_else(|| "main".to_string());
    println!("[dev-flow] Project Status Report");
    println!("━━━━━━━━━━━━━━━━━━━━━━");
    println!("Project Name: {}", status.name);
    println!("Doc Root: {}", status.doc_root);
    println!("Current Phase: {}", status.phase);
    println!("Development Mode: {}", status.mode);
    println!("Execution Mode: {}", status.exec_mode);
    println!(
        "Current Version: ({})v{} ({})",
        branch, status.version, status.version_tag
    );
    if let Some(ref g) = status.goals_minor {
        println!("Goal (minor): {}", g);
    }
    if let Some(ref g) = status.goals_major {
        println!("Goal (major): {}", g);
    }
    println!("Updated: {}", status.updated);
    println!("Started: {}", status.started);
}
