//! Flow's native GPUI surface. This module is also rendered verbatim by visual-tests.
use crate::desktop::Desktop;
use gpui::{
    Context, Div, FocusHandle, FontWeight, IntoElement, KeyDownEvent, SharedString, Stateful,
    Window, WindowControlArea, div, prelude::*, px,
};
use native_flow::{
    compact::{plural, size, time_left},
    progress::{fraction, record, remaining, title, trace, volume},
};
use native_ui::{
    ButtonKind, ColorScheme, Rgb,
    gpui_kit::{NativeTheme, gpui_rgb, gpui_rgba},
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

const COMPACT: f32 = 231.;
// The chart replaces the bar, and the remaining amounts move under it.
const EXPANDED: f32 = 394.;
const QUEUE: f32 = 546.;
const INSET: f32 = native_ui::desktop::FLOW_PADDING as f32;
pub(crate) fn starting_size(queue: bool) -> (f32, f32) {
    (
        native_ui::desktop::FLOW_WIDTH as f32,
        if queue { QUEUE } else { COMPACT },
    )
}

const CHART: f32 = native_ui::desktop::FLOW_CHART_HEIGHT as f32;
const BAR: f32 = 6.;

macro_rules! glyph {
    ($name:literal) => {
        include_bytes!(concat!("../assets/flow/", $name, ".svg")).as_slice()
    };
}
fn symbol(asset: &'static [u8], ink: Rgb, n: f32) -> gpui::Svg {
    gpui::svg()
        .data(asset)
        .size(px(n))
        .flex_shrink_0()
        .text_color(gpui_rgb(ink))
}
fn row() -> Div {
    div().flex().w_full().min_w_0().items_center()
}
fn stack() -> Div {
    div().flex().flex_col().min_w_0().w_full()
}
fn name(path: &Value) -> String {
    let p = path.as_str().unwrap_or("").trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().unwrap_or_default().into()
}
fn active(j: &Value) -> bool {
    j["archived"] != true
        && !matches!(
            j["progress"]["state"].as_str(),
            Some("done" | "cancelled") | None
        )
}
fn jobs(data: &Value) -> impl Iterator<Item = &Value> {
    data["apps"].as_array().into_iter().flatten()
}
fn following(data: &Value) -> Option<&Value> {
    jobs(data)
        .filter(|j| active(j))
        .min_by_key(|j| match j["progress"]["state"].as_str() {
            Some("running" | "scanning" | "verifying" | "finishing") => 0,
            Some("confirm" | "failed" | "conflict") => 1,
            Some("queued") => 2,
            _ => 3,
        })
}
fn state(j: &Value) -> &str {
    j["progress"]["state"].as_str().unwrap_or_default()
}
fn num(j: &Value, key: &str) -> u64 {
    j[key].as_u64().unwrap_or(0)
}
fn spent(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds} с"),
        60..=3599 => format!("{} мин {} с", seconds / 60, seconds % 60),
        _ => format!("{} ч {} мин", seconds / 3600, seconds % 3600 / 60),
    }
}
fn draft(data: &Value) -> bool {
    data["draft"]["sources"]
        .as_array()
        .is_some_and(|s| !s.is_empty())
        || data["draft"]["destination"].is_string()
}
fn result_title(j: &Value) -> String {
    let p = &j["progress"];
    if state(j) == "done" && num(p, "skipped") > 0 {
        return "Завершено с пропусками".into();
    }
    title(
        state(j),
        j["mode"] == "move",
        num(p, "bytes"),
        num(p, "total"),
        num(j, "files"),
    )
}
fn update(j: &Value, action: &str) -> Value {
    json!({"cmd":"update","id":j["id"],"action":action})
}
fn allowed(j: &Value, action: &str) -> bool {
    if !active(j) {
        return false;
    }
    match action {
        "pause" => matches!(state(j), "running" | "queued" | "scanning" | "verifying"),
        "resume" => matches!(state(j), "paused" | "failed" | "confirm") && j["review"] != true,
        "cancel" => j["review"] != true && state(j) != "finishing",
        "skip" | "keep" => state(j) == "conflict",
        "merge" => state(j) == "conflict" && j["canMerge"] == true,
        "archive" => state(j) == "failed" && j["review"] == true,
        _ => false,
    }
}
struct Hint(&'static str, NativeTheme);
impl gpui::Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let c = self.1.tokens.colors;
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(gpui_rgb(c.rule))
            .bg(gpui_rgb(c.raised))
            .text_size(px(12.))
            .text_color(gpui_rgb(c.ink))
            .child(self.0)
    }
}
// Keep one handle per visible control. A cancelled dialog temporarily hides
// its opener, so retain that one handle until focus has been restored.
pub(crate) struct Keyboard {
    entries: RefCell<HashMap<SharedString, (FocusHandle, Option<usize>, bool)>>,
    scroll_item: Cell<Option<usize>>,
    safe: FocusHandle,
    return_to: Option<FocusHandle>,
}

impl Keyboard {
    pub(crate) fn new(cx: &mut Context<Desktop>) -> Self {
        Self {
            entries: RefCell::default(),
            scroll_item: Cell::new(None),
            safe: cx.focus_handle().tab_stop(true),
            return_to: None,
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        for entry in self.entries.get_mut().values_mut() {
            entry.2 = false;
        }
    }

    pub(crate) fn end_frame(&mut self) {
        self.entries
            .get_mut()
            .retain(|_, (handle, _, seen)| *seen || self.return_to.as_ref() == Some(handle));
    }

    fn handle(&self, id: SharedString, cx: &mut Context<Desktop>) -> FocusHandle {
        if id.as_ref() == "cancel-back" {
            return self.safe.clone();
        }
        let mut entries = self.entries.borrow_mut();
        let entry = entries
            .entry(id)
            .or_insert_with(|| (cx.focus_handle().tab_stop(true), None, false));
        entry.1 = self.scroll_item.get();
        entry.2 = true;
        entry.0.clone()
    }
}

impl Desktop {
    fn job(&self) -> Option<&Value> {
        jobs(&self.data)
            .find(|j| j["id"] == self.local["shown"])
            .or_else(|| following(&self.data))
    }
    fn needs_input(&self) -> bool {
        self.job()
            .is_some_and(|j| active(j) && matches!(state(j), "confirm" | "conflict" | "failed"))
    }
    fn resize_flow(&mut self, w: &mut Window) {
        let queue = self.local["queue"] == true || self.job().is_none() || draft(&self.data);
        let mut h = if queue {
            QUEUE
        } else if self.local["inline_queue"] == true {
            if self.job().is_some_and(active) {
                606.
            } else {
                440.
            }
        } else if self.local["details"] == true && self.job().is_some_and(active) {
            EXPANDED
        } else {
            COMPACT
        };
        if !queue && self.needs_input() {
            h = if self.job().is_some_and(|j| state(j) == "conflict") {
                348.
            } else {
                248.
            };
        }
        if self.local["cancel"].is_string() {
            h = 248.;
        }
        let toast = self.data["message"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s != "Задание добавлено в очередь");
        if toast && self.local["cancel"].is_null() {
            h += 32.;
        }
        if self.local["layout"] == json!([h, queue]) {
            return;
        }
        self.local["layout"] = json!([h, queue]);
        let dialog = (!queue && self.needs_input()) || self.local["cancel"].is_string();
        if !w.is_maximized() {
            let width = f32::from(w.viewport_size().width).max(430.);
            let width = if dialog {
                if self.local["normal_width"].is_null() {
                    self.local["normal_width"] = json!(width);
                }
                440.
            } else {
                self.local["normal_width"]
                    .take()
                    .as_f64()
                    .map(|n| n as f32)
                    .unwrap_or(width)
            };
            w.resize(gpui::size(px(width), px(h)))
        }
    }
    pub(crate) fn pressable(
        &self,
        element: Stateful<Div>,
        id: SharedString,
        label: SharedString,
        role: ButtonKind,
        action: Value,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.keyboard.handle(id.clone(), cx);
        self.theme
            .button_accessibility(element, role, id, label, &focus)
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if action["action"] == "cancel" {
                    this.keyboard.return_to = Some(focus.clone());
                }
                this.act(action.clone(), w, cx);
                cx.notify();
            }))
    }

    fn scroll_child<E>(&self, index: &mut usize, child: impl FnOnce() -> E) -> E {
        self.keyboard.scroll_item.set(Some(*index));
        let content = child();
        self.keyboard.scroll_item.set(None);
        *index += 1;
        content
    }

    fn leave_cancel(&mut self, restore: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.local["cancel"] = Value::Null;
        let previous = self.keyboard.return_to.take().filter(|_| restore);
        w.focus(previous.as_ref().unwrap_or(&self.focus), cx);
    }

    pub(crate) fn can_restore_focus(&self, target: &FocusHandle) -> bool {
        (self.local["cancel"].is_string() && self.keyboard.safe == *target)
            || self
                .keyboard
                .entries
                .borrow()
                .values()
                .any(|(handle, _, visible)| *visible && handle == target)
    }

    fn keep_transport_focus(&self, update: &Value, w: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.job().filter(|j| active(j)) else {
            return;
        };
        let Some(id) = old["id"].as_str() else {
            return;
        };
        let next = jobs(update).find(|j| j["id"] == id && active(j));
        let focused = w.focused(cx);
        let lost = focused.is_none() && next.is_none()
            || focused.as_ref().is_some_and(|focus| {
                let active_controls = self.keyboard.entries.borrow();
                [
                    (
                        "pause-resume",
                        next.is_some_and(|j| {
                            allowed(j, "pause") || (state(j) == "paused" && allowed(j, "resume"))
                        }),
                    ),
                    ("cancel", next.is_some_and(|j| allowed(j, "cancel"))),
                ]
                .into_iter()
                .any(|(suffix, survives)| {
                    !survives
                        && active_controls
                            .get(&SharedString::from(format!("{id}-{suffix}")))
                            .is_some_and(|(handle, _, _)| handle == focus)
                })
            });
        if lost {
            // Do this before the old elements leave the tree. Never activate
            // the window or move focus from another surviving control.
            w.focus(&self.focus, cx);
        }
    }

    pub(crate) fn receive(&mut self, update: Value, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = update.get("flowOnly") {
            self.data["flow"] = f.clone();
            return;
        }
        self.page = "no-search".into();
        self.theme_name = update["core"]["theme"].as_str().unwrap_or("system").into();
        if self.local["cancel"].is_string()
            && !jobs(&update).any(|j| j["id"] == self.local["cancel"] && allowed(j, "cancel"))
        {
            self.leave_cancel(false, w, cx);
        }
        if let Some(j) = following(&update) {
            let changed = self.local["shown"] != j["id"];
            if changed {
                // The first snapshot may arrive before HWND initialization ends.
                // Keep the command-line view; only auto-follow a new job after startup.
                let fresh = self.data["apps"].is_array()
                    && !jobs(&self.data).any(|old| old["id"] == j["id"]);
                if fresh && !draft(&update) {
                    self.local["queue"] = json!(false);
                    self.local["inline_queue"] = json!(false);
                    self.local["details"] = json!(false);
                }
                self.local["shown"] = j["id"].clone();
                self.local["history"] = json!([]);
                self.local["elapsed"] = json!(0);
                self.local["tick"] = Value::Null;
            }
            // Time spent working, checks between files included: a pause or a wait in the
            // queue does not count.
            let now = native_flow::clock();
            if matches!(state(j), "running" | "scanning" | "verifying" | "finishing") {
                if let Some(tick) = self.local["tick"].as_u64() {
                    let spent = num(&self.local, "elapsed") + now.saturating_sub(tick);
                    self.local["elapsed"] = json!(spent);
                }
                self.local["tick"] = json!(now);
            } else {
                self.local["tick"] = Value::Null;
            }
            if state(j) == "running" {
                let mut history: Vec<[u64; 2]> =
                    serde_json::from_value(self.local["history"].take()).unwrap_or_default();
                record(&mut history, num(&j["progress"], "bytes"), num(j, "speed"));
                self.local["history"] = json!(history);
            }
        }
        if draft(&update) || update["showQueue"] == true {
            self.local["queue"] = json!(true);
        }
        if self.data["draft"]["offer"] != update["draft"]["offer"] {
            self.local["policy"] = Value::Null;
        }
        self.keep_transport_focus(&update, w, cx);
        self.data = update;
        self.resize_flow(w);
    }
    pub(crate) fn act(&mut self, a: Value, w: &mut Window, cx: &mut Context<Self>) {
        match a["ui"].as_str() {
            Some("details") => {
                self.local["inline_queue"] = json!(false);
                self.local["details"] = json!(self.local["details"] != true);
            }
            Some("inline_queue") => {
                self.local["inline_queue"] = json!(self.local["inline_queue"] != true);
                self.local["limit"] = json!(false);
            }
            Some("queue") => self.local["queue"] = json!(self.local["queue"] != true),
            Some("policy") => self.local["policy"] = a["value"].clone(),
            Some("limit") => self.local["limit"] = json!(self.local["limit"] != true),
            Some("clear") => self.local["clear"] = json!(true),
            Some("dismiss") => {
                if self.local["cancel"].is_string() {
                    self.leave_cancel(true, w, cx);
                }
                self.local["clear"] = json!(false);
                self.local["limit"] = json!(false);
            }
            Some("stop") => {
                if let Some(j) = jobs(&self.data)
                    .find(|j| j["id"] == self.local["cancel"] && allowed(j, "cancel"))
                {
                    (self.send)(update(j, "cancel"));
                }
                self.leave_cancel(false, w, cx);
            }
            None if a["action"] == "cancel" => {
                if jobs(&self.data).any(|j| j["id"] == a["id"] && allowed(j, "cancel")) {
                    self.local["cancel"] = a["id"].clone();
                    // Opening cannot act on "Остановить" without explicitly moving focus.
                    w.focus(&self.keyboard.safe, cx);
                } else {
                    self.keyboard.return_to = None;
                }
            }
            None => {
                self.local["clear"] = json!(false);
                self.local["limit"] = json!(false);
                (self.send)(a)
            }
            _ => {}
        }
        self.resize_flow(w);
    }
    pub(crate) fn window_shortcut(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.local["cancel"].is_string() || draft(&self.data) {
            return false;
        }
        let action = match key {
            "q" => "queue",
            "m" if self.local["queue"] == true => "queue",
            "m" => "details",
            _ => return false,
        };
        self.act(json!({"ui":action}), w, cx);
        cx.notify();
        true
    }

    pub(crate) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let ctrl = e.keystroke.modifiers.control;
        let mods = e.keystroke.modifiers;
        if key == "tab" && !mods.control && !mods.alt && !mods.platform {
            if mods.shift {
                w.focus_prev(cx);
            } else {
                w.focus_next(cx);
            }
            if let Some(focus) = w.focused(cx)
                && let Some((_, Some(item), _)) = self
                    .keyboard
                    .entries
                    .borrow()
                    .values()
                    .find(|(handle, _, _)| *handle == focus)
            {
                self.scroll.scroll_to_item(*item);
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }

        if self.local["cancel"].is_string() {
            if key == "escape" {
                self.act(json!({"ui":"dismiss"}), w, cx)
            }
            return;
        }
        match key {
            "v" if ctrl => self.act(json!({"cmd":"paste"}), w, cx),
            "escape" if self.local["clear"] == true || self.local["limit"] == true => {
                self.act(json!({"ui":"dismiss"}), w, cx)
            }
            "escape" if self.local["queue"] == true && !draft(&self.data) => {
                self.act(json!({"ui":"queue"}), w, cx)
            }
            "escape" if self.local["inline_queue"] == true => {
                self.act(json!({"ui":"inline_queue"}), w, cx)
            }
            "escape" if self.local["details"] == true => self.act(json!({"ui":"details"}), w, cx),
            _ => {}
        }
    }
    fn icon_action(
        &self,
        id: impl Into<gpui::SharedString>,
        asset: &'static [u8],
        label: &'static str,
        action: Value,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = self.theme;
        let c = theme.tokens.colors;
        let id = id.into();
        let element = div()
            .id(id.clone())
            .size(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .tooltip(move |_, cx| cx.new(|_| Hint(label, theme)).into())
            .hover(move |e| e.bg(gpui_rgb(c.hover)))
            .child(symbol(asset, c.ink, 16.));
        self.pressable(element, id, label.into(), ButtonKind::Toolbar, action, cx)
    }

    fn chrome(&self) -> Div {
        let c = self.theme.tokens.colors;
        let mut bar = row()
            .h(px(40.))
            .flex_shrink_0()
            .bg(gpui_rgb(c.canvas))
            .border_b_1()
            .border_color(gpui_rgb(c.rule))
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .pl(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .window_control_area(WindowControlArea::Drag)
                    .child("Flow"),
            );
        for (id, area, asset) in [
            ("min", WindowControlArea::Min, glyph!("subtract")),
            ("close", WindowControlArea::Close, glyph!("dismiss")),
        ] {
            bar = bar.child(
                div()
                    .id(id)
                    .w(px(44.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(area)
                    .hover(move |e| {
                        e.bg(gpui_rgb(if id == "close" {
                            c.danger_fill
                        } else {
                            c.selected
                        }))
                    })
                    .child(symbol(asset, c.ink, 12.)),
            );
        }
        bar
    }
    fn route(&self, j: &Value) -> Div {
        let c = self.theme.tokens.colors;
        let folder = if self.theme.scheme == ColorScheme::Dark {
            0xe6ae54
        } else {
            0xbf7914
        };
        let count = num(j, "count");
        let mut from = name(&j["source"]);
        if count > 1 {
            from.push_str(&format!("  +{}", count - 1));
        }
        row()
            .h(px(18.))
            .gap(px(9.))
            .flex_shrink_0()
            .child(symbol(glyph!("folder"), Rgb::from_hex(folder), 16.))
            .child(div().min_w_0().truncate().mr(px(8.)).child(from))
            .child(symbol(glyph!("arrow_right"), c.muted, 16.))
            .child(symbol(glyph!("hard_drive"), c.muted, 16.))
            .child(div().min_w_0().truncate().child(name(&j["destination"])))
    }
    fn meter(&self, j: &Value, details: bool) -> Div {
        let c = self.theme.tokens.colors;
        let p = &j["progress"];
        let total = num(p, "total");
        let share = fraction(num(p, "bytes"), total);
        let ink = match state(j) {
            "paused" => c.warning,
            "running" if self.theme.scheme == ColorScheme::Dark => Rgb::from_hex(0x8fd3a8),
            "running" => Rgb::from_hex(0x1f6b45),
            _ => c.muted,
        };
        let base = div().relative().w_full().flex_shrink_0().overflow_hidden();
        if !details {
            return base
                .h(px(BAR))
                .rounded(px(BAR / 2.))
                .bg(gpui_rgb(c.rule))
                .child(
                    div()
                        .h_full()
                        .rounded(px(BAR / 2.))
                        .w(gpui::relative(share))
                        .bg(gpui_rgb(ink)),
                );
        }
        // The chart is the same bar grown tall: the filled part is the work done, and its
        // upper edge is the speed at that point.
        let samples: Vec<[u64; 2]> =
            serde_json::from_value(self.local["history"].clone()).unwrap_or_default();
        let mut data = trace(&samples, total);
        // A job reopened part-way has no speed yet for what was copied before; the fill
        // still has to reach the real progress, so that part is drawn as a plain block.
        let measured = data.len() > 1;
        if !measured {
            data = vec![(0., 0.)];
        }
        // Only the fill is carried on to the progress: the line stays on what was measured.
        let known = data.len();
        if let Some(last) = data.last().copied().filter(|last| last.0 < share) {
            data.push((share, last.1));
        }
        let rule = c.muted;
        let chart = gpui::canvas(
            |_, _, _| (),
            move |bounds, (), win, _| {
                if share <= 0. {
                    return;
                }
                let x = f32::from(bounds.origin.x);
                let y = f32::from(bounds.origin.y);
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                let pt = |a: f32, b: f32| gpui::point(px(x + a), px(y + b));
                let mut area = gpui::PathBuilder::fill();
                let mut stroke = gpui::PathBuilder::stroke(px(1.5));
                area.move_to(pt(0., height));
                stroke.move_to(pt(0., data[0].1 * height));
                for (i, (a, b)) in data.iter().copied().enumerate() {
                    let at = pt(a * width, b * height);
                    area.line_to(at);
                    if i < known {
                        stroke.line_to(at);
                    }
                }
                area.line_to(pt(data.last().unwrap().0 * width, height));
                let last = data[known - 1];
                let (end, top) = (last.0 * width, last.1 * height);
                area.close();
                if let Ok(path) = area.build() {
                    win.paint_path(path, gpui_rgba(ink, 56));
                }
                if !measured {
                    return;
                }
                if let Ok(path) = stroke.build() {
                    win.paint_path(path, gpui_rgb(ink));
                }
                // The current speed, carried across the part still to copy.
                let mut dash = gpui::PathBuilder::stroke(px(1.));
                let mut xx = data.last().unwrap().0 * width + 6.;
                while xx < width {
                    dash.move_to(pt(xx, top));
                    dash.line_to(pt((xx + 3.).min(width), top));
                    xx += 6.;
                }
                if let Ok(path) = dash.build() {
                    win.paint_path(path, gpui_rgba(rule, 153));
                }
                let dot = gpui::Bounds {
                    origin: pt(end - 3., top - 3.),
                    size: gpui::size(px(6.), px(6.)),
                };
                win.paint_quad(gpui::fill(dot, gpui_rgb(ink)).corner_radii(px(3.)));
            },
        )
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size_full();
        let legend = match state(j) {
            "paused" => "Пауза".into(),
            "running" => format!("{}/с", size(num(j, "speed"))),
            _ => String::new(),
        };
        base.h(px(CHART))
            .rounded(px(6.))
            .bg(gpui_rgb(c.rule))
            .child(chart)
            .when(!legend.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .right(px(10.))
                        .text_size(px(12.))
                        .child(legend),
                )
            })
    }
    /// What is left, shown under the chart in place of the footer line.
    fn facts(&self, j: &Value) -> Div {
        let c = self.theme.tokens.colors;
        let p = &j["progress"];
        let left_files = num(j, "files").saturating_sub(num(j, "copied"));
        let left_bytes = num(p, "total").saturating_sub(num(p, "bytes"));
        let speed = if state(j) == "running" {
            num(j, "speed")
        } else {
            0
        };
        let mut left = Vec::new();
        if left_files > 0 {
            left.push(format!(
                "{left_files} {}",
                plural(left_files, ["файл", "файла", "файлов"])
            ));
        }
        if left_bytes > 0 {
            left.push(size(left_bytes));
        }
        let mut facts = row()
            .mt(px(16.))
            .pt(px(12.))
            .gap(px(32.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(gpui_rgb(c.rule));
        for (label, value) in [
            ("Осталось", left.join(" · ")),
            (
                "До конца",
                match state(j) {
                    "paused" => "на паузе".into(),
                    _ => time_left(left_bytes, speed).unwrap_or_default(),
                },
            ),
            ("Прошло", spent(num(&self.local, "elapsed") / 1000)),
        ] {
            if !value.is_empty() {
                facts = facts.child(
                    stack()
                        .w_auto()
                        .flex_shrink_0()
                        .child(self.caption(label).line_height(px(16.)))
                        .child(value),
                );
            }
        }
        facts
    }
    fn controls(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let id = j["id"].as_str().unwrap_or_default();
        let mut buttons = div().flex().flex_shrink_0().items_center().gap(px(8.));
        if state(j) == "done" {
            return buttons.child(self.button(
                format!("open-{id}"),
                if self.data["path"] == true {
                    "Открыть в Path"
                } else {
                    "Открыть папку"
                },
                false,
                json!({"cmd":"open","id":j["id"]}),
                cx,
            ));
        }
        for (action, asset, label) in [
            ("pause", glyph!("pause"), "Приостановить передачу"),
            ("resume", glyph!("play"), "Возобновить передачу"),
            ("cancel", glyph!("dismiss"), "Остановить передачу…"),
        ] {
            if allowed(j, action) && (action != "resume" || state(j) == "paused") {
                buttons = buttons.child(self.icon_action(
                    format!(
                        "{id}-{}",
                        if action == "cancel" {
                            "cancel"
                        } else {
                            "pause-resume"
                        }
                    ),
                    asset,
                    label,
                    update(j, action),
                    cx,
                ));
            }
        }
        buttons
    }
    fn footer(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let expanded = self.local["details"] == true;
        let p = &j["progress"];
        let remaining_files = num(j, "files").saturating_sub(num(j, "copied"));
        let remaining_bytes = num(p, "total").saturating_sub(num(p, "bytes"));
        let text = match state(j) {
            "done" if j["mode"] == "move" => "Перенос завершён".into(),
            "done" => "Копирование завершено".into(),
            "cancelled" => "Передача остановлена".into(),
            "scanning" => "Подсчёт файлов".into(),
            "running" | "paused" => remaining(
                remaining_files,
                remaining_bytes,
                if state(j) == "running" {
                    num(j, "speed")
                } else {
                    0
                },
            ),
            _ => String::new(),
        };
        let inline = self.local["inline_queue"] == true;
        let mut foot = row()
            .h(px(44.))
            .flex_shrink_0()
            .bg(gpui_rgb(c.canvas))
            .border_t_1()
            .border_color(gpui_rgb(c.rule))
            .pl(px(14.))
            .pr(px(23.))
            .gap(px(6.));
        {
            // First disclosure replaces the bar; the next reveals the queue under that same chart.
            // The first disclosure grows the bar into the chart; the queue opens under it
            // from "Все задания". A finished job has no chart, so it goes straight there.
            let action = if inline || !active(j) {
                "inline_queue"
            } else {
                "details"
            };
            let hint = if inline {
                "Свернуть очередь (Esc)"
            } else if !active(j) {
                "Показать очередь и историю"
            } else if expanded {
                "Свернуть график скорости (Ctrl+M)"
            } else {
                "Показать график скорости (Ctrl+M)"
            };
            let theme = self.theme;
            let details = row()
                .id("details")
                .tooltip(move |_, cx| cx.new(|_| Hint(hint, theme)).into())
                .w_auto()
                .h(px(28.))
                .gap(px(7.))
                .px(px(10.))
                .flex_shrink_0()
                .cursor_pointer()
                .rounded(px(6.))
                .hover(move |e| e.bg(gpui_rgb(c.selected)))
                .child(symbol(
                    if inline || (expanded && active(j)) {
                        glyph!("chevron_up")
                    } else {
                        glyph!("chevron_down")
                    },
                    c.ink,
                    16.,
                ))
                .child(if inline {
                    "Свернуть очередь"
                } else if expanded && active(j) {
                    "Меньше сведений"
                } else {
                    "Подробнее"
                })
                .aria_expanded(if action == "inline_queue" {
                    inline
                } else {
                    expanded
                });
            foot = foot.child(self.pressable(
                details,
                "details".into(),
                hint.split(" (").next().unwrap_or(hint).into(),
                ButtonKind::Toolbar,
                json!({"ui":action}),
                cx,
            ));
        }
        foot = foot.child(div().flex_1());
        if expanded && active(j) {
            if inline {
                return foot;
            }
            let all = row()
                .id("all-jobs")
                .w_auto()
                .h(px(28.))
                .px(px(10.))
                .flex_shrink_0()
                .cursor_pointer()
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(gpui_rgb(c.muted))
                .hover(move |e| e.bg(gpui_rgb(c.selected)))
                .child("Все задания");
            return foot.pr(px(13.)).child(self.pressable(
                all,
                "all-jobs".into(),
                "Показать очередь и историю".into(),
                ButtonKind::Toolbar,
                json!({"ui":"inline_queue"}),
                cx,
            ));
        }
        foot.child(self.caption(text))
    }
    fn transfer(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let expanded = self.local["details"] == true;
        let inline = self.local["inline_queue"] == true && !self.needs_input();
        let mut body = stack()
            .when(!inline, |el| el.flex_1().min_h_0())
            .when(inline, |el| {
                el.h(px(if active(j) { 310. } else { 144. }))
                    .flex_shrink_0()
            })
            .bg(gpui_rgb(c.paper))
            .px(px(INSET))
            .pt(px(21.))
            .pb(px(10.))
            .child(
                row()
                    .h(px(34.))
                    .flex_shrink_0()
                    .gap(px(8.))
                    .child(
                        self.heading(result_title(j))
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .flex_1()
                            .truncate(),
                    )
                    .child(self.controls(j, cx)),
            )
            .child(self.route(j).mt(px(9.)));
        let p = &j["progress"];
        if active(j) {
            let mut current = name(&j["current"]);
            if current.is_empty() {
                current = match state(j) {
                    "queued" => "Ожидание запуска".into(),
                    "scanning" => "Подсчёт файлов…".into(),
                    _ => String::new(),
                };
            }
            let theme = self.theme;
            let meter = self
                .meter(j, expanded)
                .mt(px(18.))
                .id("meter")
                .cursor_pointer()
                .tooltip(move |_, cx| {
                    cx.new(|_| {
                        Hint(
                            if expanded {
                                "Свернуть график (Ctrl+M)"
                            } else {
                                "Показать график (Ctrl+M)"
                            },
                            theme,
                        )
                    })
                    .into()
                })
                .on_click(cx.listener(|this, _, w, cx| {
                    this.act(json!({"ui":"details"}), w, cx);
                    cx.notify()
                }));
            body = body.child(meter).child(
                row()
                    .mt(px(12.))
                    .h(px(18.))
                    .gap(px(10.))
                    .child(div().min_w_0().truncate().flex_1().child(current))
                    .child(
                        self.caption(volume(num(p, "bytes"), num(p, "total")))
                            .flex_shrink_0(),
                    ),
            );
            if expanded {
                body = body.child(self.facts(j));
            }
        } else {
            let done = state(j) == "done";
            let skipped = num(p, "skipped");
            let status = if done && skipped > 0 {
                format!("Пропущено: {skipped}")
            } else if done {
                if j["mode"] == "copy" {
                    format!("Проверено {} · Ошибок нет", size(num(p, "bytes")))
                } else {
                    format!("Готово · {}", size(num(p, "bytes")))
                }
            } else if j["archived"] == true {
                "Проверьте исходную и целевую папки".into()
            } else {
                "Уже готовые файлы оставлены на месте".into()
            };
            body = body.child(
                row()
                    .mt(px(18.))
                    .gap(px(8.))
                    .child(symbol(
                        if done {
                            glyph!("checkmark_circle")
                        } else {
                            glyph!("warning")
                        },
                        if done { c.success } else { c.muted },
                        16.,
                    ))
                    .text_color(gpui_rgb(if done { c.success } else { c.muted }))
                    .child(status),
            );
        }
        stack()
            .flex_1()
            .min_h_0()
            .child(body)
            .when(inline, |el| el.child(self.pending(j, cx)))
            .child(self.footer(j, cx))
    }
    fn attention(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let text = match state(j) {
            "conflict" => format!(
                "В папке уже есть «{}». Можно сохранить обе версии или пропустить этот объект.",
                name(&j["current"])
            ),
            "confirm" => {
                "Подтвердите перенос. Перенести выбранные объекты в папку назначения?".to_owned()
            }
            _ => j["error"]
                .as_str()
                .unwrap_or("Проверьте подключение диска и повторите попытку.")
                .to_owned(),
        };
        let mut actions = row().gap(px(4.)).flex_wrap();
        for (action, label) in [
            ("skip", "Пропустить"),
            ("keep", "Сохранить оба"),
            ("merge", "Объединить"),
            ("archive", "В историю"),
            (
                "resume",
                if state(j) == "confirm" {
                    "Перенести"
                } else {
                    "Повторить"
                },
            ),
        ] {
            if allowed(j, action) {
                actions = actions.child(self.button(
                    format!("attention-{}-{action}", j["id"]),
                    label,
                    action == "keep" || (action == "resume" && state(j) == "failed"),
                    update(j, action),
                    cx,
                ));
            }
        }
        stack()
            .flex_1()
            .min_h_0()
            .mt(px(10.))
            .gap(px(8.))
            .child(
                div()
                    .id(format!("reason-{}", j["id"]))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(text),
            )
            .child(actions.flex_shrink_0())
    }
    fn decision(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let conflict = state(j) == "conflict";
        let merge = j["canMerge"] == true;
        let (heading, explanation) = match state(j) {
            "conflict" if merge => (
                "Папка с таким именем уже есть",
                "Можно объединить содержимое или оставить папки отдельно.",
            ),
            "conflict" => (
                "Объект с таким именем уже есть",
                "Можно сохранить обе версии или пропустить файл. Оригинал останется на месте.",
            ),
            "confirm" => (
                "Подтвердите перенос",
                "Перенести выбранные объекты в папку назначения?",
            ),
            _ if j["review"] == true => (
                "Проверьте обе папки",
                j["error"].as_str().unwrap_or_default(),
            ),
            _ => (
                "Не удалось завершить передачу",
                j["error"]
                    .as_str()
                    .unwrap_or("Проверьте доступность папки и повторите попытку."),
            ),
        };
        let mut body = stack()
            .p(px(INSET))
            .flex_1()
            .min_h_0()
            .child(
                self.heading(heading)
                    .text_size(px(15.))
                    .line_height(px(21.)),
            )
            .child(
                div()
                    .id("problem")
                    .mt(px(10.))
                    .mb(px(12.))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .text_size(px(12.))
                    .text_color(gpui_rgb(c.muted))
                    .child(explanation.to_owned()),
            );
        if conflict {
            for (file, role, path) in [
                ("existing", "В папке", &j["destination"]),
                ("incoming", "Новая копия", &j["source"]),
            ] {
                let info = j["comparison"][file]
                    .as_u64()
                    .map(size)
                    .unwrap_or_else(|| name(path));
                body = body.child(
                    row()
                        .h(px(54.))
                        .flex_shrink_0()
                        .gap(px(12.))
                        .child(
                            div()
                                .w(px(40.))
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .bg(gpui_rgb(c.canvas))
                                .child(symbol(
                                    if merge {
                                        glyph!("folder")
                                    } else {
                                        glyph!("document")
                                    },
                                    c.muted,
                                    20.,
                                )),
                        )
                        .child(self.labels(name(&j["current"]), format!("{role} · {info}"))),
                );
            }
        }
        let mut footer = row()
            .bg(gpui_rgb(c.canvas))
            .border_t_1()
            .border_color(gpui_rgb(c.rule))
            .h(px(64.))
            .flex_shrink_0()
            .px(px(INSET))
            .justify_end()
            .gap(px(6.));
        let actions = [
            ("cancel", "Отмена"),
            ("skip", "Пропустить"),
            ("merge", "Объединить"),
            (
                "keep",
                if merge {
                    "Сохранить обе"
                } else {
                    "Сохранить оба"
                },
            ),
            (
                "resume",
                if state(j) == "confirm" {
                    "Перенести"
                } else {
                    "Повторить"
                },
            ),
            ("archive", "В историю"),
        ];
        for (action, label) in actions {
            if allowed(j, action) && !(conflict && action == "cancel") {
                footer = footer.child(self.button(
                    format!("{}-choose-{action}", j["id"].as_str().unwrap_or_default()),
                    label,
                    action == "keep" || (state(j) == "failed" && action == "resume"),
                    update(j, action),
                    cx,
                ));
            }
        }
        stack()
            .flex_1()
            .min_h_0()
            .bg(gpui_rgb(c.paper))
            .child(body)
            .child(footer)
    }
    fn confirmation(&self, j: &Value, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = self.theme.tokens.colors;
        let verb = if j["mode"] == "move" {
            "Остановить перенос?"
        } else {
            "Остановить копирование?"
        };
        let objects = num(&j["progress"], "completed");
        let text = if objects > 0 {
            format!(
                "Завершено объектов: {objects}. Они останутся в папке назначения. Неоконченная часть задания будет отменена."
            )
        } else {
            "Готовые объекты останутся в папке назначения. Неоконченная часть задания будет отменена.".into()
        };
        stack()
            .id("cancel-confirmation")
            .role(gpui::Role::AlertDialog)
            .aria_label(verb)
            .flex_1()
            .bg(gpui_rgb(c.paper))
            .child(
                stack()
                    .flex_1()
                    .p(px(INSET))
                    .gap(px(10.))
                    .child(self.heading(verb))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(gpui_rgb(c.muted))
                            .child(text),
                    ),
            )
            .child(
                row()
                    .bg(gpui_rgb(c.canvas))
                    .border_t_1()
                    .border_color(gpui_rgb(c.rule))
                    .h(px(64.))
                    .px(px(INSET))
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.button("stop", "Остановить", false, json!({"ui":"stop"}), cx)
                            .text_color(gpui_rgb(c.danger)),
                    )
                    .child(self.button(
                        "cancel-back",
                        if state(j) == "running" {
                            "Продолжить"
                        } else {
                            "Назад"
                        },
                        true,
                        json!({"ui":"dismiss"}),
                        cx,
                    )),
            )
    }
    fn draft_view(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.data["draft"];
        let n = d["sources"].as_array().map_or(0, Vec::len);
        let policy = self.local["policy"].as_str().unwrap_or("ask");
        let mut policies = row()
            .gap(px(4.))
            .flex_wrap()
            .child(self.caption("При совпадении:"));
        for (value, label) in [
            ("ask", "Спросить"),
            ("skip", "Пропустить"),
            ("keep_both", "Сохранить оба"),
        ] {
            policies = policies.child(self.button(
                value,
                label,
                policy == value,
                json!({"ui":"policy","value":value}),
                cx,
            ));
        }
        let mut panel = stack()
            .gap(px(10.))
            .py(px(8.))
            .child(
                row()
                    .gap(px(8.))
                    .child(symbol(
                        glyph!("folder"),
                        self.theme.tokens.colors.muted,
                        16.,
                    ))
                    .child(
                        self.labels(
                            format!("Выбрано: {n}"),
                            d["sources"][0]
                                .as_str()
                                .unwrap_or("Выберите файлы")
                                .to_owned(),
                        ),
                    )
                    .child(self.button("reset", "Сбросить", false, json!({"cmd":"reset"}), cx)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(symbol(
                        glyph!("hard_drive"),
                        self.theme.tokens.colors.muted,
                        16.,
                    ))
                    .child(
                        self.labels(
                            "Куда",
                            d["destination"]
                                .as_str()
                                .unwrap_or("Папка назначения")
                                .to_owned(),
                        ),
                    )
                    .child(self.button(
                        "destination",
                        "Выбрать",
                        false,
                        json!({"cmd":"destination"}),
                        cx,
                    )),
            )
            .child(policies);
        if n > 0 && d["destination"].is_string() {
            let mut start = row().justify_end().gap(px(8.));
            for (mode, label) in [("move", "Перенести"), ("copy", "Копировать")]
            {
                start = start.child(self.button(
                    mode,
                    label,
                    mode == "copy",
                    json!({"cmd":"submit","mode":mode,"conflict":policy}),
                    cx,
                ));
            }
            panel = panel.child(start);
        }
        panel
    }
    fn queue_row(&self, j: &Value, cx: &mut Context<Self>) -> Div {
        let id = j["id"].as_str().unwrap_or_default();
        let text = name(&j["source"]);
        let sub = format!(
            "{}  ·  {}",
            result_title(j),
            j["destination"].as_str().unwrap_or_default()
        );
        let mut main = row()
            .h(px(54.))
            .gap(px(12.))
            .child(
                div()
                    .size(px(36.))
                    .rounded(px(5.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui_rgb(self.theme.tokens.colors.canvas))
                    .child(symbol(
                        if state(j) == "done" {
                            glyph!("checkmark_circle")
                        } else {
                            glyph!("folder")
                        },
                        self.theme.tokens.colors.ink,
                        20.,
                    )),
            )
            .child(self.labels(text, sub))
            .when(state(j) != "done", |el| el.child(self.controls(j, cx)));
        {
            main = main.child(self.icon_action(
                format!("open-{id}"),
                glyph!("folder_open"),
                "Открыть папку",
                json!({"cmd":"open","id":j["id"]}),
                cx,
            ));
        }
        let mut cell = stack().child(main);
        if active(j) && matches!(state(j), "confirm" | "failed" | "conflict") {
            cell = cell.child(self.attention(j, cx).h(px(112.)).flex_none());
        }
        cell
    }
    fn speed_limits(&self, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let limit = num(&self.data, "limit");
        let caption = if limit == 0 {
            "Без ограничения".into()
        } else {
            format!("{limit} МБ/с")
        };
        let mut content = stack().child(
            row()
                .h(px(40.))
                .gap(px(5.))
                .child(self.caption("В очереди").font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .child(symbol(glyph!("top_speed"), c.muted, 16.))
                .child(self.button("limit", caption, false, json!({"ui":"limit"}), cx)),
        );
        if self.local["limit"] == true {
            let mut limits = row().gap(px(4.)).flex_wrap();
            for value in [0u64, 5, 10, 25, 50, 100, 250, 500, 1024] {
                limits = limits.child(self.button(
                    format!("speed-{value}"),
                    if value == 0 {
                        "Без лимита".into()
                    } else {
                        value.to_string()
                    },
                    value == limit,
                    json!({"cmd":"limit","value":value}),
                    cx,
                ));
            }
            content = content.child(limits);
        }

        content
    }
    fn pending(&self, current: &Value, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let c = self.theme.tokens.colors;
        let mut index = 0;
        let mut panel = self
            .panel()
            .border_t_1()
            .border_color(gpui_rgb(c.rule))
            .px(px(INSET))
            .child(self.scroll_child(&mut index, || self.speed_limits(cx)));
        let others = || jobs(&self.data).filter(|other| other["id"] != current["id"]);
        if !others().any(active) {
            panel = panel.child(self.scroll_child(&mut index, || {
                self.caption("Нет ожидающих передач").py(px(8.))
            }));
        }
        for j in others().filter(|j| active(j)) {
            panel = panel.child(self.scroll_child(&mut index, || self.queue_row(j, cx)));
        }
        panel = panel.child(self.scroll_child(&mut index, || {
            row()
                .h(px(40.))
                .child(self.caption("История").font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .child(self.icon_action(
                    "queue",
                    glyph!("list"),
                    "Все задания и история (Ctrl+Q)",
                    json!({"ui":"queue"}),
                    cx,
                ))
        }));
        for j in others().filter(|j| !active(j)) {
            panel = panel.child(self.scroll_child(&mut index, || self.queue_row(j, cx)));
        }
        panel
    }
    fn queue_view(&self, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let mut bar = row()
            .h(px(44.))
            .flex_shrink_0()
            .gap(px(5.))
            .px(px(14.))
            .border_b_1()
            .border_color(gpui_rgb(c.rule));
        for (cmd, label) in [
            ("files", "Файлы"),
            ("folder", "Папка"),
            ("paste", "Вставить"),
        ] {
            bar = bar.child(self.button(cmd, label, false, json!({"cmd":cmd}), cx));
        }
        if self.job().is_some() && !draft(&self.data) {
            bar = bar.child(div().flex_1()).child(self.icon_action(
                "collapse",
                glyph!("arrow_minimize"),
                "К передаче (Ctrl+Q)",
                json!({"ui":"queue"}),
                cx,
            ));
        }
        let mut index = 0;
        let mut content = self.panel().px(px(INSET)).py(px(12.));
        if draft(&self.data) {
            content = content.child(self.scroll_child(&mut index, || self.draft_view(cx)));
        }
        content = content.child(self.scroll_child(&mut index, || self.speed_limits(cx)));
        if following(&self.data).is_none() {
            content = content.child(self.scroll_child(&mut index, || {
                self.caption(if draft(&self.data) {
                    "Нет ожидающих передач"
                } else {
                    "Перетащите файлы сюда или нажмите Ctrl+V"
                })
                .py(px(14.))
            }));
        }
        for j in jobs(&self.data).filter(|j| active(j)) {
            content = content.child(self.scroll_child(&mut index, || self.queue_row(j, cx)));
        }
        if jobs(&self.data).any(|j| !active(j)) {
            let heading = self.scroll_child(&mut index, || {
                let mut heading = row()
                    .h(px(44.))
                    .mt(px(12.))
                    .border_t_1()
                    .border_color(gpui_rgb(c.rule))
                    .child(self.caption("История").font_weight(FontWeight::SEMIBOLD))
                    .child(div().flex_1());
                if self.local["clear"] == true {
                    heading = heading
                        .child(self.button("back", "Назад", false, json!({"ui":"dismiss"}), cx))
                        .child(
                            self.button(
                                "clear",
                                "Очистить историю",
                                false,
                                json!({"cmd":"clear"}),
                                cx,
                            )
                            .text_color(gpui_rgb(c.danger)),
                        );
                } else {
                    heading = heading.child(self.button(
                        "clear",
                        "Очистить",
                        false,
                        json!({"ui":"clear"}),
                        cx,
                    ));
                }
                heading
            });
            content = content.child(heading);
            for j in jobs(&self.data).filter(|j| !active(j)) {
                content = content.child(self.scroll_child(&mut index, || self.queue_row(j, cx)));
            }
        }
        stack()
            .flex_1()
            .min_h_0()
            .bg(gpui_rgb(c.paper))
            .child(bar)
            .child(content)
    }
    pub(crate) fn draw(&mut self, shell: Div, _: &mut Window, cx: &mut Context<Self>) -> Div {
        let c = self.theme.tokens.colors;
        let mut frame = shell
            .text_size(px(13.))
            .font_family(if cfg!(windows) {
                "Segoe UI Variable"
            } else {
                "Inter"
            })
            .line_height(px(18.))
            .child(self.chrome())
            .on_drop(cx.listener(|this, files: &gpui::ExternalPaths, _, cx| {
                if !this.local["cancel"].is_string() {
                    (this.send)(json!({"cmd":"drop","paths":files.paths()}));
                    cx.notify()
                }
            }));
        if let Some(j) =
            jobs(&self.data).find(|j| j["id"] == self.local["cancel"] && allowed(j, "cancel"))
        {
            return frame.child(self.confirmation(j, cx));
        }
        if let Some(msg) = self.data["message"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "Задание добавлено в очередь")
        {
            frame = frame.child(
                row()
                    .h(px(32.))
                    .gap(px(6.))
                    .px(px(INSET))
                    .bg(gpui_rgb(c.warning_fill))
                    .child(symbol(glyph!("warning"), c.warning, 16.))
                    .child(div().truncate().child(msg.to_owned())),
            );
        }
        if let Some(j) = self.job()
            && self.local["queue"] != true
            && !draft(&self.data)
        {
            if self.needs_input() {
                return frame.child(self.decision(j, cx));
            }
            return frame.child(self.transfer(j, cx));
        }
        frame.child(self.queue_view(cx))
    }
}
