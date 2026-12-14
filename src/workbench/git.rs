//! Reading git's unified diff format, and moving files to the Trash.

use super::*;

pub(crate) fn parse_diff(text: &str) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let (mut old, mut new) = (0usize, 0usize);
    let mut in_hunk = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("@@") {
            // @@ -a,b +c,d @@ context
            let nums = rest.split("@@").next().unwrap_or("");
            for part in nums.split_whitespace() {
                let n = part[1..].split(',').next().and_then(|n| n.parse().ok()).unwrap_or(1);
                if part.starts_with('-') {
                    old = n;
                } else if part.starts_with('+') {
                    new = n;
                }
            }
            let ctx = rest.splitn(2, "@@").nth(1).unwrap_or("").trim().to_string();
            out.push(DiffLine { kind: LineKind::Hunk, old: None, new: None, text: ctx });
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(t) = line.strip_prefix('+') {
            out.push(DiffLine { kind: LineKind::Add, old: None, new: Some(new), text: t.into() });
            new += 1;
        } else if let Some(t) = line.strip_prefix('-') {
            out.push(DiffLine { kind: LineKind::Del, old: Some(old), new: None, text: t.into() });
            old += 1;
        } else if let Some(t) = line.strip_prefix(' ') {
            out.push(DiffLine { kind: LineKind::Ctx, old: Some(old), new: Some(new), text: t.into() });
            old += 1;
            new += 1;
        }
    }
    if out.is_empty() && text.contains("Binary files") {
        out.push(DiffLine { kind: LineKind::Hunk, old: None, new: None, text: "Binary file".into() });
    }
    out
}

/// Put a file in the Trash rather than deleting it outright.
pub(super) fn trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|error| format!("Couldn't move to Trash: {error}"))
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
