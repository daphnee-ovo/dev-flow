// dow/src/commands/
// ├── brainstorm.rs  -- dow brainstorm (create/schema)
//
// Related Docs:
// - [BRAINSTORM-FILE spec](../../references/binary/.dev-doc/BRAINSTORM-FILE.md)

use crate::cli::BrainstormCommands;
use crate::core::doc_root;
use crate::error::DowError;
use std::fs;


pub fn run(command: BrainstormCommands, _human: bool) -> Result<i32, DowError> {
    match command {
        BrainstormCommands::Create => create(),
        BrainstormCommands::Schema => schema(),
    }
}

fn create() -> Result<i32, DowError> {
    let doc_root_path = doc_root::resolve(crate::core::DOC_DIR);
    let path = doc_root_path.join("BRAINSTORM.md");

    if path.exists() {
        return Err(DowError::new(
            format!(
                "{} already exists — run `dow iterate` to archive current iteration first",
                path.display()
            ),
            1,
        ));
    }

    let content = brainstorm_template();
    fs::write(&path, content).map_err(|e| DowError::new(e.to_string(), 1))?;

    // Silent on success
    Ok(0)
}

fn schema() -> Result<i32, DowError> {
    let parsed = crate::core::reference_spec::brainstorm_spec();
    println!("{}", serde_json::to_string_pretty(&parsed).unwrap());
    Ok(0)
}

// === Template generation ===

fn brainstorm_template() -> String {
    r#"# Brainstorm Notes —

**Date**:

## Background & Purpose

## Key Decisions
| Decision Point | Choice | Rationale |
|----------------|--------|-----------|

## Design Approach

### Architecture

### Components

### Data Flow

### Error Handling

## Constraints & Boundaries

## Next Steps
"#
    .to_string()
}

