// Shared path and list operations.

struct BraceGroup {
    paths: Vec<String>,
    rendered: String,
}

pub(crate) fn expand_braces(input: &str) -> Vec<String> {
    let Some(open) = input.find('{') else {
        return vec![input.to_string()];
    };
    let Some(close) = input[open..].find('}') else {
        return vec![input.to_string()];
    };
    let close = open + close;
    let prefix = &input[..open];
    let suffix = &input[close + 1..];
    let inner = &input[open + 1..close];

    inner
        .split(',')
        .flat_map(|part| expand_braces(&format!("{}{}{}", prefix, part.trim(), suffix)))
        .collect()
}

pub(crate) fn expand_file_list(files: Vec<String>) -> Vec<String> {
    files
        .into_iter()
        .flat_map(|f| expand_braces(&f))
        .filter(|f| !f.trim().is_empty())
        .collect()
}

/// Apply incremental update to an array field.
/// If any item in `input` starts with '+' or '-', treat as incremental:
///   +item → append to existing, -item → remove from existing.
/// If no items have prefix → full replacement (backward compatible).
pub(crate) fn apply_incremental(input: Vec<String>, existing: Vec<String>) -> Vec<String> {
    let is_incremental = input
        .iter()
        .any(|s| s.starts_with('+') || s.starts_with('-'));
    if !is_incremental {
        return input;
    }

    let mut result = existing;
    for item in &input {
        if let Some(val) = item.strip_prefix('+') {
            let val = val.to_string();
            if !val.is_empty() && !result.contains(&val) {
                result.push(val);
            }
        } else if let Some(val) = item.strip_prefix('-') {
            result.retain(|x| x != val);
        }
        // items without prefix in incremental mode are ignored
    }
    result
}

pub(crate) fn compact_file_list(files: Vec<String>) -> Vec<String> {
    let mut groups: Vec<BraceGroup> = files
        .into_iter()
        .map(|path| BraceGroup {
            rendered: path.clone(),
            paths: vec![path],
        })
        .collect();

    loop {
        let mut best: Option<(usize, Vec<String>, String, usize)> = None;
        for index in 0..groups.len().saturating_sub(1) {
            let left = &groups[index];
            let right = &groups[index + 1];
            let mut paths = left.paths.clone();
            paths.extend(right.paths.iter().cloned());
            let Some(rendered) = brace_expression(&paths) else {
                continue;
            };
            let current_len = left.rendered.len() + 2 + right.rendered.len();
            let savings = current_len.saturating_sub(rendered.len());
            if savings > best.as_ref().map(|entry| entry.3).unwrap_or(0) {
                best = Some((index, paths, rendered, savings));
            }
        }

        let Some((index, paths, rendered, _)) = best else {
            break;
        };
        groups[index] = BraceGroup { paths, rendered };
        groups.remove(index + 1);
    }

    groups.into_iter().map(|group| group.rendered).collect()
}

fn brace_expression(paths: &[String]) -> Option<String> {
    if paths.len() < 2
        || paths
            .iter()
            .any(|path| path.contains('{') || path.contains('}') || path.contains(','))
    {
        return None;
    }

    let path_chars: Vec<Vec<char>> = paths.iter().map(|path| path.chars().collect()).collect();
    let first = path_chars.first()?;
    let natural_prefix_len = (0..first.len())
        .take_while(|&index| {
            path_chars
                .iter()
                .all(|path| path.get(index) == first.get(index))
        })
        .count();
    let prefix_len = (0..natural_prefix_len)
        .rev()
        .find(|&index| is_brace_boundary(first[index]))?
        + 1;
    let prefix: String = first[..prefix_len].iter().collect();

    let mut natural_suffix_len = 0;
    while natural_suffix_len < first.len().saturating_sub(natural_prefix_len)
        && path_chars.iter().all(|path| {
            path.len()
                .checked_sub(natural_suffix_len + 1)
                .and_then(|index| path.get(index))
                == first.get(first.len() - natural_suffix_len - 1)
        })
    {
        natural_suffix_len += 1;
    }
    let natural_suffix_start = first.len() - natural_suffix_len;
    let suffix_start = (natural_suffix_len > 0)
        .then(|| (natural_suffix_start..first.len()).find(|&index| is_brace_boundary(first[index])))
        .flatten();
    let suffix_start = suffix_start.unwrap_or(first.len());
    let suffix: String = first[suffix_start..].iter().collect();
    let common_suffix_len = first.len() - suffix_start;

    let mut choices = Vec::with_capacity(paths.len());
    for chars in &path_chars {
        let choice_end = chars.len().checked_sub(common_suffix_len)?;
        if choice_end < prefix_len {
            return None;
        }
        let choice: String = chars[prefix_len..choice_end].iter().collect();
        if choice.is_empty() || choice.trim() != choice {
            return None;
        }
        choices.push(choice);
    }
    if choices
        .iter()
        .collect::<std::collections::HashSet<_>>()
        .len()
        != choices.len()
    {
        return None;
    }

    let rendered = format!("{}{{{}}}{}", prefix, choices.join(","), suffix);
    let source_len: usize = paths.iter().map(String::len).sum();
    let source_len = source_len + 2 * (paths.len() - 1);
    (rendered.len() < source_len).then_some(rendered)
}

fn is_brace_boundary(ch: char) -> bool {
    matches!(ch, '/' | '.' | '_' | '-')
}

pub(crate) fn parse_inline_list(s: &str) -> Vec<String> {
    let trimmed = s.trim();
    // Handle [item1, item2] or ["item1", "item2"] format
    let inner = trimmed.trim_start_matches('[').trim_end_matches(']').trim();
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split(',')
        .map(|item| item.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}
