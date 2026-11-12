use std::io::ErrorKind;
use std::path::Path;

use crate::error::DowError;

pub(crate) fn add(doc_root: &Path, text: &str) -> Result<String, DowError> {
    if text.trim().is_empty() {
        return Err(DowError::new("Field 'text' is required", 2));
    }
    let path = doc_root.join("CHANGELOG.md");
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == ErrorKind::NotFound => "# Changelog\n".to_string(),
        Err(error) => return Err(DowError::new(error.to_string(), 1)),
    };
    let entry = format!("- {} {}", chrono::Local::now().format("%Y-%m-%d"), text);
    let mut lines: Vec<&str> = content.lines().collect();
    let mut past_header = false;
    let mut position = lines.len();
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("# ") {
            past_header = true;
        } else if past_header && !line.trim().is_empty() {
            position = index;
            break;
        }
    }
    lines.insert(position, &entry);
    let mut output = lines.join("\n");
    if !output.ends_with('\n') {
        output.push('\n');
    }
    std::fs::write(path, output).map_err(|error| DowError::new(error.to_string(), 1))?;
    Ok(entry)
}
