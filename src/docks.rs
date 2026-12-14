//! Where the workspace's tools sit: Changes & Files, the terminal and Reels
//! each live in the left, right or bottom dock, or in a main tab.
//!
//! The terminal starts at the bottom, Reels on the right. A dock
//! shows one tool at a time: opening a tool closes whatever else was in its
//! dock. Dragging a tool by the grip in its header onto another dock moves
//! it there, and that dock is where it opens from then on (saved in
//! ~/.gx/docks).

use std::collections::HashMap;

use gpui::{div, prelude::*, AnyElement, Context, CursorStyle, MouseButton, SharedString, Window};
use serde_json::Value;

use crate::{
    theme::{px, rgb, rgba},
    app_state::{load_state, save_state},
    chat::Gx,
    workbench::Doc,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    /// Changes and Files.
    Workbench,
    Terminal,
    Reels,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Workbench, Tool::Terminal, Tool::Reels];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Tool::Workbench => "workbench",
            Tool::Terminal => "terminal",
            Tool::Reels => "reels",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Tool::Workbench => "Changes & Files",
            Tool::Terminal => "Terminal",
            Tool::Reels => "Reels",
        }
    }

    pub(crate) fn can_tab(self) -> bool {
        self != Tool::Workbench
    }

    fn default_side(self) -> Side {
        match self {
            Tool::Terminal => Side::Bottom,
            Tool::Reels => Side::Right,
            _ => Side::Left,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 3] = [Side::Left, Side::Right, Side::Bottom];

    fn id(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Bottom => "bottom",
        }
    }

    fn from_id(s: &str) -> Option<Side> {
        Side::ALL.into_iter().find(|x| x.id() == s)
    }
}

#[derive(Default)]
pub struct Docks {
    place: HashMap<Tool, Side>,
    /// Tools in the main tab strip, in the order they were added. Their dock
    /// positions stay available if they are dragged back out.
    pub tabbed: Vec<Tool>,
    /// Widths of the left and right docks and height of the bottom one, in
    /// points; None is the default size.
    pub left_w: Option<f32>,
    pub right_w: Option<f32>,
    pub bottom_h: Option<f32>,
    /// The dock edge being dragged.
    pub resizing: Option<Side>,
}

impl Docks {
    pub fn load() -> Docks {
        let saved: Value = load_state("docks").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        let mut docks = Self::from_saved(&saved);
        let num = |k: &str| load_state(k).and_then(|w| w.parse().ok());
        docks.left_w = num("panel_width");
        docks.right_w = num("panel_width_right");
        docks.bottom_h = num("bottom_height");
        docks
    }

    fn from_saved(saved: &Value) -> Docks {
        let mut place = HashMap::new();
        for t in Tool::ALL {
            if let Some(side) = saved[t.id()].as_str().and_then(Side::from_id) {
                place.insert(t, side);
            }
        }
        let tabbed = saved["tabs"].as_array().map(|ids| {
            let mut tabs = Vec::new();
            for id in ids {
                if let Some(t) = Tool::ALL.into_iter().find(|t| t.can_tab() && Some(t.id()) == id.as_str()) {
                    if !tabs.contains(&t) { tabs.push(t); }
                }
            }
            tabs
        }).unwrap_or_default();
        Docks { place, tabbed, ..Default::default() }
    }

    pub fn side(&self, t: Tool) -> Side {
        self.place.get(&t).copied().unwrap_or(t.default_side())
    }

    fn occupies(&self, t: Tool, side: Side) -> bool {
        !self.tabbed.contains(&t) && self.side(t) == side
    }

    pub fn save_sizes(&self) {
        let put = |k: &str, v: Option<f32>| save_state(k, &v.map(|w| w.round().to_string()).unwrap_or_default());
        put("panel_width", self.left_w);
        put("panel_width_right", self.right_w);
        put("bottom_height", self.bottom_h);
    }
}

impl Gx {
    pub(crate) fn active_tool_tab(&self) -> Option<Tool> {
        match self.bench.doc {
            Some(Doc::Tool(t)) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn tool_visible(&self, t: Tool) -> bool {
        self.tool_open(t) && (!self.docks.tabbed.contains(&t) || self.active_tool_tab() == Some(t))
    }

    pub(crate) fn dismiss_tool_tab(&mut self, t: Tool) {
        if self.active_tool_tab() == Some(t) {
            // Closing a tool must always leave a usable main tab, even while
            // a background file operation is finishing.
            self.bench.doc = None;
            self.show_conversation_with_tabs();
        }
    }

    pub fn tool_open(&self, t: Tool) -> bool {
        match t {
            Tool::Workbench => self.bench.open,
            Tool::Terminal => self.term.open,
            Tool::Reels => self.reels.open,
        }
    }

    pub fn close_tool(&mut self, t: Tool) {
        self.dismiss_tool_tab(t);
        match t {
            Tool::Workbench => self.close_workbench(),
            Tool::Terminal => {
                self.term.open = false;
                self.term.focused = false;
            }
            Tool::Reels => self.close_reels(),
        }
    }

    /// Before opening `t`: close whatever else is open in its dock.
    pub fn make_room(&mut self, t: Tool) {
        if self.docks.tabbed.contains(&t) {
            self.activate_tool_tab(t);
            return;
        }
        let side = self.docks.side(t);
        for other in Tool::ALL {
            if other != t && self.docks.occupies(other, side) && self.tool_open(other) {
                self.close_tool(other);
            }
        }
    }

    /// The tool showing in a dock.
    pub fn tool_at(&self, side: Side) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| self.tool_open(*t) && self.docks.occupies(*t, side))
    }

    pub(crate) fn render_tool_tab(&mut self, t: Tool, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let top = if self.chat_only && self.under_bar { 76. } else { 38. };
        // A terminal pane's one header line shares the row with the pane's
        // own controls instead of sitting under an empty band for them.
        let terminal_pane = t == Tool::Terminal && self.pane_kind == crate::chat::PaneKind::Terminal;
        let top = if terminal_pane {
            crate::chat::terminal_controls_top(self.under_bar) + 12. - crate::terminal::PANE_HEADER_H / 2.
        } else { top };
        let body = self.render_tool(t, Side::Bottom, w, (h - top).max(1.), window, cx);
        div().size_full().flex().flex_col().pt(px(top)).bg(rgb(if terminal_pane { 0xfcfcfd } else { 0xffffff }))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .into_any_element()
    }

    /// The draggable edge of a dock, on its chat side.
    pub fn render_dock_edge(&self, side: Side, cx: &mut Context<Self>) -> AnyElement {
        let on = self.docks.resizing == Some(side);
        let base = div().id(SharedString::from(format!("dock-edge-{}", side.id()))).absolute().hover(|s| s.bg(rgba(0x4a6cf722)));
        let base = match side {
            Side::Left => base.top_0().bottom_0().right(px(-3.)).w(px(6.)).cursor(CursorStyle::ResizeLeftRight),
            Side::Right => base.top_0().bottom_0().left(px(-3.)).w(px(6.)).cursor(CursorStyle::ResizeLeftRight),
            Side::Bottom => base.left_0().right_0().top(px(-3.)).h(px(6.)).cursor(CursorStyle::ResizeUpDown),
        };
        base.when(on, |d| d.bg(rgba(0x4a6cf744)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.docks.resizing = Some(side);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                // Double-click puts the dock back to its default size.
                if ev.click_count() >= 2 {
                    match side {
                        Side::Left => this.docks.left_w = None,
                        Side::Right => this.docks.right_w = None,
                        Side::Bottom => this.docks.bottom_h = None,
                    }
                    this.docks.save_sizes();
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// The tool in a dock, `w` by `h` points. Side docks leave room for the top bar.
    pub fn render_tool(&mut self, t: Tool, side: Side, w: f32, h: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let inset = side != Side::Bottom;
        match t {
            Tool::Workbench => self.render_workbench(w, inset, cx),
            Tool::Terminal => {
                let body = self.render_terminal(w * self.zoom, Some(if inset { h - 38. } else { h }), window, cx);
                div().size_full().bg(rgb(0xfcfcfd)).when(inset, |d| d.pt(px(38.))).child(body).into_any_element()
            }
            Tool::Reels => self.render_reels_panel(w, inset, window, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saved_tabs_ignore_unknown_tools_duplicates_and_the_file_tree() {
        let docks = Docks::from_saved(&json!({"tabs": ["reels", "workbench", "browser", "reels", null, "terminal"]}));
        assert_eq!(docks.tabbed, [Tool::Reels, Tool::Terminal]);
        assert!(docks.occupies(Tool::Workbench, Side::Left));
        assert!(Docks::from_saved(&Value::Null).tabbed.is_empty());
    }
}
