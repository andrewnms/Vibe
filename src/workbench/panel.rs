//! Opening and closing the panel and the file tree's edits.

use super::*;

impl Kkode {
    pub fn toggle_workbench(&mut self, cx: &mut Context<Self>) {
        if self.bench.open {
            self.close_workbench();
        } else {
            self.open_workbench(cx);
        }
    }

    pub fn reset_code_horizontal_scroll(&mut self) {
        let offset = self.bench.file.code_scroll.offset();
        self.bench.file.code_scroll.set_offset(gpui::point(px(0.), offset.y));
        self.bench.file.code.reveal = self.bench.editing_code;
    }

    pub fn open_workbench(&mut self, cx: &mut Context<Self>) {
        self.bench.file_menu = None;
        self.make_room(crate::docks::Tool::Workbench);
        self.bench.open = true;
        if self.bench.tree.is_none() {
            self.load_tree(cx);
        } else {
            self.read_file_tree(self.bench.tree_dirs.clone(), cx);
        }
    }

    pub fn close_workbench(&mut self) {
        self.bench.file_menu = None;
        self.save_file();
        self.bench.open = false;
        self.bench.editing_code = false;
    }

    /// Forget everything about the old folder when the workspace changes.
    pub fn reset_workbench(&mut self) {
        self.dismiss_palette_file_search();
        let open = self.bench.open;
        self.bench = Workbench {
            open,
            file_epoch: self.bench.file_epoch + 1,
            tree_revision: self.bench.tree_revision + 1,
            ..Default::default()
        };
    }

    pub(super) fn load_tree(&mut self, cx: &mut Context<Self>) {
        self.read_file_tree(None, cx);
    }

    pub(super) fn read_file_tree(&mut self, previous: Option<Arc<TreeDirectories>>, cx: &mut Context<Self>) {
        if self.bench.loading_tree {
            return;
        }
        self.bench.tree_requested = true;
        self.bench.loading_tree = true;
        let dir = Directory::from_view(self);
        let revision = self.bench.tree_revision;
        let open = self.bench.dirs_open.clone();
        cx.spawn(async move |this, cx| {
            let source = dir.clone();
            let result = cx.background_executor().spawn(async move {
                let Some((paths, dirs)) = scan_local_tree(&dir.path, previous.as_deref()) else {
                    return Ok(None);
                };
                let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
                let tree = build_tree(&refs);
                let rows = visible_file_rows(&tree, &open);
                Ok::<_, String>(Some((tree, Arc::new(dirs), rows, open)))
            }).await;
            let _ = this.update(cx, |this, cx| {
                if this.bench.tree_revision != revision || Directory::from_view(this) != source {
                    return;
                }
                this.bench.loading_tree = false;
                this.bench.last_tree_check = Some(Instant::now());
                crate::wake::poke();
                match result {
                    Ok(Some((tree, dirs, rows, open))) => {
                        this.bench.file_rows = Arc::new(if this.bench.dirs_open == open { rows } else { visible_file_rows(&tree, &this.bench.dirs_open) });
                        this.bench.tree = Some(tree);
                        this.bench.tree_dirs = Some(dirs);
                    }
                    Ok(None) => return,
                    Err(error) => this.set_notice(error),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn refresh_file_tree(&mut self, cx: &mut Context<Self>) {
        self.invalidate_file_tree();
        self.load_tree(cx);
    }

    pub(super) fn invalidate_file_tree(&mut self) {
        self.bench.tree_revision += 1;
        self.bench.loading_tree = false;
        self.bench.tree_requested = false;
        self.bench.tree_dirs = None;
        self.bench.last_tree_check = None;
    }

    pub(super) fn next_file_tree_check(&self) -> Option<Instant> {
        (self.shown && self.bench.open
            && self.bench.tree.is_some() && !self.bench.loading_tree)
            .then(|| self.bench.last_tree_check.map_or_else(Instant::now, |t| t + FILE_TREE_CHECK_INTERVAL))
    }

    pub fn dismiss_file_menu(&mut self) -> bool {
        self.bench.file_menu.take().is_some()
    }

    pub(super) fn begin_file_name(&mut self, edit: FileNameEdit) {
        if self.bench.file_busy {
            return;
        }
        let name = match &edit {
            FileNameEdit::Rename(path) => file_name(path).to_string(),
            _ => String::new(),
        };
        self.bench.file_error = None;
        self.open_palette(crate::panels::PaletteMode::FileName(edit), &name);
    }

    pub fn submit_file_name(&mut self, edit: FileNameEdit, cx: &mut Context<Self>) {
        if self.bench.file_busy {
            return;
        }
        let name = &self.query.text;
        let change = match &edit {
            FileNameEdit::NewFile(parent) => named_child(parent, name).map(|path| FileChange::Create { path, directory: false }),
            FileNameEdit::NewFolder(parent) => named_child(parent, name).map(|path| FileChange::Create { path, directory: true }),
            FileNameEdit::Rename(path) if file_name(path) == name => {
                self.palette = None;
                return;
            }
            FileNameEdit::Rename(path) => named_child(parent_path(path), name).map(|to| FileChange::Rename { from: path.clone(), to }),
        };
        match change {
            Ok(change) => self.apply_file_change(change, Some(edit), cx),
            Err(error) => self.bench.file_error = Some(error),
        }
    }

    pub(super) fn delete_tree_item(&mut self, path: String, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.bench.file_busy {
            return;
        }
        let dir = Directory::from_view(self);
        let answer = window.prompt(gpui::PromptLevel::Warning, &format!("Move to Trash “{}”?", file_name(&path)),
            Some(&path), &["Cancel", "Move to Trash"], cx);
        cx.spawn(async move |this, cx| {
            if answer.await.ok() == Some(1) {
                let _ = this.update(cx, |this, cx| {
                    if Directory::from_view(this) == dir {
                        this.apply_file_change(FileChange::Delete(path), None, cx);
                    }
                });
            }
        }).detach();
    }

    pub(super) fn apply_file_change(&mut self, change: FileChange, edit: Option<FileNameEdit>, cx: &mut Context<Self>) {
        if self.bench.file_busy {
            return;
        }
        let old_path = match &change {
            FileChange::Rename { from, .. } | FileChange::Delete(from) => Some(from.as_str()),
            _ => None,
        };
        let affects_editor = matches!(self.bench.doc, Some(Doc::File))
            && old_path.is_some_and(|from| self.bench.file.viewing.as_ref().is_some_and(|v| path_within(&v.path, from)));
        if old_path.is_some_and(|path| !self.save_tabs_before_change(Some(path))) {
            if edit.is_some() {
                self.bench.file_error = Some("Save the open file before renaming it.".into());
            } else {
                self.set_notice("Save the open file before moving it.");
            }
            cx.notify();
            return;
        }
        let was_editing = self.bench.editing_code && affects_editor;
        if affects_editor {
            self.bench.blur();
        }
        self.bench.file_busy = true;
        if old_path.is_some() {
            self.bench.file_epoch += 1;
        }
        self.bench.file_error = None;
        self.bench.file_request += 1;
        let dir = Directory::from_view(self);
        cx.spawn(async move |this, cx| {
            let source = dir.clone();
            let (change, result) = cx.background_executor().spawn(async move {
                let result = dir.change_file(&change);
                (change, result)
            }).await;
            let _ = this.update(cx, |this, cx| {
                if Directory::from_view(this) != source {
                    return;
                }
                this.bench.file_busy = false;
                if was_editing && matches!(this.bench.doc, Some(Doc::File)) {
                    this.bench.editing_code = true;
                }
                let prompt_open = matches!(this.palette.as_ref().map(|p| &p.mode),
                    Some(crate::panels::PaletteMode::FileName(current)) if Some(current) == edit.as_ref());
                match result {
                    Ok(()) => {
                        if prompt_open {
                            this.palette = None;
                        }
                        this.finish_file_change(change, cx);
                    }
                    Err(error) if prompt_open => this.bench.file_error = Some(error),
                    Err(error) => this.set_notice(error),
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn finish_file_change(&mut self, change: FileChange, cx: &mut Context<Self>) {
        match change {
            FileChange::Create { path, directory } => {
                let mut parent = if directory { &path[..] } else { parent_path(&path) };
                while !parent.is_empty() {
                    self.bench.dirs_open.insert(parent.to_string());
                    parent = parent_path(parent);
                }
                if !directory {
                    self.view_file(&path, cx);
                }
            }
            FileChange::Rename { from, to } => {
                let remap = |path: &str| format!("{to}{}", &path[from.len()..]);
                self.bench.dirs_open = self.bench.dirs_open.drain().map(|path| {
                    if path_within(&path, &from) { remap(&path) } else { path }
                }).collect();
                let mut parent = parent_path(&to);
                while !parent.is_empty() {
                    self.bench.dirs_open.insert(parent.to_string());
                    parent = parent_path(parent);
                }
                for file in self.bench.files_mut() {
                    if let Some(v) = file.viewing.as_mut().filter(|v| path_within(&v.path, &from)) {
                        v.path = remap(&v.path);
                        v.lang = lang_for(&v.path);
                    }
                }
            }
            FileChange::Delete(path) => {
                self.bench.dirs_open.retain(|open| !path_within(open, &path));
                self.bench.file_tabs.retain(|_, file| !file.path().is_some_and(|file| path_within(file, &path)));
                if self.bench.file.path().is_some_and(|file| path_within(file, &path)) {
                    self.remove_file_tab(self.bench.file.id);
                }
            }
        }
        self.refresh_file_tree(cx);
    }

    pub(super) fn move_tree_item(&mut self, from: &str, folder: &str, cx: &mut Context<Self>) {
        if path_within(folder, from) { self.set_notice("Cannot move a folder into itself."); cx.notify(); return; }
        match named_child(folder, file_name(from)) {
            Ok(to) if to == from => {},
            Ok(to) => self.apply_file_change(FileChange::Rename { from: from.into(), to }, None, cx),
            Err(error) => { self.set_notice(error); cx.notify(); }
        }
    }

    pub(super) fn import_dropped_paths(&mut self, paths: &[PathBuf], folder: String, cx: &mut Context<Self>) {
        if self.bench.file_busy { self.set_notice("Please wait for the current file operation."); cx.notify(); return; }
        self.bench.file_busy = true;
        let dir = Directory::from_view(self);
        let paths = paths.to_vec();
        cx.spawn(async move |this, cx| {
            let source = dir.clone();
            let (count, errors) = cx.background_executor().spawn(async move {
                let mut count = 0;
                let mut errors = Vec::new();
                for path in paths {
                    match import_local(&dir, &path, &folder) {
                        Ok(()) => count += 1,
                        Err(error) => errors.push(format!("{}: {error}", path.display())),
                    }
                }
                (count, errors)
            }).await;
            let _ = this.update(cx, |this, cx| {
                if Directory::from_view(this) != source { return; }
                this.bench.file_busy = false;
                if errors.is_empty() { this.set_notice(format!("Imported {count} item(s).")); }
                else { this.set_notice(errors.join("; ")); }
                this.refresh_file_tree(cx);
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn set_notice(&mut self, text: impl Into<String>) {
        self.bench.notice = Some((text.into(), Instant::now()));
    }

    /// Called every frame: follows the open file on disk and clears old
    /// notices.
    pub fn tick_workbench(&mut self, cx: &mut Context<Self>) {
        self.tick_file_tabs(cx);
        if self.bench.notice.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(5)) {
            self.bench.notice = None;
            cx.notify();
        }
        // Files showing with no list (the folder changed under it, or a
        // conversation reopened at launch): read it.
        if self.bench.open && self.bench.tree.is_none() && !self.bench.tree_requested {
            self.load_tree(cx);
            cx.notify();
        }
        if self.next_file_tree_check().is_some_and(|due| due <= Instant::now()) {
            self.read_file_tree(self.bench.tree_dirs.clone(), cx);
        }
        // Pick up edits made on disk (by the agent, say) while there are none here.
        let due = self.bench.last_disk_check.is_none_or(|t| t.elapsed() > Duration::from_millis(1500));
        if let (true, true, Some(v)) = (due, self.window_active, &self.bench.file.viewing) {
            self.bench.last_disk_check = Some(Instant::now());
            let path = self.workspace.join(&v.path);
            let now = mtime(&path);
            if now != self.bench.file.mtime && v.note.is_none() && !self.bench.file.dirty() {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    let mut at = self.bench.file.code.cursor().min(text.len());
                    while !text.is_char_boundary(at) {
                        at -= 1;
                    }
                    self.bench.file.code.set_text(&text);
                    self.bench.file.code.move_to(at);
                    self.bench.file.saved = text;
                    self.bench.file.save_conflict = false;
                    self.bench.file.mtime = now;
                    cx.notify();
                }
            }
        }
    }

    /// How soon `tick_workbench` has something to do (an auto-save, a
    /// notice to clear), so the tick can sleep until then.
    pub fn workbench_next_poll(&self) -> Duration {
        let mut next = Duration::MAX;
        let mut at = |due: Option<Instant>| {
            if let Some(due) = due {
                next = next.min(due.saturating_duration_since(Instant::now()));
            }
        };
        for file in self.bench.files() {
            at(file.save_due);
        }
        at(self.bench.notice.as_ref().map(|(_, t)| *t + Duration::from_secs(5)));
        if self.window_active && self.bench.file.viewing.is_some() {
            at(Some(self.bench.last_disk_check.map_or_else(Instant::now, |t| t + Duration::from_millis(1500))));
        }
        at(self.next_file_tree_check());
        next
    }

    /// Close the diff or active file.
    pub fn close_doc(&mut self) {
        if let Some(t) = self.active_tool_tab() {
            self.close_tool(t);
            return;
        }
        if self.bench.file_busy {
            return;
        }
        if matches!(self.bench.doc, Some(Doc::File)) {
            self.close_file_tab(self.bench.file.id);
            return;
        }
        self.bench.file_request += 1;
        self.bench.doc = None;
        self.bench.blur();
        self.bench.find_open = false;
        let id = self.bench.files().next().map(|file| file.id);
        if self.bench.file.viewing.is_some() {
            self.focus_file_tab(self.bench.file.id);
        } else if let Some(id) = id {
            self.focus_file_tab(id);
        }
    }
}
