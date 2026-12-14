//! Drawing the panel: the file tree and the file menu.

use super::*;

impl Kkode {
    /// `inset`: leave room for the top bar (in the left and right docks).
    pub fn render_workbench(&self, width: f32, inset: bool, cx: &mut Context<Self>) -> AnyElement {
        let b = &self.bench;
        let header = div()
            .flex()
            .items_center()
            .gap_1()
            .h(px(44.))
            .px_2()
            .flex_none()
            .child(div().px_2().py_1().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(rgb(INK)).child("Files"))
            .child(div().flex_1())
            .child(
                icon_button("bench-file-actions", "+").on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                    this.open_file_menu(String::new(), true, event.position(), window);
                    cx.notify();
                })),
            )
            .when(!self.chat_only, |d| d.child(icon_button("bench-close", "✕").on_click(cx.listener(|this, _, _, cx| {
                this.close_workbench();
                cx.notify();
            }))));

        let body = self.render_files(cx);

        div()
            .id("workbench")
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(0xffffff))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.import_dropped_paths(paths.paths(), String::new(), cx);
                cx.stop_propagation();
            }))
            .on_drop(cx.listener(|this, item: &DraggedTreeItem, _, cx| {
                this.move_tree_item(&item.path, "", cx);
                cx.stop_propagation();
            }))
            .when(inset, |d| d.pt(px(38.)))
            .child(header)
            // Opening a file swings the new view in.
            .child(crate::ui::swing_x(
                div().flex_1().min_h_0().flex().flex_col().child(body),
                format!("bench-body-files-{}", b.file.viewing.as_ref().map(|v| v.path.as_str()).unwrap_or("")),
                14.,
            ))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                this.open_file_menu(String::new(), true, ev.position, window);
                cx.notify();
            }))
            .children(b.file_menu.as_ref().filter(|_| !self.settings && !self.shortcuts && self.palette.is_none())
                .map(|menu| self.render_file_menu(menu, cx)))
            .when(b.doc.is_none(), |pane| pane.children(b.notice.as_ref().map(|(notice, _)| {
                div().flex_none().px_3().py_2().text_size(px(11.)).text_color(rgb(MUTED)).child(notice.clone())
            })))
            .into_any_element()
    }

    pub(super) fn open_file_menu(&mut self, path: String, directory: bool, position: gpui::Point<gpui::Pixels>, window: &mut gpui::Window) {
        self.reels.release_focus();
        self.term.focused = false;
        self.chat_focus = 0;
        window.focus(&self.focus);
        self.bench.file_menu = Some(FileMenu { path, directory, position });
    }

    pub(super) fn file_menu_action(&mut self, action: FileMenuAction, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(menu) = self.bench.file_menu.take() else { return };
        let folder = if menu.directory { &menu.path } else { parent_path(&menu.path) };
        match action {
            FileMenuAction::NewFile => self.begin_file_name(FileNameEdit::NewFile(folder.into())),
            FileMenuAction::NewFolder => self.begin_file_name(FileNameEdit::NewFolder(folder.into())),
            FileMenuAction::Rename => self.begin_file_name(FileNameEdit::Rename(menu.path)),
            FileMenuAction::Delete => self.delete_tree_item(menu.path, window, cx),
            FileMenuAction::CopyPath => {
                let path = self.workspace.join(&menu.path).to_string_lossy().into_owned();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(path));
            }
            FileMenuAction::CopyRelativePath => cx.write_to_clipboard(gpui::ClipboardItem::new_string(menu.path)),
            FileMenuAction::Reveal => cx.reveal_path(&self.workspace.join(&menu.path)),
            FileMenuAction::Refresh => self.refresh_file_tree(cx),
        }
        cx.notify();
    }

    pub(super) fn render_file_menu(&self, menu: &FileMenu, cx: &mut Context<Self>) -> AnyElement {
        use FileMenuAction::*;
        let mut panel = crate::ui::menu_panel()
            .w(px(150.)).gap_0().p_1().rounded_lg().bg(rgb(0xffffff)).shadow_md().text_size(px(11.5))
            .id("file-context-menu").occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dismiss_file_menu();
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|_, _, _, cx| cx.stop_propagation()));
        let in_root = menu.path.is_empty();
        let reveal = if cfg!(target_os = "macos") { "Reveal in Finder" } else { "Reveal in File Manager" };
        for (action, label, _) in [
            (NewFile, "New File…", true),
            (NewFolder, "New Folder…", true),
            (CopyPath, "Copy Path", true),
            (CopyRelativePath, "Copy Relative Path", !in_root),
            (Reveal, reveal, true),
            (Refresh, "Refresh Files", in_root),
            (Rename, "Rename…", !in_root),
            (Delete, "Move to Trash…", !in_root),
        ].into_iter().filter(|(_, _, visible)| *visible) {
            if matches!(action, CopyPath | Rename) {
                panel = panel.child(div().my(px(3.)).mx_1().h(px(1.)).bg(rgba(0x0000000d)));
            }
            panel = panel.child(crate::ui::menu_row(label.into(), false)
                .px(px(7.)).py(px(2.5)).line_height(px(15.)).rounded_sm()
                .when(matches!(action, Delete), |row| row.text_color(rgb(crate::ui::DANGER)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.file_menu_action(action, window, cx))));
        }
        gpui::deferred(gpui::anchored().position(menu.position).snap_to_window().child(panel))
            .with_priority(2).into_any_element()
    }

    pub(super) fn render_files(&self, cx: &mut Context<Self>) -> AnyElement {
        let b = &self.bench;
        let Some(tree) = &b.tree else {
            return empty_state("Reading files…", None);
        };
        if tree.is_empty() {
            return empty_state("No files here yet.", None);
        }
        let rows = b.file_rows.clone();
        let list = gpui::uniform_list("file-tree", rows.len(), cx.processor(move |this: &mut Kkode, range: std::ops::Range<usize>, _, cx| {
            range.filter_map(|i| rows.get(i).map(|(node, depth)| this.render_file_tree_row(node, *depth, i, cx))).collect::<Vec<_>>()
        })).track_scroll(b.files_scroll.clone()).flex_1().min_h_0().px_1p5();
        div().flex_1().min_h_0().flex().flex_col().child(list).into_any_element()
    }

    fn render_file_tree_row(&self, node: &Node, depth: usize, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let b = &self.bench;
        let showing = match (&b.doc, &b.file.viewing) {
            (Some(Doc::File), Some(v)) => Some(v.path.as_str()),
            _ => None,
        };
        let path = node.path.clone();
        let menu_path = path.clone();
        let drag_path = path.clone();
        let drop_folder = if node.dir { path.clone() } else { parent_path(&path).to_string() };
        let external_folder = drop_folder.clone();
        let is_dir = node.dir;
        let open = is_dir && b.dirs_open.contains(&node.path);
        div()
                .id(ElementId::NamedInteger("tree".into(), i as u64))
                .w_full()
                .flex()
                .items_center()
                .gap_1p5()
                .h(px(26.))
                .pl(px(6. + depth as f32 * 12.))
                .pr_1p5()
                .rounded_md()
                .when(showing == Some(node.path.as_str())
                    || b.file_menu.as_ref().is_some_and(|menu| menu.path == node.path), |d| d.bg(rgb(0xf0f0f2)))
                .hover(|s| s.bg(rgb(HOVER_BG)))
                .drag_over::<DraggedTreeItem>(|s, _, _, _| s.bg(rgba(0x4a6cf726)))
                .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(rgba(0x4a6cf726)))
                .on_drag(DraggedTreeItem { path: drag_path }, |item, _, _, cx| cx.new(|_| item.clone()))
                .on_drop(cx.listener(move |this, item: &DraggedTreeItem, _, cx| {
                    this.move_tree_item(&item.path, &drop_folder, cx);
                    cx.stop_propagation();
                }))
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                    this.import_dropped_paths(paths.paths(), external_folder.clone(), cx);
                    cx.stop_propagation();
                }))
                .cursor_pointer()
                .map(|d| {
                    if is_dir {
                        d.child(chevron(open))
                    } else {
                        d.child(div().w(px(6.)).flex_none()).child(file_icons::icon(&node.name))
                    }
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.5))
                        .text_color(rgb(INK))
                        .child(node.name.clone()),
                )
                .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.open_file_menu(menu_path.clone(), is_dir, ev.position, window);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_dir {
                        if !this.bench.dirs_open.remove(&path) {
                            this.bench.dirs_open.insert(path.clone());
                        }
                    } else {
                        this.view_file(&path, cx);
                    }
                    if is_dir {
                        if let Some(tree) = &this.bench.tree {
                            this.bench.file_rows = Arc::new(visible_file_rows(tree, &this.bench.dirs_open));
                        }
                    }
                    cx.notify();
                }))
        .into_any_element()
    }
}
