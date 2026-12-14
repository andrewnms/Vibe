use super::*;

#[test]
fn dropped_items_copy_without_overwriting_and_tree_items_move() {
    let base = std::env::temp_dir().join(format!("gx-drop-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("project");
    let external = base.join("external");
    std::fs::create_dir_all(root.join("folder")).unwrap();
    std::fs::create_dir_all(external.join("nested")).unwrap();
    std::fs::write(external.join("nested/file.txt"), "original").unwrap();
    let dir = Directory { path: root.clone() };
    import_local(&dir, &external.join("nested"), "folder").unwrap();
    assert_eq!(std::fs::read_to_string(root.join("folder/nested/file.txt")).unwrap(), "original");
    assert!(import_local(&dir, &external.join("nested"), "folder").is_err());
    assert!(import_local(&dir, &root.join("folder"), "folder").is_err());
    dir.change_local(&FileChange::Rename { from: "folder/nested".into(), to: "nested".into() }).unwrap();
    assert!(root.join("nested/file.txt").exists());
    assert!(!root.join("folder/nested").exists());
    std::fs::remove_dir_all(base).unwrap();
}

#[test]
fn editor_settings_preserve_defaults_and_round_trip() {
    let mut settings: EditorSettings = serde_json::from_str(r#"{"line_numbers": false}"#).unwrap();
    assert!(!settings.line_numbers);
    assert!(settings.auto_pairs);
    assert!(!settings.word_wrap);
    assert!(settings.auto_save == AutoSave::OnNavigation);
    assert!(settings.indentation == Indentation::Detect);

    settings.auto_save = AutoSave::AfterDelay;
    settings.word_wrap = true;
    settings.indentation = Indentation::Tabs;
    let json = serde_json::to_string(&settings).unwrap();
    assert!(serde_json::from_str::<EditorSettings>(&json).unwrap() == settings);
}

#[test]
fn delayed_save_waits_for_the_latest_edit() {
    let mut bench = Workbench { doc: Some(Doc::File), ..Default::default() };
    let now = Instant::now();
    let next_edit = now + Duration::from_millis(500);
    bench.schedule_save(AutoSave::AfterDelay, now);
    bench.schedule_save(AutoSave::AfterDelay, next_edit);
    assert!(!bench.file.auto_save_ready(now + AUTO_SAVE_DELAY));
    assert!(bench.file.auto_save_ready(next_edit + AUTO_SAVE_DELAY));

    bench.schedule_save(AutoSave::OnNavigation, next_edit);
    assert!(!bench.file.auto_save_ready(next_edit + AUTO_SAVE_DELAY));
}

#[test]
fn switching_file_tabs_keeps_order_and_buffer_state() {
    let file = |id, path: &str| FileBuffer {
        id,
        viewing: Some(Viewed { path: path.into(), lang: "rust".into(), note: None }),
        ..Default::default()
    };
    let mut bench = Workbench { file: file(1, "one.rs"), ..Default::default() };
    bench.file_tabs.insert(2, file(2, "two.rs"));
    bench.file.code.insert("draft");
    bench.file.code.select_range(1..3);
    bench.file.code_scroll.set_offset(gpui::point(px(0.), px(-120.)));

    assert!(bench.select_file(2));
    assert_eq!(bench.files().map(|file| file.id).collect::<Vec<_>>(), [1, 2]);

    assert!(bench.select_file(1));
    assert_eq!(bench.file.code.selected_text(), Some("ra"));
    assert_eq!(bench.file.code_scroll.offset().y, px(-120.));
    assert!(bench.file.dirty());
    bench.file.code.undo();
    assert!(bench.file.code.text.is_empty());
}

#[test]
fn local_save_keeps_an_external_edit() {
    let path = std::env::temp_dir().join(format!("gx-save-{:x}", rand::random::<u64>()));
    std::fs::write(&path, b"original").unwrap();
    assert!(write_local_file(&path, b"original", b"gx edit").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"gx edit");

    std::fs::write(&path, b"external edit").unwrap();
    assert!(!write_local_file(&path, b"gx edit", b"next gx edit").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"external edit");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn file_operations_keep_existing_destinations() {
    let root = std::env::temp_dir().join(format!("gx-files-{:x}", rand::random::<u64>()));
    std::fs::create_dir(&root).unwrap();
    let dir = Directory { path: root.clone() };
    dir.change_file(&FileChange::Create { path: "folder".into(), directory: true }).unwrap();
    let create = FileChange::Create { path: "folder/draft.txt".into(), directory: false };
    dir.change_file(&create).unwrap();
    std::fs::write(root.join("folder/draft.txt"), "draft").unwrap();
    std::fs::write(root.join("folder/taken.txt"), "existing").unwrap();
    assert!(dir.change_file(&create).is_err());
    assert!(dir.change_file(&FileChange::Rename { from: "folder/draft.txt".into(), to: "folder/taken.txt".into() }).is_err());
    assert_eq!(std::fs::read_to_string(root.join("folder/taken.txt")).unwrap(), "existing");
    dir.change_file(&FileChange::Rename { from: "folder/draft.txt".into(), to: "folder/renamed.txt".into() }).unwrap();
    assert_eq!(std::fs::read_to_string(root.join("folder/renamed.txt")).unwrap(), "draft");
    assert!(named_child("folder", "../outside").is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn tree_directory_markers_do_not_make_blank_files() {
    let tree = build_tree(&["site/", "site/src/", "site/src/main.ts", "empty/"]);
    assert_eq!(tree.len(), 2);
    assert!(tree[0].dir && tree[0].children.is_empty());
    let src = &tree[1].children[0];
    assert_eq!(src.path, "site/src");
    assert_eq!(src.children.len(), 1);
    assert_eq!(src.children[0].name, "main.ts");
}

#[test]
fn local_tree_detects_external_changes_in_nested_directories_without_git() {
    let root = std::env::temp_dir().join(format!("gx-tree-{:x}", rand::random::<u64>()));
    let nested = root.join("folder/nested");
    std::fs::create_dir_all(&nested).unwrap();
    let (files, dirs) = scan_local_tree(&root, None).unwrap();
    assert!(files.contains(&"folder/nested/".to_string()));
    assert!(scan_local_tree(&root, Some(&dirs)).is_none());

    // Leave room for the filesystem's directory timestamp granularity.
    let advance_clock = || std::thread::sleep(Duration::from_millis(30));
    advance_clock();
    std::fs::write(nested.join("new.txt"), "external").unwrap();
    let (files, dirs) = scan_local_tree(&root, Some(&dirs)).unwrap();
    assert!(files.contains(&"folder/nested/new.txt".to_string()));

    advance_clock();
    std::fs::rename(nested.join("new.txt"), nested.join("renamed.txt")).unwrap();
    let (files, dirs) = scan_local_tree(&root, Some(&dirs)).unwrap();
    assert!(!files.contains(&"folder/nested/new.txt".to_string()));
    assert!(files.contains(&"folder/nested/renamed.txt".to_string()));

    advance_clock();
    std::fs::remove_file(nested.join("renamed.txt")).unwrap();
    let (files, _) = scan_local_tree(&root, Some(&dirs)).unwrap();
    assert!(!files.contains(&"folder/nested/renamed.txt".to_string()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn parses_hunks() {
    let d = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@ fn main\n a\n-b\n+c\n d\n";
    let lines = parse_diff(d);
    assert_eq!(lines.len(), 5);
    assert!(lines[0].kind == LineKind::Hunk && lines[0].text == "fn main");
    assert_eq!((lines[2].kind == LineKind::Del, lines[2].old), (true, Some(2)));
    assert_eq!((lines[3].kind == LineKind::Add, lines[3].new), (true, Some(2)));
    assert_eq!(lines[4].new, Some(3));
}

#[test]
fn tree_sorts_dirs_first() {
    let t = build_tree(&["b.rs", "src/a.rs", "A.md"]);
    let names: Vec<_> = t.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["src", "A.md", "b.rs"]);
}

#[test]
fn compacts_single_folder_chains() {
    let t = compact(build_tree(&["examples/ios/server.py", "src/a.rs", "src/b/c.rs"]));
    let names: Vec<_> = t.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["examples/ios", "src"]);
    assert_eq!(t[0].path, "examples/ios");
}

#[test]
fn reads_renames_in_numstat() {
    let m = numstat("3\t1\ta.rs\0");
    assert_eq!(m.get("a.rs"), Some(&(3, 1)));
    let m = numstat("2\t0\t\0old.rs\0new.rs\0");
    assert_eq!(m.get("new.rs"), Some(&(2, 0)));
}

#[test]
fn sync_pulls_and_pushes_but_never_merges() {
    let base = std::env::temp_dir().join(format!("gx-sync-{:x}", rand::random::<u64>()));
    let (origin, a, b) = (base.join("origin.git"), base.join("a"), base.join("b"));
    std::fs::create_dir_all(&base).unwrap();
    let run = |dir: &std::path::Path, args: &[&str]| {
        let out = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    run(&base, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
    run(&base, &["clone", "-q", &origin.to_string_lossy(), "a"]);
    for dir in [&a] {
        run(dir, &["config", "user.email", "t@t"]);
        run(dir, &["config", "user.name", "t"]);
    }
    run(&a, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let da = Directory { path: a.clone() };
    // No upstream yet: sync publishes the branch.
    assert!(sync(&da).unwrap().starts_with("Published main"));
    assert_eq!(sync(&da).unwrap(), "Up to date");

    run(&base, &["clone", "-q", &origin.to_string_lossy(), "b"]);
    run(&b, &["config", "user.email", "t@t"]);
    run(&b, &["config", "user.name", "t"]);
    let db = Directory { path: b.clone() };

    // Ahead: pushes.
    run(&a, &["commit", "-q", "--allow-empty", "-m", "two"]);
    run(&a, &["commit", "-q", "--allow-empty", "-m", "three"]);
    assert_eq!(sync(&da).unwrap(), "Pushed 2 commits");
    // Behind: fetches and fast-forwards.
    assert_eq!(sync(&db).unwrap(), "Pulled 2 commits");

    // Both moved on: says so and leaves both alone.
    run(&a, &["commit", "-q", "--allow-empty", "-m", "from a"]);
    assert_eq!(sync(&da).unwrap(), "Pushed 1 commit");
    run(&b, &["commit", "-q", "--allow-empty", "-m", "from b"]);
    let err = sync(&db).unwrap_err();
    assert!(err.contains("both moved on"), "{err}");
    let head = git(&db, &["log", "-1", "--format=%s"]).unwrap();
    assert_eq!(head.trim(), "from b");
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn markdown_preview_styles_keep_unicode_on_character_boundaries() {
    let (text, spans) = md::inline("**`x`**—[a link](SPEC.md)");
    let styles = markdown_span_styles(&spans);
    let ranges: Vec<_> = styles.iter().map(|(range, _)| range.clone()).collect();
    assert_eq!(ranges, [0..1, 4..10]);
    assert_eq!(styles[0].1.font_weight, Some(FontWeight::SEMIBOLD));
    assert!(styles[0].1.background_color.is_some());
    assert!(ranges.iter().all(|range| text.get(range.clone()).is_some()));
}

#[test]
fn change_rows_handle_large_lists_and_collapsed_folders() {
    let changes = (0..100_000).map(|i| Change {
        path: format!("glyphs/U{i:06}.svg"), status: '?', staged: false, added: 0, removed: 0,
    }).collect();
    let status = Status { repo: true, changes, ..Default::default() };
    let rows = change_rows(&status, &HashSet::new());
    assert_eq!(rows.len(), 100_002);
    assert!(matches!(&rows[0], ChangeRow::Section(false, 100_000)));
    assert!(matches!(&rows[1], ChangeRow::Directory(false, node, 0) if node.path == "glyphs"));
    assert!(matches!(&rows[100_001], ChangeRow::File(_, 1)));
    let collapsed = HashSet::from([key(false, "glyphs")]);
    assert_eq!(visible_change_rows(&rows, &collapsed).len(), 2);
    let collapsed = HashSet::from([key(false, "")]);
    assert_eq!(visible_change_rows(&rows, &collapsed).len(), 1);
}

#[test]
fn local_file_tree_lists_more_than_twenty_thousand_entries() {
    let root = std::env::temp_dir().join(format!("gx-large-tree-{:x}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    for i in 0..20_001 {
        std::fs::write(root.join(format!("file-{i:05}")), b"").unwrap();
    }
    let (paths, _) = scan_local_tree(&root, None).unwrap();
    assert_eq!(paths.len(), 20_001);
    assert!(paths.contains(&"file-20000".to_string()));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn file_tree_rows_cover_large_expanded_folder() {
    let paths: Vec<String> = (0..100_000).map(|i| format!("glyphs/file-{i:06}")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let tree = build_tree(&refs);
    assert_eq!(visible_file_rows(&tree, &HashSet::new()).len(), 1);
    let rows = visible_file_rows(&tree, &HashSet::from(["glyphs".to_string()]));
    assert_eq!(rows.len(), 100_001);
    assert_eq!(rows.last().unwrap().0.path, "glyphs/file-099999");
}

#[test]
fn repository_probe_distinguishes_non_repository_from_transient_failure() {
    assert_eq!(repo_probe(Ok("true\n".into())), Ok(true));
    assert_eq!(repo_probe(Ok("false\n".into())), Ok(false));
    assert_eq!(repo_probe(Err("fatal: not a git repository (or any of the parent directories): .git".into())), Ok(false));
    assert!(repo_probe(Err("Vibe Host closed without a workspace reply.".into())).is_err());
    assert!(repo_probe(Err("fatal: unable to access repository: Permission denied".into())).is_err());
    assert!(repo_probe(Ok(String::new())).is_err());

    let root = std::env::temp_dir().join(format!("gx-repo-probe-{:x}", rand::random::<u64>()));
    std::fs::create_dir(&root).unwrap();
    let dir = Directory { path: root.clone() };
    assert!(!read_status(&dir).unwrap().repo);
    std::fs::remove_dir(&root).unwrap();
    assert!(read_status(&dir).is_err());
}
