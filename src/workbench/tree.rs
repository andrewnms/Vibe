//! The file tree: scanning folders and laying the tree out.

use super::*;

pub(super) type TreeDirectories = Vec<(PathBuf, Option<SystemTime>)>;

pub(super) fn scan_local_tree(root: &Path, previous: Option<&TreeDirectories>) -> Option<(Vec<String>, TreeDirectories)> {
    if previous.is_some_and(|dirs| dirs.iter().all(|(path, stamp)| mtime(path) == *stamp)) {
        return None;
    }

    // Record each directory before reading it so a change during the scan
    // can still invalidate this snapshot on the next check.
    let mut dirs = Vec::new();
    let files = compose::scan_project_entries_with_limit(root, true, |dir| {
        dirs.push((dir.to_path_buf(), mtime(dir)));
    }, None);
    Some((files, dirs))
}

pub(super) fn build_tree(paths: &[&str]) -> Vec<Node> {
    // Sorted, everything under a folder arrives together, so the node to
    // add to is the last one made at its level, or a new one.
    fn insert(nodes: &mut Vec<Node>, parts: &[&str], prefix: String, leaf_is_dir: bool) {
        let Some((first, rest)) = parts.split_first() else { return };
        let path = if prefix.is_empty() { first.to_string() } else { format!("{prefix}/{first}") };
        let dir = !rest.is_empty() || leaf_is_dir;
        let pos = match nodes.last().is_some_and(|n| n.name == *first && n.dir == dir) {
            true => nodes.len() - 1,
            false => {
                nodes.push(Node { name: first.to_string(), path: path.clone(), dir, children: Vec::new() });
                nodes.len() - 1
            }
        };
        insert(&mut nodes[pos].children, rest, path, leaf_is_dir);
    }
    fn sort(nodes: &mut [Node]) {
        nodes.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        for n in nodes {
            sort(&mut n.children);
        }
    }
    let mut paths = paths.to_vec();
    paths.sort_unstable();
    paths.dedup();
    let mut root = Vec::new();
    for p in paths {
        let parts: Vec<&str> = p.trim_end_matches('/').split('/').collect();
        if parts.iter().all(|part| !matches!(*part, "" | "." | "..")) {
            insert(&mut root, &parts, String::new(), p.ends_with('/'));
        }
    }
    sort(&mut root);
    root
}

/// Fold chains of folders that hold only one folder ("src/main/java").
pub(super) fn compact(nodes: Vec<Node>) -> Vec<Node> {
    nodes
        .into_iter()
        .map(|mut n| {
            while n.dir && n.children.len() == 1 && n.children[0].dir {
                let child = n.children.pop().unwrap();
                n.name = format!("{}/{}", n.name, child.name);
                n.path = child.path;
                n.children = child.children;
            }
            n.children = compact(n.children);
            n
        })
        .collect()
}

pub(super) fn flatten<'a>(nodes: &'a [Node], depth: usize, open: &dyn Fn(&Node) -> bool, out: &mut Vec<(&'a Node, usize)>) {
    for n in nodes {
        out.push((n, depth));
        if n.dir && open(n) {
            flatten(&n.children, depth + 1, open, out);
        }
    }
}

pub(super) fn lang_for(path: &str) -> String {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "sh" | "zsh" | "bash" => "bash",
        "md" | "markdown" => "markdown",
        e => e,
    }
    .to_string()
}

pub(crate) fn media_kind_for(path: &str) -> Option<MediaKind> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    let image = match ext.as_str() {
        "png" => Some(gpui::ImageFormat::Png),
        "jpg" | "jpeg" => Some(gpui::ImageFormat::Jpeg),
        "webp" => Some(gpui::ImageFormat::Webp),
        "gif" => Some(gpui::ImageFormat::Gif),
        "svg" => Some(gpui::ImageFormat::Svg),
        "bmp" => Some(gpui::ImageFormat::Bmp),
        "tif" | "tiff" => Some(gpui::ImageFormat::Tiff),
        _ => None,
    };
    if let Some(format) = image {
        return Some(MediaKind::Image(format));
    }
    if matches!(ext.as_str(), "mp3" | "wav" | "aif" | "aiff" | "m4a" | "aac" | "flac" | "ogg" | "oga" | "opus") {
        return Some(MediaKind::Audio);
    }
    if matches!(ext.as_str(), "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "wmv" | "mpeg" | "mpg" | "3gp") {
        return Some(MediaKind::Video);
    }
    None
}

pub(super) fn is_markdown_file(path: &str) -> bool {
    matches!(path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str(), "md" | "markdown")
}

pub(super) fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub(super) fn status_style(c: &Change) -> (&'static str, u32) {
    match c.status {
        '?' => ("U", ADD_FG),
        'A' => ("A", ADD_FG),
        'D' => ("D", DEL_FG),
        'R' => ("R", 0x2b6cb0),
        _ => ("M", MOD_FG),
    }
}

pub(super) fn visible_file_rows(tree: &[Node], open: &HashSet<String>) -> Vec<(Node, usize)> {
    let mut rows = Vec::new();
    let mut refs = Vec::new();
    flatten(tree, 0, &|node| open.contains(&node.path), &mut refs);
    for (node, depth) in refs {
        rows.push((Node { name: node.name.clone(), path: node.path.clone(), dir: node.dir, children: Vec::new() }, depth));
    }
    rows
}
