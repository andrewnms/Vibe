//! The Reels panel: Instagram Reels or TikTok in a dock, scrolled one video
//! at a time (see `reels.js`). The page is the OS's own web view (macOS
//! only for now), placed as a native view over the area the panel reserves,
//! with the default persistent data store so a sign-in made in it lasts.

#[cfg(target_os = "macos")]
mod webkit;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{canvas, div, prelude::*, AnyElement, Bounds, Context, ElementId, KeyDownEvent, Pixels, SharedString, Window};
use wry::{dpi, Rect, WebView};

use crate::{
    chat::Gx,
    docks::Tool,
    theme::{px, rgb},
    ui::{ACCENT, BODY, HOVER_BG, INK, MUTED},
};

const SITES: [(&str, &str); 2] = [("Instagram", "https://www.instagram.com/reels/"), ("TikTok", "https://www.tiktok.com/")];

/// gpui's bounds (window points, top left) as wry's.
fn rect_of(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        position: dpi::LogicalPosition::new(f64::from(bounds.origin.x), f64::from(bounds.origin.y)).into(),
        size: dpi::LogicalSize::new(f64::from(bounds.size.width).max(1.), f64::from(bounds.size.height).max(1.)).into(),
    }
}

fn css_color(c: gpui::Rgba) -> String {
    let b = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("rgb({} {} {} / {:.3})", b(c.r), b(c.g), b(c.b), c.a)
}

/// Pass only Vibe's colors to the Reels presentation script.
fn theme_script() -> String {
    let theme = serde_json::json!({
        "background": css_color(rgb(0xffffff)),
        "text": css_color(rgb(INK)),
        "dark": crate::theme::is_dark(),
    });
    format!("window.__vibeReelsTheme={theme};window.dispatchEvent(new Event('vibe-reels-theme')); ")
}

#[derive(Default)]
pub struct Reels {
    pub open: bool,
    /// Keys go to the page.
    pub focused: bool,
    /// Which of `SITES` is showing.
    site: usize,
    web: Option<WebView>,
    placed: Option<Bounds<Pixels>>,
    visible: bool,
    error: Option<String>,
    /// The theme script the page last ran.
    theme: Option<String>,
    /// The page took keyboard focus; set from the page, read by gx.
    clicked: Rc<Cell<bool>>,
    /// Last development override (`GX_REELS_SCRIPT`) applied to the page.
    dev_script: Option<String>,
    dev_script_checked: Option<Instant>,
}

impl Reels {
    /// Build the page's view the first time the panel shows (the view needs the window).
    fn ensure(&mut self, window: &Window) {
        if self.error.is_some() || self.web.is_some() {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let clicked = self.clicked.clone();
            match wry::WebViewBuilder::new()
                .with_url(SITES[self.site].1)
                .with_bounds(Rect { position: dpi::LogicalPosition::new(0, 0).into(), size: dpi::LogicalSize::new(1, 1).into() })
                .with_accept_first_mouse(true)
                .with_focused(false)
                .with_initialization_script(theme_script())
                .with_initialization_script(include_str!("reels.js"))
                .with_initialization_script("addEventListener('mousedown',()=>window.ipc.postMessage('focus'),true);addEventListener('focusin',()=>window.ipc.postMessage('focus'),true);")
                .with_ipc_handler(move |req| { if req.body() == "focus" { clicked.set(true); } })
                .build_as_child(window)
            {
                Ok(w) => {
                    webkit::enable_dialogs(&webkit::view_of(&w));
                    self.web = Some(w);
                    self.visible = true;
                    self.placed = None;
                }
                Err(e) => self.error = Some(format!("Couldn't open Reels: {e}")),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window;
            self.error = Some("Reels currently supports macOS only.".into());
        }
    }

    /// Give the page gx's current look, when it changed.
    fn apply_theme(&mut self) {
        let Some(w) = &self.web else { return };
        let script = theme_script();
        if self.theme.as_deref() != Some(&script) {
            #[cfg(target_os = "macos")]
            webkit::set_dark(&webkit::view_of(w), crate::theme::is_dark());
            let _ = w.evaluate_script(&script);
            self.theme = Some(script);
        }
    }

    fn stop(&mut self) {
        self.theme = None;
        self.dev_script = None;
        self.dev_script_checked = None;
        if let Some(w) = self.web.take() {
            let _ = w.set_visible(false);
        }
        self.visible = false;
        self.error = None;
    }

    /// Note a click in the page and, in development, reapply `GX_REELS_SCRIPT`.
    pub fn drain(&mut self) -> bool {
        // Opt-in local development only. Never loads a remote script.
        if self.dev_script_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.dev_script_checked = Some(Instant::now());
            if let (Some(w), Some(path)) = (&self.web, std::env::var_os("GX_REELS_SCRIPT")) {
                if let Ok(script) = std::fs::read_to_string(path) {
                    // A fresh document loses the installed script even when
                    // it's not changed, so reapply it after a reload.
                    let changed = self.dev_script.as_deref() != Some(&script);
                    let guarded = format!("if ({changed} || !window.__vibeReelsCleanup) {{\n{script}\n}}");
                    if w.evaluate_script(&guarded).is_ok() {
                        self.dev_script = Some(script);
                    }
                }
            }
        }
        // A click in the page gives it the keyboard.
        if self.clicked.replace(false) && !self.focused {
            self.focused = true;
            return true;
        }
        false
    }

    /// Put the view where the panel's page area is, and hide it while
    /// something gx draws needs to sit on top.
    fn place(&mut self, bounds: Bounds<Pixels>, show: bool) {
        let Some(w) = &self.web else { return };
        if self.placed != Some(bounds) {
            let _ = w.set_bounds(rect_of(bounds));
            self.placed = Some(bounds);
        }
        if self.visible != show {
            let _ = w.set_visible(show);
            self.visible = show;
        }
    }

    pub fn hide(&mut self) {
        if let (Some(w), true) = (&self.web, self.visible) {
            let _ = w.set_visible(false);
        }
        self.visible = false;
    }

    /// Where the page is, while it's on screen.
    pub fn page_bounds(&self) -> Option<Bounds<Pixels>> {
        self.placed.filter(|_| self.visible && self.web.is_some())
    }

    /// Give the keyboard back to gx.
    pub fn release_focus(&mut self) {
        self.focused = false;
        if let Some(w) = &self.web {
            let _ = w.focus_parent();
        }
    }
}

impl Gx {
    pub fn open_reels(&mut self) {
        self.reels.open = true;
        self.make_room(Tool::Reels);
    }

    pub fn close_reels(&mut self) {
        self.dismiss_tool_tab(Tool::Reels);
        self.reels.open = false;
        self.reels.focused = false;
        self.reels.stop();
    }

    pub fn reels_has_focus(&self) -> bool {
        self.palette.is_none() && !self.settings && self.tool_visible(Tool::Reels) && self.reels.focused && self.reels.web.is_some()
    }

    /// Something gx draws that would sit over the page: the native view
    /// would hide it, so the page steps aside while it shows.
    pub(crate) fn page_covered(&self, cx: &gpui::App) -> bool {
        self.covered
            || self.palette.is_some()
            || self.settings
            || self.shortcuts
            // A pinned history sits beside the panes, not over them.
            || (self.sidebar && !self.history_docked())
            // Only the panes the inbox reaches over.
            || (self.inbox_shown && f32::from(self.pane.origin.x) < crate::app_state::sidebar_width(crate::app_state::Sidebar::Inbox) * self.zoom)
            || self.model_menu
            || self.mode_menu
            || self.bench.view_switcher_open
            || self.confirm_delete.is_some()
            || cx.has_active_drag()
    }

    /// ⌘ editing keys reach gx before the page's view; hand them back.
    /// Everything else goes to the view directly.
    pub fn reels_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.reels_has_focus() {
            return;
        }
        let m = ev.keystroke.modifiers;
        if !cfg!(target_os = "macos") || !m.platform || m.alt || m.control {
            return;
        }
        let command = match (ev.keystroke.key.as_str(), m.shift) {
            ("c", false) => "copy",
            ("x", false) => "cut",
            ("v", false) => "paste",
            ("a", false) => "selectAll",
            ("z", false) => "undo",
            ("z", true) => "redo",
            _ => return,
        };
        #[cfg(target_os = "macos")]
        if let Some(w) = &self.reels.web {
            webkit::edit(&webkit::view_of(w), command);
        }
        let _ = command;
        cx.stop_propagation();
    }

    fn render_reels_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let in_toolbar = self.active_tool_tab() == Some(Tool::Reels) && self.pane_kind != crate::chat::PaneKind::Reels;
        let selector = in_toolbar.then(|| self.render_view_switcher(cx));
        let icon = |id: &'static str, path: &'static str| {
            div()
                .id(id)
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .hover(|s| s.bg(rgb(HOVER_BG)))
                .cursor_pointer()
                .child(gpui::svg().path(path).size(px(15.)).text_color(rgb(MUTED)))
        };
        let mut sites = div().flex_1().min_w_0().flex().items_center().gap_1();
        for (i, (label, _)) in SITES.into_iter().enumerate() {
            let on = self.reels.site == i;
            sites = sites.child(
                div().id(ElementId::NamedInteger("reels-site".into(), i as u64))
                    .px_2().py_1().rounded_md().text_size(px(11.))
                    .text_color(rgb(if on { INK } else { MUTED }))
                    .when(on, |d| d.bg(rgb(HOVER_BG)))
                    .hover(|d| d.bg(rgb(HOVER_BG))).cursor_pointer().child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.reels.site != i {
                            this.reels.site = i;
                            this.reels.stop();
                        }
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .h(px(if in_toolbar { 34. } else { 48. }))
            .min_w_0()
            .when(in_toolbar, |d| d.flex_shrink())
            .when(!in_toolbar, |d| d.flex_none())
            .px_3()
            .child(self.tool_grip(Tool::Reels))
            .children(selector)
            .child(sites)
            .child(icon("reels-reload", "icons/reload.svg").on_click(cx.listener(|this, _, _, cx| {
                match &this.reels.web {
                    Some(w) => { let _ = w.reload(); }
                    None => this.reels.stop(),
                }
                cx.notify();
            })))
            .child(icon("reels-close", "icons/close.svg").on_click(cx.listener(|this, _, _, cx| {
                this.close_reels();
                cx.notify();
            })))
            .into_any_element()
    }

    pub fn render_reels_panel(&mut self, width: f32, inset: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.reels.ensure(window);
        // The native webview is covered by Settings while the picker is
        // dragged. Update it once the drag ends instead of on every move.
        if self.picker.drag.is_none() {
            self.reels.apply_theme();
        }
        // A Reels pane has no top bar to carry the toolbar, so it shows it itself.
        let own_pane = self.pane_kind == crate::chat::PaneKind::Reels;
        let toolbar = (self.active_tool_tab() != Some(Tool::Reels) || own_pane).then(|| self.render_reels_toolbar(cx));
        // The page is a native view over this area; it steps aside for
        // gx's own menus and cards, and while the error note shows.
        let show = self.reels.error.is_none() && !self.page_covered(cx);
        let view = cx.entity();
        let surface = canvas(
            move |bounds, _, _| bounds,
            move |_, bounds, _, cx| {
                view.update(cx, |this, _| this.reels.place(bounds, show));
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let mut content = div()
            .id("reels-page")
            .relative()
            .flex_1()
            .min_h_0()
            .mx_3()
            .mb_3()
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .child(surface);
        if let Some(e) = &self.reels.error {
            content = content.child(
                div()
                    .absolute()
                    .top(px(20.))
                    .left(px(20.))
                    .right(px(20.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .text_size(px(12.5))
                    .text_color(rgb(BODY))
                    .child(div().whitespace_normal().child(SharedString::from(e.clone())))
                    .when(cfg!(target_os = "macos"), |d| d.child(
                        div()
                            .id("reels-restart")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .bg(rgb(ACCENT))
                            .text_color(rgb(0xffffff))
                            .cursor_pointer()
                            .child("Try again")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reels.stop();
                                cx.notify();
                            })),
                    )),
            );
        }
        div()
            .id("reels-panel")
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(0xffffff))
            .when(inset, |d| d.pt(px(38.)))
            .children(toolbar)
            .child(content)
            .into_any_element()
    }
}
