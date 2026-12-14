//! Search saved workspace files and produce line locations for the editor.

use regex::{Regex, RegexBuilder};
use std::{
    io::Read,
    ops::Range,
    path::{Component, Path},
    sync::atomic::{AtomicBool, Ordering},
};

pub const RESULT_LIMIT: usize = 200;
const MAX_FILE_BYTES: u64 = 2_000_000;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "__pycache__",
    "venv",
    "Pods",
    "DerivedData",
];

#[derive(Clone)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    columns: Range<usize>,
    pub preview: String,
}

impl Hit {
    fn new(path: &str, line: usize, text: &str, columns: Range<usize>) -> Self {
        let start = text[..columns.start]
            .char_indices()
            .rev()
            .nth(48)
            .map_or(0, |(i, _)| i);
        let mut preview: String = text[start..].trim().chars().take(240).collect();
        if start > 0 {
            preview.insert(0, '…');
        }
        Self {
            path: path.to_string(),
            line,
            columns,
            preview,
        }
    }

    pub fn selection(&self, text: &str) -> Range<usize> {
        let Some((start, line)) = text
            .split('\n')
            .scan(0, |offset, line| {
                let start = *offset;
                *offset += line.len() + 1;
                Some((start, line))
            })
            .nth(self.line.saturating_sub(1))
        else {
            return text.len()..text.len();
        };
        let boundary = |column: usize| {
            let mut column = column.min(line.len());
            while !line.is_char_boundary(column) {
                column -= 1;
            }
            start + column
        };
        boundary(self.columns.start)..boundary(self.columns.end)
    }
}

#[derive(Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub limited: bool,
}

impl Results {
    fn push(&mut self, hit: Hit) -> bool {
        if self.hits.len() == RESULT_LIMIT {
            self.limited = true;
            return false;
        }
        self.hits.push(hit);
        true
    }
}

pub fn search(
    root: &Path,
    query: &str,
    regex: bool,
    case: bool,
    cancelled: &AtomicBool,
) -> Result<Results, String> {
    if query.contains(['\n', '\r', '\0']) {
        return Err("Enter a single-line search pattern.".into());
    }
    if query.len() > 4096 {
        return Err("The search pattern is too long.".into());
    }
    let pattern = if regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let compiled = RegexBuilder::new(&pattern)
        .case_insensitive(!case)
        .build()
        .map_err(|error| error.to_string())?;
    search_local(root, &compiled, cancelled)
}

fn paths(root: &Path) -> Vec<String> {
    let git = crate::platform::desktop_command_output(crate::platform::background_command("git")
        .current_dir(root)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            ".",
        ]), None);
    if let Ok(output) = git
        && output.status.success()
    {
        let mut paths: Vec<_> = output
            .stdout
            .split(|&b| b == 0)
            .filter_map(|p| std::str::from_utf8(p).ok())
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect();
        paths.sort_unstable();
        paths.dedup();
        return paths;
    }
    crate::compose::list_files(root)
}

fn search_local(root: &Path, pattern: &Regex, cancelled: &AtomicBool) -> Result<Results, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("Couldn't open the workspace: {e}"))?;
    let mut results = Results::default();
    for relative in paths(&root) {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(results);
        }
        let path = Path::new(&relative);
        if !path.components().all(|part| matches!(part, Component::Normal(name) if !SKIP_DIRS.iter().any(|skip| name == *skip))) {
            continue;
        }
        let file = root.join(path);
        if !file
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)
        {
            continue;
        }
        let Ok(file) = file.canonicalize() else {
            continue;
        };
        if !file.starts_with(&root) {
            continue;
        }
        let Ok(file) = std::fs::File::open(file) else {
            continue;
        };
        let mut text = String::new();
        if file
            .take(MAX_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .is_err()
            || text.len() as u64 > MAX_FILE_BYTES
            || text.contains('\0')
        {
            continue;
        }
        for (row, line) in text.lines().enumerate() {
            if let Some(found) = pattern.find(line)
                && !results.push(Hit::new(&relative, row + 1, line, found.range()))
            {
                return Ok(results);
            }
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn workspace_search_finds_literal_and_regex_matches_at_unicode_offsets() {
        let root = std::env::temp_dir().join(format!("kkode-search-{:x}", rand::random::<u64>()));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("node_modules")).unwrap();
        let contents = "first line\r\n  café: render(a+b)\r\n";
        fs::write(root.join("src/one.ts"), contents).unwrap();
        fs::write(root.join("src/two.ts"), "RENDER(x)").unwrap();
        fs::write(root.join("node_modules/vendor.js"), "render(a+b)").unwrap();
        let cancelled = AtomicBool::new(false);

        let literal = search(&root, "a+b", false, true, &cancelled).unwrap();
        assert_eq!(literal.hits.len(), 1);
        let hit = &literal.hits[0];
        assert_eq!(hit.line, 2);
        assert_eq!(&contents[hit.selection(contents)], "a+b");

        let regex = search(&root, r"render\(", true, false, &cancelled).unwrap();
        assert_eq!(regex.hits.len(), 2);
        fs::remove_dir_all(root).unwrap();
    }
}
