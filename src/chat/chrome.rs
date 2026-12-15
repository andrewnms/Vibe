//! Drawing the window chrome: minimap, model picker and top bar.

use super::*;

/// Points pushed past the top or bottom of a turn that move to the turn
/// before or after it.
const PUSH: f32 = 100.;
/// A gap between scroll events this long starts the push again.
const PAUSE: Duration = Duration::from_millis(300);

/// Scrolling on past either end of a turn, toward the turn beside it. Only
/// fingers on the trackpad and mouse wheels push: never the glide after the
/// fingers lift. A gesture moves at most one turn, and only one that starts
/// after a pause with the page already resting at that end: scrolling there
/// from inside the page stops at the end.
#[derive(Default)]
pub(crate) struct Overscroll {
    /// Points past the end so far: up is positive.
    pushed: f32,
    last: Option<Instant>,
    /// This gesture has moved a turn, or its fingers lifted: nothing counts
    /// until the next one, or a pause.
    done: bool,
    /// The page's offset when this gesture started after a pause; None when
    /// it followed straight on from another.
    rest: Option<f32>,
}

impl Overscroll {
    /// One scroll event. `phase`: the trackpad's, None for a mouse wheel.
    /// `dy`: how far it scrolls, up positive. `y`: the page's offset after
    /// it, before gpui clamps it (0 at the top, `-max` at the bottom).
    /// Some(-1) for the turn before, Some(1) for the one after.
    pub(crate) fn feed(&mut self, phase: Option<swipe::Phase>, dy: f32, y: f32, max: f32, now: Instant) -> Option<isize> {
        use swipe::Phase;
        let paused = self.last.is_none_or(|t| now.duration_since(t) >= PAUSE);
        self.last = Some(now);
        if paused || phase == Some(Phase::Began) {
            self.pushed = 0.;
            self.done = false;
            self.rest = paused.then_some(y - dy);
        }
        if matches!(phase, Some(Phase::Ended | Phase::Cancelled | Phase::Momentum)) {
            self.done = true;
        }
        if self.done || dy == 0. {
            return None;
        }
        // Only the part of this event past the end: earlier events this frame
        // may have taken the offset past it already.
        let past = if dy > 0. { y.clamp(0., dy) } else { (y + max).clamp(dy, 0.) };
        // Within the page, or turned round: start again.
        if past == 0. || past.signum() != self.pushed.signum() {
            self.pushed = 0.;
        }
        // Scrolled to this end from inside the page: it stops there.
        if !self.rest.is_some_and(|r| if dy > 0. { r >= -1. } else { r <= 1. - max }) {
            return None;
        }
        self.pushed += past;
        if self.pushed.abs() < PUSH {
            return None;
        }
        self.done = true;
        Some(if self.pushed > 0. { -1 } else { 1 })
    }
}

impl Gx {
    // ---------- rendering: chrome ----------

    pub(crate) fn goto_turn(&mut self, i: usize) {
        self.active = i;
        self.follow = i + 1 == self.conv.turns.len();
        self.selection.clear();
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// The page's scroll wheel. Pushing on past the top of a turn goes to
    /// the one before, landing at its bottom; past the bottom, to the top of
    /// the one after. As clicking its dash on the rail would.
    pub(crate) fn on_page_scroll(&mut self, ev: &gpui::ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.follow = false;
        let n = self.conv.turns.len();
        // A menu over the page scrolls the page too.
        if n < 2 || self.conv.replaying || self.selection.dragging || self.editor.selecting || self.completion.is_some() || self.model_menu {
            return;
        }
        let dy = f32::from(ev.delta.pixel_delta(window.line_height()).y);
        // gpui's own listener on the page ran first: the offset includes this event.
        let (y, max) = (f32::from(self.scroll.offset().y), f32::from(self.scroll.max_offset().height));
        let Some(step) = self.overscroll.feed(swipe::phase(), dy, y, max, Instant::now()) else { return };
        let Some(to) = self.active.min(n - 1).checked_add_signed(step).filter(|&i| i < n) else { return };
        self.goto_turn(to);
        if step < 0 {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Left rail: one short dash per turn. On hover the dashes swell like a
    /// dock around the pointer, and a card previews that turn's prompt and
    /// the start of its reply.
    pub(crate) fn render_minimap(&self, cx: &mut Context<Self>) -> impl IntoElement {
        const ROW: f32 = 11.;
        let open = self.minimap_hovered || self.minimap_card_hovered;
        let hover = if open { self.minimap_hover } else { None };

        let mut bars = div().flex().flex_col().w(px(RAIL_W));
        for (i, _) in self.conv.turns.iter().enumerate() {
            let active = i == self.active;
            let (w, color) = match hover {
                Some(h) => match h.abs_diff(i) {
                    0 => (26., INK),
                    1 => (20., FAINT),
                    2 => (15., FAINT),
                    _ => (11., FAINT),
                },
                None => (11., if active { MUTED } else { FAINT }),
            };
            bars = bars.child(
                div()
                    .id(ElementId::NamedInteger("turn-dash".into(), i as u64))
                    .h(px(ROW))
                    .w_full()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.minimap_hover = Some(i);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.goto_turn(i);
                        cx.notify();
                    }))
                    .child(div().w(px(w)).h(px(2.)).rounded_full().bg(rgb(color))),
            );
        }

        let mut wrap = div().relative().child(
            div()
                .id("minimap")
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.minimap_hovered = *hovered;
                    cx.notify();
                }))
                .child(bars),
        );

        if let Some(i) = hover.filter(|i| *i < self.conv.turns.len()) {
            let turn = &self.conv.turns[i];
            let reply = turn
                .items
                .iter()
                .find_map(|it| if let Item::Text { text, .. } = it { Some(preview_text(text)) } else { None })
                .unwrap_or_default();
            let mut card = div()
                .w(px(300.))
                .flex()
                .flex_col()
                .gap_1p5()
                .px_3()
                .py(px(10.))
                .rounded_xl()
                .bg(rgba(0xffffffee))
                .border_1()
                .border_color(rgba(0x0000000d))
                .shadow_lg()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(INK))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(if turn.prompt.is_empty() { "(attachment)".to_string() } else { turn.prompt.clone() }),
                );
            if !reply.is_empty() {
                card = card.child(
                    div()
                        .text_size(px(12.))
                        .line_height(relative(1.45))
                        .text_color(rgb(MUTED))
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(reply),
                );
            } else if turn.running {
                card = card.child(div().text_size(px(12.)).text_color(rgb(FAINT)).child("Working…"));
            }
            // The transparent left padding bridges the rail and the card, so
            // the pointer can travel onto the card without it closing.
            let holder = div()
                .id("minimap-card")
                .absolute()
                .left(px(RAIL_W - 6.))
                .top(px(i as f32 * ROW - 12.))
                .pl(px(10.))
                .cursor_pointer()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.minimap_card_hovered = *hovered;
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.goto_turn(i);
                    cx.notify();
                }))
                .child(swing_x(card, "minimap-card-in".into(), -8.));
            wrap = wrap.child(holder);
        }
        wrap
    }

    pub(crate) fn model_label(&self) -> String {
        let agent = self.conv.agent.label();
        let Some(m) = &self.conv.model else { return agent.into() };
        let name = self.conv.models.iter().find(|o| &o.value == m).map(|o| o.name.clone()).unwrap_or_else(|| m.clone());
        match self.conv.effort.as_ref().and_then(ConfigSelect::current_name) {
            Some(e) => format!("{agent}  ·  {name}  ·  {e}"),
            None => format!("{agent}  ·  {name}"),
        }
    }

    pub(crate) fn render_model_picker(&self, compact: bool, pane_width: f32, cx: &mut Context<Self>) -> AnyElement {
        let trigger = div()
            .id("model-trigger")
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_md()
            .text_size(px(11.5))
            .text_color(rgb(if self.model_menu { BODY } else { 0xa5a5aa }))
            .hover(|s| s.text_color(rgb(BODY)).bg(rgb(0xf6f6f7)))
            .cursor_pointer()
            .when(compact, |d| d
                .flex_none()
                .child(svg().path("icons/brain.svg").size(px(15.)).flex_none().text_color(rgb(if self.model_menu { BODY } else { MUTED })))
                .child("Agent"))
            .when(!compact, |d| d.child(self.model_label()).child(crate::ui::disclosure_chevron(MUTED, -std::f32::consts::FRAC_PI_2)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.model_menu = !this.model_menu;
                this.dismiss_sidebar();
                cx.notify();
            }));

        let mut col = div().flex().flex_col().items_end().gap_1p5();
        if let Some((f, _)) = &self.flash {
            col = col.child(div().max_w(px(320_f32.min((pane_width - 28.).max(120.)))).text_size(px(11.5)).text_color(rgb(MUTED)).child(f.clone()));
        }
        if self.model_menu {
            let mut list = div().id("model-list").flex().flex_col().max_h(px(420.)).overflow_y_scroll();
            if compact {
                list = list.child(div().px_2().pt_1().pb_1().text_size(px(10.5)).text_color(rgb(MUTED))
                    .overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.model_label()));
                if let Some((used, size)) = self.conv.context.filter(|(_, size)| *size > 0) {
                    let percent = (used as f64 * 100. / size as f64).round();
                    list = list.child(div().px_2().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child(format!("{percent}% context used")));
                }
                if self.mode_name().is_some() {
                    list = list.child(div().px_2().pt_2().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Mode"));
                    for (i, mode) in self.conv.modes.iter().enumerate() {
                        let selected = self.conv.mode.as_deref() == Some(mode.value.as_str());
                        let value = mode.value.clone();
                        list = list.child(menu_row(ElementId::NamedInteger("compact-mode".into(), i as u64), selected)
                            .flex().justify_between().gap_2()
                            .child(mode.name.clone()).child(div().text_color(rgb(ACCENT)).child(if selected { "✓" } else { "" }))
                            .on_click(cx.listener(move |this, _, _, cx| { this.set_mode(value.clone()); cx.notify(); })));
                    }
                }
                if self.access_applies() {
                    list = list.child(div().px_2().pt_2().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Access"));
                    for (i, access) in crate::access::Access::ALL.into_iter().enumerate() {
                        let selected = self.conv.access == access;
                        list = list.child(menu_row(ElementId::NamedInteger("compact-access".into(), i as u64), selected)
                            .flex().flex_col().gap_0p5()
                            .child(div().flex().justify_between().gap_2()
                                .child(div().text_color(rgb(if access == crate::access::Access::Full { DANGER } else { INK })).child(access.label()))
                                .child(div().text_color(rgb(ACCENT)).child(if selected { "✓" } else { "" })))
                            .child(div().text_size(px(10.5)).text_color(rgb(MUTED)).child(access.description()))
                            .on_click(cx.listener(move |this, _, _, cx| { this.set_access(access); cx.notify(); })));
                    }
                    let is_default = self.project_access() == self.conv.access;
                    list = list.child(menu_row("compact-access-default".into(), false)
                        .text_color(rgb(if is_default { FAINT } else { ACCENT }))
                        .child(if is_default { "Current access is the project default" } else { "Use current access for new conversations" })
                        .on_click(cx.listener(move |this, _, _, cx| { if !is_default { this.set_project_access(); } cx.notify(); })));
                }
                list = list.child(div().mx_2().my_1p5().h(px(1.)).bg(rgba(0x0000000f)));
            }
            list = list.child(div().px_2().pt_1().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Model"));
            if self.conv.models.is_empty() {
                list = list.child(div().px_2().py_1p5().text_color(rgb(FAINT)).child("Models load once the agent starts"));
            }
            let mut last_group: Option<String> = None;
            for (i, m) in self.conv.models.iter().enumerate() {
                if m.group != last_group {
                    if let Some(g) = &m.group {
                        list = list.child(div().px_2().pt_2().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child(g.clone()));
                    }
                    last_group = m.group.clone();
                }
                let selected = self.conv.model.as_deref() == Some(m.value.as_str());
                let value = m.value.clone();
                list = list.child(
                    menu_row(ElementId::NamedInteger("model".into(), i as u64), selected)
                        .flex()
                        .justify_between()
                        .gap_4()
                        .child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(m.name.clone()))
                        .child(div().text_color(rgb(ACCENT)).child(if selected { "✓" } else { "" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_model(value.clone());
                            cx.notify();
                        })),
                );
            }
            if let Some(effort) = &self.conv.effort {
                list = list.child(div().mx_2().my_1p5().h(px(1.)).bg(rgba(0x0000000f)));
                list = list.child(div().px_2().pt_1().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Reasoning"));
                for (i, (value, name)) in effort.options.iter().enumerate() {
                    let selected = effort.current.as_deref() == Some(value.as_str());
                    let value = value.clone();
                    list = list.child(
                        menu_row(ElementId::NamedInteger("effort".into(), i as u64), selected)
                            .flex()
                            .justify_between()
                            .gap_4()
                            .child(name.clone())
                            .child(div().text_color(rgb(ACCENT)).child(if selected { "✓" } else { "" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_effort(value.clone());
                                cx.notify();
                            })),
                    );
                }
            }
            list = list.child(div().mx_2().my_1p5().h(px(1.)).bg(rgba(0x0000000f)));
            list = list.child(div().px_2().pt_1().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Agent"));
            for (i, agent) in Agent::all().into_iter().enumerate() {
                let installed = agent.installed();
                let selected = agent.id() == self.conv.agent.id();
                list = list.child(
                    menu_row(ElementId::NamedInteger("agent".into(), i as u64), selected)
                        .flex()
                        .justify_between()
                        .gap_4()
                        .when(!installed, |d| d.text_color(rgb(FAINT)))
                        .child(agent.label().to_string())
                        .child(div().text_color(rgb(if selected { ACCENT } else { FAINT })).child(if selected {
                            "✓"
                        } else if installed {
                            ""
                        } else {
                            "not installed"
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_agent(agent.clone());
                            cx.notify();
                        })),
                );
            }
            list = list.child(
                menu_row("agent-browse".into(), false).text_color(rgb(MUTED)).child("Browse agents…").on_click(cx.listener(|this, _, _, cx| {
                    this.open_agent_registry(cx);
                    cx.notify();
                })),
            );
            if !self.conv.turns.is_empty() {
                list = list.child(div().px_2().pt_2().pb_1().text_size(px(10.5)).text_color(rgb(FAINT)).child("Continue conversation with"));
                for (i, agent) in Agent::all().into_iter().enumerate().filter(|(_, a)| a.id() != self.conv.agent.id()) {
                    let installed = agent.installed();
                    list = list.child(menu_row(ElementId::NamedInteger("handoff-agent".into(), i as u64), false)
                        .flex().justify_between().gap_4()
                        .when(!installed, |d| d.text_color(rgb(FAINT)))
                        .child(agent.label().to_string())
                        .child(div().text_color(rgb(FAINT)).child(if installed { "" } else { "not installed" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.handoff_agent(agent.clone());
                            cx.notify();
                        })));
                }
            }
            col = col.child(fade_in(
                menu_panel()
                    .id("model-menu")
                    .w(px(280_f32.min((pane_width - 28.).max(120.))))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.model_menu = false;
                        cx.notify();
                    }))
                    .child(list),
                "model-menu-in".into(),
            ));
        }
        let reading = self.usage_reading.as_ref().filter(|(id, _)| id == self.conv.agent.id()).map(|(_, reading)| reading);
        let windows = match reading {
            Some(crate::agent_usage::Reading::Ready(windows)) => Some(windows),
            _ => None,
        };
        // The most constrained reported window is the useful aggregate: it
        // tells you when any limit will run out without averaging unlike periods.
        let remaining = windows.and_then(|windows| windows.iter().map(|w| w.left).min());
        let mut indicator = div().id("agent-usage-indicator").relative().size(px(24.))
            .flex().items_center().justify_center()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.usage_hovered != *hovered {
                    this.usage_hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(div().size(px(15.)).rounded_full().border_1().border_color(rgb(0xd9d9dd))
                .when_some(remaining, |d, remaining| d.child(
                    svg().path(SharedString::from(format!("usage-ring/{remaining}.svg"))).size(px(13.)).text_color(rgb(MUTED))
                )));
        if self.usage_hovered {
            let mut card = div().flex().flex_col().gap(px(3.)).w(px(150.))
                .px_2().py_1p5().rounded_md().bg(rgb(0xffffff))
                .border_1().border_color(rgba(0x00000012)).shadow_lg()
                .text_size(px(10.5));
            if let Some(windows) = windows {
                card = card.child(div().text_color(rgb(FAINT)).child("Lowest remaining"));
                for window in windows {
                    card = card.child(div().flex().justify_between().gap_2()
                        .child(div().text_color(rgb(MUTED)).child(window.label.clone()))
                        .child(div().text_color(rgb(INK)).child(format!("{}% left", window.left))));
                }
            } else {
                let message = match reading {
                    Some(crate::agent_usage::Reading::Unavailable(why)) => *why,
                    _ => "Loading usage…",
                };
                card = card.child(div().text_color(rgb(MUTED)).child(message));
            }
            indicator = indicator.child(div().absolute().bottom(px(24.))
                .when(compact, |d| d.right_0()).when(!compact, |d| d.left_0())
                .pb_1().child(card));
        }
        col.child(div().flex().items_center().gap_1().child(indicator).child(trigger)).into_any_element()
    }

    /// `title_w`: with a side panel open, the width of the chat column, in
    /// window pixels. The bar then spans the whole pane: the title stays
    /// centred over the chat and the buttons sit at the far right, above the
    /// panel, rather than leaving the panel's top empty.
    /// `fade`: where the chat area is (left and width, in window pixels
    /// within the pane), so text scrolling under the bar fades there only.
    /// Empty top bar space; along the window's top edge a double-click there
    /// zooms the window, as on a native title bar.
    fn titlebar_space(&self, d: gpui::Div) -> gpui::Div {
        if f32::from(self.pane.origin.y) < 1. { crate::ui::titlebar_space(d) } else { d }
    }

    pub(crate) fn render_topbar(&self, fade: (f32, f32), cx: &mut Context<Self>) -> AnyElement {
        let hide_icons = crate::app_state::topbar_icons_auto_hide() && !(self.topbar_hovered || self.pane_controls_hovered);
        let label = self
            .conv.title
            .clone()
            .unwrap_or_else(|| self.workspace.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
        // Room for the window's traffic lights, in the pane that has them,
        // unless fullscreen has hidden them.
        let lights = !self.fullscreen && f32::from(self.pane.origin.x) < 1. && f32::from(self.pane.origin.y) < 1.;
        // A pane against a pinned sidebar leaves the chat buttons to the
        // sidebar's header, which shows them for the pane with the keyboard.
        let tools = !(self.docked_w > 0. && f32::from(self.pane.origin.x) <= self.docked_w + 2.);
        let switcher_bounds = std::rc::Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>));
        let measured_bounds = switcher_bounds.clone();
        let switcher =
                div()
                    .id("place-switcher")
                    .relative()
                    .flex()
                    .flex_shrink()
                    .min_w_0()
                    .items_center()
                    .gap_1p5()
                    // Wide enough to read a title; a narrow pane still
                    // shrinks it, with an ellipsis, before the buttons.
                    .max_w(px(280.))
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .text_size(px(12.))
                    // With several panes, the one with the keyboard reads darker.
                    .text_color(rgb(if self.pane_multi && self.pane_focused { BODY } else { 0xb0b0b5 }))
                    .hover(|s| s.bg(rgb(HOVER_BG)).text_color(rgb(BODY)))
                    .cursor_pointer()
                    .when(!self.place.is_empty(), |d| {
                        d.child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(rgb(if self.pane_multi && self.pane_focused { INK } else { MUTED })).child(self.place.clone()))
                    })
                    .when(self.conv.title.is_some() || self.place.is_empty(), |d| {
                        d.when(!self.place.is_empty(), |d| d.child(div().flex_none().text_color(rgb(FAINT)).child("·")))
                            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label))
                    })
                    .child(crate::ui::dropdown_chevron(FAINT))
                    .child(gpui::canvas(move |bounds: Bounds<Pixels>, _, _| measured_bounds.set(Some(bounds)), |_, _, _, _| {})
                        .absolute().inset_0())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if let Some(bounds) = switcher_bounds.get() {
                            cx.emit(shell::ShellEvent::ToggleSwitcherAt(bounds));
                        } else {
                            cx.emit(shell::ShellEvent::ToggleSwitcher);
                        }
                    }));
        // Three columns: the two sides share what's left equally, so the
        // title stays centred, but the controls never get less than they
        // need and the title gives way instead.
        div()
            .id("chat-topbar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(38.))
            .flex()
            .items_center()
            // Text scrolling up passes under the bar and fades out, rather
            // than running into its title and buttons.
            .bg(page_fade(0., 1.))
            // Clicking the bar leaves the keyboard in the chat pane it was in,
            // so its buttons act on that pane.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.topbar_hovered != *hovered {
                    this.topbar_hovered = *hovered;
                    cx.notify();
                }
            }))
            .child(div().absolute().top(px(38.)).left(gpui::px(fade.0)).w(gpui::px(fade.1)).h(px(22.)).bg(page_fade(180., 0.)))
            // History, the inbox, search and a new chat, beside the traffic lights; they
            // act on the chat pane with the keyboard.
            .child(self.titlebar_space(div().flex_1().h_full().min_w(gpui::px(if lights { LIGHTS_W } else { 8. }) + if tools { px(7. * 24. + 6. * 2. + 12.) } else { px(0.) })))
            .when(tools, |d| d.child(self.render_chat_tools(self.focused_chat_sidebar(cx), lights, hide_icons, cx)))
            // The workspace picker.
            .child(div().flex().flex_shrink().min_w_0().max_w_full().h_full().items_center()
                .child(switcher))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w(px(160.))
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_0p5()
                    .pl_2()
                    .pr(px(12.))
                    .when(hide_icons, |d| d.opacity(0.))
                    // The gap left of the buttons.
                    .child(self.titlebar_space(div().flex_1().h_full()))
                    .child(self.topbar_icon("top-files", "icons/files.svg", self.workspace_pane_shown(&PaneKind::Files, cx), false).on_click(
                        cx.listener(|_, _, _, cx| {
                            cx.emit(shell::ShellEvent::TogglePane(PaneKind::Files));
                            cx.notify();
                        }),
                    ))
                    .child(self.topbar_icon("top-terminal", "icons/terminal.svg", self.workspace_pane_shown(&PaneKind::Terminal, cx), false).on_click(cx.listener(
                        |_, _, _, cx| {
                            cx.emit(shell::ShellEvent::TogglePane(PaneKind::Terminal));
                            cx.notify();
                        },
                    )))
                    .when(cfg!(target_os = "macos"), |d| d.child(self.topbar_icon("top-reels", "icons/reels.svg", self.workspace_pane_shown(&PaneKind::Reels, cx), false).on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(shell::ShellEvent::TogglePane(PaneKind::Reels));
                        cx.notify();
                    }))))

                    .when(self.pane_multi, |d| {
                        d.child(
                            self.topbar_icon(
                                "pane-zoom",
                                if self.pane_zoomed { "icons/restore.svg" } else { "icons/maximize.svg" },
                                self.pane_zoomed,
                                false,
                            )
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(shell::ShellEvent::ToggleZoom))),
                        )
                        .when(!self.pane_zoomed, |d| {
                            d.child(
                                self.topbar_icon("pane-close", "icons/close.svg", false, false)
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(shell::ShellEvent::ClosePane))),
                            )
                        })
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swipe::Phase::*;

    /// How far the page scrolls.
    const MAX: f32 = 500.;

    /// `ms` milliseconds into the test.
    fn at(ms: u64) -> Instant {
        thread_local!(static START: Instant = Instant::now());
        START.with(|s| *s) + Duration::from_millis(ms)
    }

    #[test]
    fn a_long_push_past_either_end_moves_one_turn() {
        // A mouse wheel at the top: the event has taken the offset `dy` past 0.
        let mut o = Overscroll::default();
        for ms in [0, 20, 40] {
            assert_eq!(o.feed(None, 30., 30., MAX, at(ms)), None);
        }
        assert_eq!(o.feed(None, 30., 30., MAX, at(60)), Some(-1));
        // Spinning on doesn't move another turn, until a pause.
        assert_eq!(o.feed(None, 30., 30., MAX, at(80)), None);
        for ms in [400, 420, 440] {
            assert_eq!(o.feed(None, 30., 30., MAX, at(ms)), None);
        }
        assert_eq!(o.feed(None, 30., 30., MAX, at(460)), Some(-1));

        // Fingers at the bottom: one turn per gesture. Another straight after
        // doesn't move; one after a pause counts afresh.
        let mut o = Overscroll::default();
        assert_eq!(o.feed(Some(Began), -60., -MAX - 60., MAX, at(0)), None);
        assert_eq!(o.feed(Some(Changed), -60., -MAX - 60., MAX, at(10)), Some(1));
        assert_eq!(o.feed(Some(Changed), -200., -MAX - 200., MAX, at(20)), None);
        assert_eq!(o.feed(Some(Began), -60., -MAX - 60., MAX, at(100)), None);
        assert_eq!(o.feed(Some(Changed), -60., -MAX - 60., MAX, at(110)), None);
        assert_eq!(o.feed(Some(Began), -60., -MAX - 60., MAX, at(500)), None);
        assert_eq!(o.feed(Some(Changed), -60., -MAX - 60., MAX, at(510)), Some(1));
    }

    #[test]
    fn only_the_part_past_the_end_counts() {
        let mut o = Overscroll::default();
        // From the top, 50 down into the page.
        assert_eq!(o.feed(None, -50., -50., MAX, at(0)), None);
        // From 50 below the top, 120 up: 70 past it.
        assert_eq!(o.feed(None, 120., -50. + 120., MAX, at(10)), None);
        assert_eq!(o.feed(None, 20., 90., MAX, at(20)), None);
        assert_eq!(o.feed(None, 20., 110., MAX, at(30)), Some(-1));
        // A turn that fits is at both ends.
        let mut o = Overscroll::default();
        assert_eq!(o.feed(None, -120., -120., 0., at(0)), Some(1));
    }

    #[test]
    fn scrolling_back_starts_again() {
        let mut o = Overscroll::default();
        assert_eq!(o.feed(Some(Began), 60., 60., MAX, at(0)), None);
        // Back down into the page, then up past the top again.
        assert_eq!(o.feed(Some(Changed), -10., -10., MAX, at(10)), None);
        assert_eq!(o.feed(Some(Changed), 60., 50., MAX, at(20)), None);
        assert_eq!(o.feed(Some(Changed), 40., 40., MAX, at(30)), None);
        assert_eq!(o.feed(Some(Changed), 20., 20., MAX, at(40)), Some(-1));
        // A turn that fits: down past its bottom right after up past its top.
        let mut o = Overscroll::default();
        assert_eq!(o.feed(None, 80., 80., 0., at(0)), None);
        assert_eq!(o.feed(None, -80., -80., 0., at(10)), None);
        assert_eq!(o.feed(None, -30., -30., 0., at(20)), Some(1));
    }

    #[test]
    fn a_pause_starts_again() {
        let mut o = Overscroll::default();
        assert_eq!(o.feed(Some(Began), 60., 60., MAX, at(0)), None);
        assert_eq!(o.feed(Some(Changed), 60., 60., MAX, at(300)), None);
        assert_eq!(o.feed(Some(Changed), 60., 60., MAX, at(310)), Some(-1));
    }

    #[test]
    fn the_glide_after_the_fingers_lift_never_counts() {
        let mut o = Overscroll::default();
        // The flick that reached the top, then its glide, then another.
        assert_eq!(o.feed(Some(Began), 40., -100., MAX, at(0)), None);
        assert_eq!(o.feed(Some(Changed), 80., 60., MAX, at(10)), None);
        assert_eq!(o.feed(Some(Ended), 0., 0., MAX, at(20)), None);
        for ms in (30..400).step_by(16) {
            assert_eq!(o.feed(Some(Momentum), 50., 50., MAX, at(ms)), None);
        }
        // Even after a pause.
        assert_eq!(o.feed(Some(Momentum), 150., 150., MAX, at(1000)), None);
        // Fingers down again after it settles: they count.
        assert_eq!(o.feed(Some(Began), 50., 50., MAX, at(1400)), None);
        assert_eq!(o.feed(Some(Changed), 50., 50., MAX, at(1410)), Some(-1));
    }

    #[test]
    fn scrolling_up_from_inside_the_page_stops_at_the_top() {
        let mut o = Overscroll::default();
        // A wheel from 200 down: reaches the top, then spins on well past it.
        assert_eq!(o.feed(None, 150., -50., MAX, at(0)), None);
        for ms in (20..300).step_by(20) {
            assert_eq!(o.feed(None, 60., 60., MAX, at(ms)), None);
        }
        // Fingers flick up from the middle and straight on again: still no.
        let mut o = Overscroll::default();
        assert_eq!(o.feed(Some(Began), 300., 100., MAX, at(0)), None);
        assert_eq!(o.feed(Some(Changed), 200., 200., MAX, at(10)), None);
        assert_eq!(o.feed(Some(Began), 200., 200., MAX, at(100)), None);
        assert_eq!(o.feed(Some(Changed), 200., 200., MAX, at(110)), None);
        // Resting at the top, then up: the turn before.
        assert_eq!(o.feed(Some(Began), 60., 60., MAX, at(500)), None);
        assert_eq!(o.feed(Some(Changed), 60., 60., MAX, at(510)), Some(-1));
    }

    #[test]
    fn scrolling_down_from_inside_the_page_stops_at_the_bottom() {
        let mut o = Overscroll::default();
        // A wheel from 200 above the bottom: reaches it, then spins on well past it.
        assert_eq!(o.feed(None, -150., -MAX + 50., MAX, at(0)), None);
        for ms in (20..300).step_by(20) {
            assert_eq!(o.feed(None, -60., -MAX - 60., MAX, at(ms)), None);
        }
        // Fingers flick down from the middle and straight on again: still no.
        let mut o = Overscroll::default();
        assert_eq!(o.feed(Some(Began), -300., -MAX - 100., MAX, at(0)), None);
        assert_eq!(o.feed(Some(Changed), -200., -MAX - 200., MAX, at(10)), None);
        assert_eq!(o.feed(Some(Began), -200., -MAX - 200., MAX, at(100)), None);
        assert_eq!(o.feed(Some(Changed), -200., -MAX - 200., MAX, at(110)), None);
        // Resting at the bottom, then down: the turn after.
        assert_eq!(o.feed(Some(Began), -60., -MAX - 60., MAX, at(500)), None);
        assert_eq!(o.feed(Some(Changed), -60., -MAX - 60., MAX, at(510)), Some(1));
    }
}
