//! The workspace cards (⌘R, ⌃Tab, a pinch), the ⌘1…⌘9 / ⌘T / ⌘W
//! workspace keys, and trackpad swipes between workspaces.

use super::*;

impl Shell {
    /// Open the cards on the next (or previous) workspace, or move along
    /// when they're open.
    pub(super) fn cycle(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.switcher = false;
        self.inbox = None;
        match &mut self.cycler {
            Some((order, i)) => {
                let n = order.len().max(1);
                *i = if back { (*i + n - 1) % n } else { (*i + 1) % n };
            }
            None => {
                // What's on screen now (the cards aren't drawn yet).
                self.snap_panes(window, cx);
                self.card_filter = None;
                let order = self.card_order();
                let n = order.len();
                let i = if n < 2 { 0 } else if back { n - 1 } else { 1 };
                self.cycler = Some((order, i));
                window.focus(&self.focus);
            }
        }
        cx.notify();
    }

    /// The current workspace, then the rest by when they were last used.
    fn card_order(&self) -> Vec<u64> {
        let mut order: Vec<u64> = vec![self.focused];
        for id in self.recent.iter().chain(self.views.iter().map(|v| &v.id)) {
            if !order.contains(id) && self.view(*id).is_some() {
                order.push(*id);
            }
        }
        order
    }

    /// ⌘R: the cards with the last workspace used picked, or put them away.
    pub(super) fn toggle_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cycler.is_some() {
            self.cancel_cycler(window, cx);
        } else {
            self.cycle(false, window, cx);
        }
    }

    /// Show only the cards whose name has `filter` in it, the first picked.
    /// None is not filtering, where h, j, k and l move instead of typing.
    fn filter_cards(&mut self, filter: Option<String>, cx: &mut Context<Self>) {
        let q = filter.as_deref().unwrap_or_default().to_lowercase();
        let order = self
            .card_order()
            .into_iter()
            .filter(|id| {
                q.is_empty()
                    || self.view(*id).is_some_and(|v| {
                        let g = v.gx.read(cx);
                        format!("{} {}", card_title(g), g.place).to_lowercase().contains(&q)
                    })
            })
            .collect();
        self.cycler = Some((order, 0));
        self.card_filter = filter;
        cx.notify();
    }

    /// Up or down a row of the grid.
    fn card_row(&mut self, down: bool, window: &Window, cx: &mut Context<Self>) {
        let cols = cards_per_row(window);
        let Some((order, i)) = self.cycler.as_mut() else { return };
        *i = row_step(*i, order.len(), cols, down);
        cx.notify();
    }

    /// ⌘1…⌘9: the nth workspace, in the order they were opened.
    pub(super) fn jump_to(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.views.get(n).map(|v| v.id) else { return };
        self.cycler = None;
        self.show(id, window, cx);
    }

    /// ⌘T and the last card: another workspace in the current folder.
    pub(super) fn new_workspace_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cycler = None;
        let here = self.view(self.focused).map(|v| (v.path.clone(), v.machine.clone()));
        match here {
            Some((path, None)) if path.is_dir() && path != Path::new("/") => self.new_workspace(path, window, cx),
            Some((path, Some(host))) => {
                let id = self.open_view(path, Some(host), window, cx);
                self.show(id, window, cx);
            }
            _ => self.toggle_switcher(window, cx),
        }
    }

    /// ⌘W: close the workspace with the keyboard (the picked card while
    /// the cards are up). With only one left, close the window instead.
    pub(super) fn close_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.views.len() < 2 {
            window.remove_window();
            return;
        }
        match self.cycler.as_ref().map(|(order, i)| order.get(*i).copied()) {
            Some(Some(id)) => self.close_card(id, window, cx),
            Some(None) => {}
            None => self.close_workspace(self.focused, window, cx),
        }
    }

    /// Close a card's workspace and keep the cards up, picking its neighbour.
    fn close_card(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_workspace(id, window, cx);
        if let Some((order, i)) = self.cycler.as_mut() {
            order.retain(|x| *x != id);
            *i = (*i).min(order.len().saturating_sub(1));
        }
        window.focus(&self.focus);
    }

    /// The cards with the current workspace picked (a pinch, the button).
    pub(crate) fn open_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cycler.is_some() {
            return;
        }
        self.cycle(false, window, cx);
        if let Some((_, i)) = self.cycler.as_mut() {
            *i = 0;
        }
    }

    /// Every few frames: a pinch on this window, and fresh snapshots now and then.
    pub(super) fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pinch) = crate::snapshot::window_number(window).and_then(crate::snapshot::take_pinch) {
            match pinch {
                crate::snapshot::Pinch::In => self.open_cards(window, cx),
                crate::snapshot::Pinch::Out if self.cycler.is_some() => self.cancel_cycler(window, cx),
                crate::snapshot::Pinch::Out => {}
            }
        }
        if self.inbox.is_some() {
            cx.notify();
        }
        let due = self.last_snapshot.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(5));
        if due && window.is_window_active() {
            self.snap_panes(window, cx);
        }
    }

    /// The panes on screen and where, as drawn.
    pub(super) fn pane_rects(&self, window: &Window) -> Vec<(u64, Rect)> {
        let vp = window.viewport_size();
        let area = Rect { x: 0., y: 0., w: f32::from(vp.width), h: f32::from(vp.height) };
        let mut panes = Vec::new();
        if self.zoomed && self.layout.contains(self.focused) {
            panes.push((self.focused, area));
        } else {
            self.layout.layout(area, &mut Vec::new(), &mut panes, &mut Vec::new());
        }
        panes
    }

    /// The web pages on screen. They're native views over everything gx draws.
    pub(super) fn page_rects(&self, window: &Window, cx: &gpui::App) -> Vec<Rect> {
        let mut pages = Vec::new();
        for (id, _) in self.pane_rects(window) {
            let Some(v) = self.view(id) else { continue };
            let gx = v.gx.read(cx);
            pages.extend([gx.browser.page_bounds(), gx.ext_panels.page_bounds()].into_iter().flatten().map(|b| Rect {
                x: f32::from(b.origin.x),
                y: f32::from(b.origin.y),
                w: f32::from(b.size.width),
                h: f32::from(b.size.height),
            }));
        }
        pages
    }

    /// Photograph each pane on screen for its card (skipped while the
    /// switcher or cards cover them). Shrinking happens off the UI thread.
    pub(super) fn snap_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_drawn || self.switcher || self.cycler.is_some() || self.arrow.is_some() {
            return;
        }
        self.last_snapshot = Some(std::time::Instant::now());
        for (id, r) in self.pane_rects(window) {
            let Some((w, h, bgra)) = crate::snapshot::capture(window, (r.x, r.y, r.w, r.h)) else { continue };
            let max_w = (CARD_W * 2.) as u32;
            cx.spawn(async move |this, cx| {
                let thumb = cx.background_executor().spawn(async move { crate::snapshot::thumbnail(w, h, bgra, max_w) }).await;
                let Some(thumb) = thumb else { return };
                let _ = this.update(cx, |this, cx| {
                    let image = std::sync::Arc::new(gpui::RenderImage::new(vec![image::Frame::new(thumb)]));
                    if let Some(v) = this.views.iter_mut().find(|v| v.id == id) {
                        if let Some(old) = v.snapshot.replace(image) {
                            this.retired.push(old);
                        }
                    }
                    if this.cycler.is_some() {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Where a swipe that starts at `at` can go: the workspaces before and
    /// after that pane's, in the order they were opened (last used would
    /// only ever swap two), past any showing in other panes. None while
    /// something is open over it.
    pub(super) fn swipe_route(&self, at: gpui::Point<gpui::Pixels>, window: &Window, cx: &gpui::App) -> Option<crate::swipe::Route> {
        if self.overlay_drawn || self.dragging.is_some() || !crate::swipe::enabled() {
            return None;
        }
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let (from, _) = self.pane_rects(window).into_iter().find(|(_, r)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)?;
        if self.view(from)?.gx.read(cx).page_covered(cx) {
            return None;
        }
        let shown = self.shown_ids();
        let order: Vec<u64> = self.views.iter().map(|v| v.id).filter(|id| *id == from || !shown.contains(id)).collect();
        let i = order.iter().position(|id| *id == from)?;
        Some(crate::swipe::Route { from, left: i.checked_sub(1).map(|i| order[i]), right: order.get(i + 1).copied() })
    }

    /// Every scroll event: before the panes see it, and again after. True
    /// if it's part of a swipe, so nothing else should get it.
    pub(super) fn on_swipe(&mut self, ev: &gpui::ScrollWheelEvent, after: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        use crate::swipe::{self, Phase, Step};
        let Some(phase) = swipe::phase() else {
            swipe::clear_held();
            return false;
        };
        let moved = ev.delta.pixel_delta(gpx(20.));
        let (dx, dy) = (f32::from(moved.x), f32::from(moved.y));
        if after {
            if !self.swipe.undecided() {
                return false;
            }
            let mut tracker = std::mem::take(&mut self.swipe);
            let began = tracker.judge(dx, dy, swipe::held(), || self.swipe_route(ev.position, window, cx));
            if began {
                // This pane's last look, before the arrow is in the picture.
                self.arrow = None;
                self.snap_panes(window, cx);
            }
            self.swipe = tracker;
            self.place_arrow(window);
            return began;
        }
        swipe::clear_held();
        if phase == Phase::Began && self.swipe.swiping() {
            // The last swipe never heard its fingers lift.
            self.arrow = None;
        }
        match self.swipe.step(phase, dx) {
            Step::Pass => false,
            Step::Swallow => true,
            Step::Moved => {
                self.place_arrow(window);
                true
            }
            Step::Done(target) => {
                if let Some((route, side)) = target {
                    if let Some(to) = route.to(side).filter(|to| self.layout.contains(route.from) && self.view(*to).is_some()) {
                        self.focused = route.from;
                        self.show(to, window, cx);
                    }
                }
                self.fade_arrow(cx);
                true
            }
        }
    }

    /// Put the arrow where the swipe has got to.
    pub(super) fn place_arrow(&mut self, window: &Window) {
        let Some((from, side, progress)) = self.swipe.arrow() else {
            if self.swipe.swiping() {
                self.arrow = None;
            }
            return;
        };
        if self.arrow.as_ref().is_none_or(|a| a.side() != side) {
            let Some((_, r)) = self.pane_rects(window).into_iter().find(|(id, _)| *id == from) else { return };
            self.arrow = crate::swipe::Arrow::new(window, side, (r.x, r.y, r.w, r.h));
            self.arrow_fades += 1;
        }
        if let Some(arrow) = &self.arrow {
            arrow.set(progress);
        }
    }

    pub(super) fn fade_arrow(&mut self, cx: &mut Context<Self>) {
        let Some(arrow) = &self.arrow else { return };
        arrow.fade();
        self.arrow_fades += 1;
        let fade = self.arrow_fades;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(crate::swipe::FADE).await;
            let _ = this.update(cx, |this, _| {
                if this.arrow_fades == fade {
                    this.arrow = None;
                }
            });
        })
        .detach();
    }

    /// Watches scroll events for swipes. Drawn first, so it hears each one
    /// first on the way down and last on the way back up.
    pub(super) fn swipe_watcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shell = cx.entity();
        gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |ev: &gpui::ScrollWheelEvent, phase, window, cx| {
                    let after = phase == gpui::DispatchPhase::Bubble;
                    if shell.update(cx, |this, cx| this.on_swipe(ev, after, window, cx)) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Switch to the picked card.
    pub(super) fn commit_cycler(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.cycler.take().and_then(|(order, i)| order.get(i).copied()) {
            Some(id) => self.show(id, window, cx),
            None => self.cancel_cycler(window, cx),
        }
    }

    pub(super) fn cancel_cycler(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cycler = None;
        if let Some(v) = self.view(self.focused) {
            window.focus(&v.gx.read(cx).focus);
        }
        cx.notify();
    }

    pub(super) fn render_cycler(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((order, picked)) = self.cycler.clone() else { return div().into_any_element() };
        let width = f32::from(window.viewport_size().width);
        let closable = self.views.len() > 1;
        let mut row = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(10.))
            .max_w(px((width - 48.).max(CARD_W + 16.)))
            .max_h_full()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (i, id) in order.iter().enumerate() {
            let Some(v) = self.view(*id) else { continue };
            row = row.child(self.render_card(v, i, i == picked, closable, cx));
        }
        row = row.child(self.render_new_card(cx));
        div()
            .id("cycler-scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            // A frosted veil over the window, light or dark with the theme.
            .bg(rgba(0xffffffc4))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &crate::actions::NextWorkspace, window, cx| this.cycle(false, window, cx)))
            .on_action(cx.listener(|this, _: &crate::actions::PreviousWorkspace, window, cx| this.cycle(true, window, cx)))
            .on_action(cx.listener(|this, _: &crate::actions::CloseWorkspace, window, cx| this.close_current(window, cx)))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let ks = &ev.keystroke;
                let typing = this.card_filter.is_some();
                let plain = !(ks.modifiers.platform || ks.modifiers.control || ks.modifiers.alt || ks.modifiers.function);
                // h j k l move until a filter is being typed; ⇧ types them.
                let vim = plain && !typing && !ks.modifiers.shift;
                match ks.key.as_str() {
                    "escape" => this.cancel_cycler(window, cx),
                    "enter" => this.commit_cycler(window, cx),
                    "space" if !typing => this.commit_cycler(window, cx),
                    "right" => this.cycle(false, window, cx),
                    "left" => this.cycle(true, window, cx),
                    "down" => this.card_row(true, window, cx),
                    "up" => this.card_row(false, window, cx),
                    "l" if vim => this.cycle(false, window, cx),
                    "h" if vim => this.cycle(true, window, cx),
                    "j" if vim => this.card_row(true, window, cx),
                    "k" if vim => this.card_row(false, window, cx),
                    "tab" => this.cycle(ks.modifiers.shift, window, cx),
                    "backspace" if typing => {
                        let mut filter = this.card_filter.clone().unwrap_or_default();
                        let filter = filter.pop().map(|_| filter);
                        this.filter_cards(filter, cx);
                    }
                    // "/" starts an empty filter, so a name starting with h, j, k or l can be typed.
                    "/" if plain && !typing => this.filter_cards(Some(String::new()), cx),
                    _ if plain => {
                        if let Some(ch) = ks.key_char.as_deref().filter(|ch| !ch.chars().any(char::is_control)) {
                            let filter = this.card_filter.clone().unwrap_or_default() + ch;
                            this.filter_cards(Some(filter), cx);
                        }
                    }
                    _ => {}
                }
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.cancel_cycler(window, cx)))
            .when_some(self.card_filter.clone(), |d, filter| {
                let label = if filter.is_empty() {
                    "Type a name to filter".to_string()
                } else if order.is_empty() {
                    format!("No workspace matches “{filter}”")
                } else {
                    format!("“{filter}”")
                };
                d.child(
                    div().absolute().top(px(18.)).left_0().right_0().flex().justify_center()
                        .child(div().text_size(px(13.)).text_color(rgb(MUTED)).child(label)),
                )
            })
            .child(row)
            .into_any_element()
    }

    /// One workspace: a picture of it, its badge, and its name below.
    pub(super) fn render_card(&self, v: &View, index: usize, picked: bool, closable: bool, cx: &mut Context<Self>) -> AnyElement {
        let g = v.gx.read(cx);
        let id = v.id;
        let title = card_title(g);
        // Its ⌘1…⌘9 key: where it sits in the order the workspaces were opened.
        let key = self.views.iter().position(|x| x.id == id).filter(|n| *n < 9)
            .map(|n| crate::keymap::hint(&format!("Workspace{}", n + 1))).unwrap_or_default();
        let place = [g.place.clone(), key].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let group: SharedString = format!("card-{id}").into();
        let mut thumb = div()
            .relative()
            .w(px(CARD_W))
            .h(px(CARD_H))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgba(0x00000014))
            .shadow_md()
            .child(match &v.snapshot {
                // How it last looked; else a sketch of its conversation.
                Some(shot) => gpui::img(gpui::ImageSource::Render(shot.clone()))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
                    .into_any_element(),
                None => card_preview(g),
            });
        if g.busy() {
            thumb = thumb.child(div().absolute().top(px(7.)).right(px(7.)).size(px(7.)).rounded_full().bg(rgb(ACCENT)));
        }
        thumb = thumb.child(
            div()
                .absolute()
                .left(px(7.))
                .bottom(px(7.))
                .size(px(26.))
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0xffffff))
                .border_1()
                .border_color(rgba(0x0000001a))
                .shadow_sm()
                .text_size(px(10.5))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(INK))
                .child(monogram(&g.place, &g.workspace)),
        );
        if closable {
            thumb = thumb.child(
                div()
                    .id(ElementId::NamedInteger("card-close".into(), id))
                    .absolute()
                    .top(px(5.))
                    .left(px(5.))
                    .size(px(18.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0xffffff))
                    .border_1()
                    .border_color(rgba(0x0000001a))
                    .text_size(px(9.))
                    .text_color(rgb(MUTED))
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .hover(|s| s.text_color(rgb(INK)))
                    .child("✕")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_card(id, window, cx);
                    })),
            );
        }
        div()
            .id(ElementId::NamedInteger("card".into(), id))
            .group(group)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(CARD_W + 10.))
            .cursor_pointer()
            .child(
                div()
                    .p(px(4.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(picked, |d| d.bg(rgba(0x00000017)).border_color(rgba(0x00000024)))
                    .child(thumb),
            )
            .child(
                div()
                    .w_full()
                    .px_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(rgb(if picked { INK } else { MUTED }))
                            .when(picked, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(title),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(10.5))
                            .text_color(rgb(FAINT))
                            .child(place),
                    ),
            )
            // Pointing at a card picks it; only a real move does, so the
            // pointer resting where the cards appear doesn't.
            .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _, cx| {
                if let Some((_, i)) = this.cycler.as_mut() {
                    if *i != index {
                        *i = index;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some((_, i)) = this.cycler.as_mut() {
                    *i = index;
                }
                this.commit_cycler(window, cx);
            }))
            .into_any_element()
    }

    /// The last card: another workspace in the current folder.
    pub(super) fn render_new_card(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("card-new")
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .w(px(CARD_W + 10.))
            .cursor_pointer()
            .child(
                div().p(px(4.)).child(
                    div()
                        .w(px(CARD_W))
                        .h(px(CARD_H))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgba(0x00000014))
                        .bg(rgba(0xffffff99))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(22.))
                        .text_color(rgb(FAINT))
                        .hover(|s| s.bg(rgb(0xffffff)).text_color(rgb(MUTED)))
                        .child("+"),
                ),
            )
            .child(div().text_size(px(12.)).text_color(rgb(MUTED)).child("New workspace"))
            .child(div().text_size(px(10.5)).text_color(rgb(FAINT)).child(crate::keymap::hint("NewWorkspace")))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.new_workspace_here(window, cx)))
            .into_any_element()
    }
}

/// A card's name: its conversation's title, else its first prompt.
fn card_title(g: &Gx) -> String {
    let title = g
        .conv.title
        .clone()
        .or_else(|| g.conv.turns.first().map(|t| t.prompt.clone()).filter(|p| !p.trim().is_empty()))
        .unwrap_or_else(|| "New conversation".into());
    title.lines().next().unwrap_or_default().to_string()
}

/// Card `i` of `n`, `cols` to a row, moved a row up or down. Down into a
/// short last row lands on its last card; past the edges it stays put.
pub(super) fn row_step(i: usize, n: usize, cols: usize, down: bool) -> usize {
    let last = n.saturating_sub(1);
    match down {
        true if i / cols < last / cols => (i + cols).min(last),
        true => i,
        false => i.checked_sub(cols).unwrap_or(i),
    }
}

/// How many cards fit in a row of the grid, as `render_cycler` lays it out.
// ponytail: mirrors render_cycler's max width, padding and gaps; change them together.
fn cards_per_row(window: &Window) -> usize {
    let z = crate::theme::zoom();
    let width = f32::from(window.viewport_size().width);
    let row = ((width - 48.).max(CARD_W + 16.) * z).min(width - 48. * z);
    ((row + 10. * z) / ((CARD_W + 20.) * z)).floor().max(1.) as usize
}
