//! Drawing the workspace switcher: open workspaces and folders.

use super::*;

impl Shell {
    pub(super) fn render_switcher(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let active_path = self.view(self.focused).map(|view| &view.path);
        let mut folders = self.projects.clone();
        if let Some(index) = folders.iter().position(|path| Some(path) == active_path) {
            folders[..=index].rotate_right(1);
        }
        let max_list_height = (window.viewport_size().height - px(132.)).max(px(60.)).min(px(400.));
        let mut list = div().id("switcher-list").flex().flex_col().gap_0p5().min_h_0()
            .max_h(max_list_height).overflow_y_scroll();

        // The open workspaces.
        let views: Vec<_> = self.views.iter().collect();
        let active_saved = active_path.is_some_and(|path| folders.contains(path));
        if !views.is_empty() && (views.len() > 1 || !active_saved) {
            list = list.child(switcher_label("Open workspaces"));
            for v in views {
                let g = v.gx.read(cx);
                let id = v.id;
                let busy = g.busy();
                let title = g
                    .conv.title
                    .clone()
                    .or_else(|| g.conv.turns.first().map(|t| t.prompt.clone()).filter(|p| !p.trim().is_empty()))
                    .unwrap_or_else(|| "New conversation".into());
                let named = g.conv.session_id.is_some();
                let group: SharedString = format!("ws-{id}").into();
                list = list.child(
                    menu_row(ElementId::NamedInteger("workspace".into(), id), id == self.focused)
                        .group(group.clone())
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .child(div().w(px(10.)).flex().justify_center().child(div().size(px(7.)).rounded_full().when(busy, |d| d.bg(rgb(ACCENT))).when(!busy, |d| d.border_1().border_color(rgb(MUTED)))))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().flex_1().min_w_0().text_color(rgb(INK)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
                                .child(div().flex_none().max_w(px(106.)).text_size(px(11.)).text_color(rgb(MUTED)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(folder_name(&v.path))),
                        )
                        .when(named, |row| row.child(
                            div()
                                .id(ElementId::NamedInteger("workspace-rename".into(), id))
                                .flex_none()
                                .h(px(20.))
                                .flex()
                                .items_center()
                                .rounded_md()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED))
                                .invisible()
                                .w(px(0.))
                                .overflow_hidden()
                                .group_hover(group.clone(), |s| s.visible().w_auto().px_1p5())
                                .hover(|s| s.bg(rgb(HOVER_BG)).text_color(rgb(INK)))
                                .child("Rename")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.rename_workspace(id, window, cx);
                                })),
                        ))
                        .when(self.views.len() > 1, |row| row.child(
                            div()
                                .id(ElementId::NamedInteger("workspace-close".into(), id))
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .text_size(px(11.))
                                .text_color(rgb(FAINT))
                                .opacity(0.)
                                .group_hover(group, |s| s.opacity(1.))
                                .hover(|s| s.bg(rgb(HOVER_BG)).text_color(rgb(INK)))
                                .child("✕")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_workspace(id, window, cx);
                                })),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| this.show(id, window, cx))),
                );
            }
            list = list.child(div().mx_2().my_1p5().h(px(1.)).bg(rgba(0x0000000d)));
        }

        list = list.child(switcher_label("Folders"));
        if folders.is_empty() {
            list = list.child(div().px_2().py_2().text_size(px(12.)).text_color(rgb(MUTED)).child("No saved folders"));
        }
        for (index, path) in folders.iter().enumerate() {
            list = list.child(self.render_folder_row(index, path, active_path == Some(path), cx));
        }

        let status = self.error.clone().map(|e| (e, DANGER));
        let footer = div()
            .flex()
            .flex_col()
            .mt_1()
            .pt_1p5()
            .border_t_1()
            .border_color(rgba(0x0000000d))
            .children(status.map(|(text, color)| {
                div().px_2().pb_1p5().text_size(px(11.5)).line_height(gpui::relative(1.4)).text_color(rgb(color)).child(text)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1())
                    .child(
                        footer_button("new-blank-workspace".into(), false)
                            .child("No folder")
                            .on_click(cx.listener(|this, _, window, cx| this.new_blank_workspace(this.focused, window, cx))),
                    )
                    .child(footer_button("open-project".into(), true).child("Open folder…").on_click(cx.listener(move |this, _, window, cx| {
                        this.close_switcher(window, cx);
                        this.choose_project(window, cx);
                    }))),
            );

        let panel = div()
            .id("switcher")
            .w(px(376.))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .p_1p5()
            .rounded_xl()
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgba(0x00000020))
            .shadow_lg()
            .text_size(px(12.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(list)
            .child(footer);

        let menu_left = self.switcher_anchor.map(|bounds| {
            let width = window.viewport_size().width;
            bounds.origin.x.max(gpx(8.)).min((width - px(376.) - gpx(8.)).max(gpx(8.)))
        });
        let menu_top = self.switcher_anchor.map(|bounds| bounds.origin.y + bounds.size.height + gpx(4.));
        div()
            .id("switcher-scrim")
            .absolute()
            .inset_0()
            .flex()
            .when(menu_left.is_none(), |d| d.justify_center())
            .items_start()
            .when(menu_top.is_none(), |d| d.pt(px(40.)))
            .px_2()
            .pb_2()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    if this.folder_actions.take().is_some() {
                        cx.notify();
                    } else {
                        this.close_switcher(window, cx);
                    }
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_switcher(window, cx)),
            )
            .child(div().when_some(menu_left, |d, left| d.absolute().left(left))
                .when_some(menu_top, |d, top| d.top(top))
                .max_w_full().max_h_full().child(panel))
            .into_any_element()
    }

    pub(super) fn render_folder_row(&self, index: usize, path: &Path, current: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let expanded = self.folder_actions.as_deref() == Some(path);
        let folder = path.to_path_buf();
        let actions_path = folder.clone();
        let icon = crate::ui::line_icon("icons/files.svg", if current { INK } else { MUTED });
        let group: SharedString = format!("folder-{index}").into();
        let row = menu_row(ElementId::NamedInteger("folder".into(), index as u64), current)
            .group(group.clone())
            .flex()
            .items_center()
            .gap_2()
            .child(icon)
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis()
                .text_color(rgb(INK)).child(folder_name(path)))
            .child(
                small_button(ElementId::NamedInteger("folder-actions".into(), index as u64), "⋯", MUTED)
                    .flex_none()
                    .text_size(px(16.))
                    .line_height(px(16.))
                    .when(expanded, |button| button.bg(rgb(HOVER_BG)).text_color(rgb(INK)))
                    .when(!expanded, |button| button.opacity(0.).group_hover(group, |s| s.opacity(1.)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.folder_actions = (!expanded).then(|| actions_path.clone());
                        cx.notify();
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.activate_path(folder.clone(), window, cx)));
        let mut entry = div().flex().flex_col().child(row);
        if expanded {
            let chat_path = path.to_path_buf();
            let remove_path = chat_path.clone();
            entry = entry.child(
                div().flex().items_center().gap_1().px_2().pb_1().flex_wrap()
                    .child(small_button("folder-new-chat".into(), "New chat", BODY).on_click(cx.listener(
                        move |this, _, window, cx| this.new_workspace(chat_path.clone(), window, cx),
                    )))
                    .child(small_button("folder-forget".into(), "Remove from list", MUTED)
                        .on_click(cx.listener(move |this, _, _, cx| this.forget_folder(&remove_path, cx)))),
            );
        }
        entry
    }
}
