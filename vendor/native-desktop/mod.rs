//! GPUI host shared by native. desktop clients. Workers publish state over Rust channels.
//! No network, disk IO, process launching or timers in render().
#![allow(dead_code)]
use gpui::{prelude::*, *};
use native_ui::{
    ButtonKind, Interaction, Material, Profile,
    gpui_kit::{InputEvent, InputState, NativeTheme, dip, gpui_rgb, init},
};
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};

pub type SendAction = Box<dyn Fn(Value)>;
pub type Updates = async_channel::Receiver<Value>;
pub type Start = Box<dyn FnOnce(usize) -> (SendAction, Updates)>;
pub struct Desktop {
    pub theme: NativeTheme,
    pub data: Value,
    pub previews: std::collections::BTreeMap<u64, std::sync::Arc<Image>>,
    pub local: Value,
    pub query: Entity<InputState>,
    pub scroll: ScrollHandle,
    pub focus: FocusHandle,
    pub(crate) keyboard: crate::presentation::Keyboard,
    pub selected: usize,
    pub page: String,
    pub search: String,
    pub theme_name: String,
    pub send: SendAction,
    pub hwnd: usize,
    _subscriptions: Vec<Subscription>,
}
fn app_accent(text: &str) -> native_ui::Accent {
    Profile::from_stored_for(text, "flow").accent
}

fn profile(theme: &str, accent: native_ui::Accent) -> Profile {
    // The local mode and opaque panel stay in charge. The shared appearance only owns the accent.
    Profile {
        mode: theme.parse().unwrap_or_default(),
        accent,
        material: Material::Solid,
        ..Profile::DEFAULT
    }
}

fn palette(theme: &str, accent: native_ui::Accent, w: &Window) -> NativeTheme {
    let system_dark = matches!(
        w.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    NativeTheme::resolve(profile(theme, accent), system_dark)
}

impl Desktop {
    pub(crate) fn new(
        placeholder: &'static str,
        start: Start,
        initial_queue: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(windows)]
        let hwnd = match HasWindowHandle::window_handle(w)
            .expect("native window handle")
            .as_raw()
        {
            RawWindowHandle::Win32(win) => win.hwnd.get() as usize,
            _ => unreachable!(),
        };
        #[cfg(not(windows))]
        let hwnd = 0;
        let theme = palette("system", app_accent(&native_ui::look()), w);
        cx.set_global(theme);
        let query = cx.new(|cx| InputState::new(placeholder, cx));
        let focus = cx.focus_handle();
        if placeholder.is_empty() {
            w.focus(&focus, cx);
        } else {
            query.update(cx, |v, cx| v.focus(w, cx));
        }
        let owner_window = Window::window_handle(w);
        let owner = cx.entity().downgrade();
        let subscriptions = vec![
            // Queue and graph are window commands, not commands of the
            // transport button that may vanish as the transfer completes.
            cx.intercept_keystrokes(move |event, w, cx| {
                let key = &event.keystroke;
                let modifiers = key.modifiers;
                if Window::window_handle(w) == owner_window
                    && modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.shift
                    && matches!(key.key.as_str(), "m" | "q")
                    && owner
                        .update(cx, |this, cx| this.window_shortcut(&key.key, w, cx))
                        .is_ok_and(|handled| handled)
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }),
            cx.subscribe_in(&query, w, |this, q, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::Change) {
                    this.search = q.read(cx).value().to_string();
                    this.selected = 0;
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    this.act(json!({"ui":"search"}), w, cx);
                } else {
                    this.act(json!({"ui":"enter"}), w, cx);
                }
                cx.notify()
            }),
            cx.observe_window_appearance(w, |this, w, cx| {
                this.sync_theme(w, cx);
            }),
            cx.observe_window_activation(w, |this, w, cx| {
                if w.is_window_active() {
                    this.apply_accent(app_accent(&native_ui::look()), w, cx);
                }
            }),
            // A transfer can finish while its Pause/Resume control holds focus.
            // Keep window shortcuts and the next Tab on the surviving root.
            cx.on_focus_lost(w, |this, w, cx| {
                let target = w
                    .focus_lost_restore_target(cx)
                    .filter(|handle| this.can_restore_focus(handle))
                    .unwrap_or_else(|| this.focus.clone());
                w.focus(&target, cx);
            }),
        ];
        let (send, events) = start(hwnd);
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(update) = events.recv().await {
                if view
                    .update_in(cx, |this, w, cx| {
                        this.receive(update, w, cx);
                        this.sync_theme(w, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            previews: Default::default(),
            theme,
            hwnd,
            query,
            focus,
            keyboard: crate::presentation::Keyboard::new(cx),
            send,
            selected: 0,
            page: "main".into(),
            search: String::new(),
            scroll: ScrollHandle::new(),
            theme_name: "system".into(),
            data: json!({}),
            local: json!({"queue":initial_queue}),
            _subscriptions: subscriptions,
        }
    }
    pub fn sync_theme(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.apply_accent(self.theme.profile.accent, w, cx);
    }

    fn apply_accent(&mut self, accent: native_ui::Accent, w: &mut Window, cx: &mut Context<Self>) {
        let t = palette(&self.theme_name, accent, w);
        if t.scheme != self.theme.scheme || t.profile != self.theme.profile {
            self.theme = t;
            cx.set_global(t);
        }
        cx.notify()
    }
    pub fn reset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.search.clear();
        self.selected = 0;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.query.update(cx, |v, cx| {
            v.set_value("", w, cx);
            v.focus(w, cx);
        });
    }
    pub fn select(&mut self, len: usize, step: isize) {
        if len == 0 {
            self.selected = 0;
            return;
        }
        self.selected = (self.selected as isize + step).rem_euclid(len as isize) as usize;
        self.scroll.scroll_to_item(self.selected);
    }
    pub fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        primary: bool,
        action: Value,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let role = if primary {
            ButtonKind::Primary
        } else {
            ButtonKind::Quiet
        };
        let hovered = self.theme.tokens.button(
            role,
            Interaction {
                hovered: true,
                ..Default::default()
            },
        );
        let label = label.into();
        let id = id.into();
        let theme = self.theme.tokens;
        let style = theme.button(role, Interaction::default());
        let element = div()
            .h(dip(theme.metrics.button_height))
            // Retain the proven compact Flow fit, which uses gap_md rather
            // than the general-purpose SDK Button's wider gap_lg.
            .px(dip(theme.metrics.gap_md))
            .rounded(dip(theme.metrics.control_radius))
            .bg(gpui_rgb(style.fill))
            .text_color(gpui_rgb(style.text))
            .when_some(style.border, |el, border| {
                el.border_1().border_color(gpui_rgb(border))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(label.clone())
            .id(id.clone())
            .flex_shrink_0()
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(gpui_rgb(hovered.fill)));
        self.pressable(element, id, label, role, action, cx)
    }
    pub fn caption(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(12.))
            .text_color(gpui_rgb(self.theme.tokens.colors.muted))
            .truncate()
            .child(text.into())
    }
    pub fn heading(&self, text: impl Into<SharedString>) -> Div {
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(16.))
            .child(text.into())
    }
    pub fn panel(&self) -> Stateful<Div> {
        div()
            .id("scroll")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(gpui_rgb(self.theme.tokens.colors.paper))
            .overflow_y_scroll()
            .p(px(8.))
    }
    pub fn item(&self) -> Div {
        div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(8.))
            .py(px(8.))
            .px(px(10.))
            .border_b_1()
            .border_color(gpui_rgb(self.theme.tokens.colors.rule))
    }
    pub fn labels(&self, title: impl Into<SharedString>, text: impl Into<SharedString>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(3.))
            .child(div().truncate().child(title.into()))
            .child(self.caption(text))
    }
    pub fn row(
        &self,
        id: impl Into<SharedString>,
        chosen: bool,
        action: Value,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let c = self.theme.tokens.colors;
        let hover = if chosen { c.selected } else { c.hover };
        div()
            .id(id.into())
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(6.))
            .when(chosen, |s| s.bg(gpui_rgb(c.selected)))
            .cursor_pointer()
            .hover(move |s| s.bg(gpui_rgb(hover)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.act(action.clone(), w, cx);
                cx.notify();
            }))
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens;
        let shell = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui_rgb(t.colors.canvas))
            .text_color(gpui_rgb(t.colors.ink))
            .font_family(t.typography.family)
            .text_size(dip(t.typography.body_size))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.modifiers.control
                    && e.keystroke.key == "f"
                    && this.page != "no-search"
                    && this.page != "settings"
                    && this.page != "core"
                {
                    this.query.update(cx, |q, cx| {
                        q.focus(w, cx);
                        q.select_all(w, cx);
                    });
                } else {
                    this.key(e, w, cx);
                }
                cx.notify();
            }));
        self.keyboard.begin_frame();
        let frame = self.draw(shell, w, cx);
        self.keyboard.end_frame();
        frame
    }
}
pub fn open(
    name: &'static str,
    dimensions: (f32, f32),
    minimum: (f32, f32),
    popup: bool,
    placeholder: &'static str,
    initial_queue: bool,
    start: Start,
) {
    gpui_platform::application().run(move |cx| {
        // Use the SDK input and bind its actions once. Linking a private
        // text_input alongside SDK native-ui registers GPUI actions twice.
        init(profile("system", app_accent(&native_ui::look())), cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            titlebar: (!popup).then(|| TitlebarOptions {
                title: Some(name.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            kind: if popup {
                WindowKind::PopUp
            } else {
                WindowKind::Normal
            },
            show: !popup,
            focus: !popup,
            is_resizable: !popup,
            is_minimizable: !popup,
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(dimensions.0), px(dimensions.1)),
                cx,
            ))),
            window_min_size: Some(size(px(minimum.0), px(minimum.1))),
            ..Default::default()
        };
        let opened = cx.open_window(options, move |w, cx| {
            cx.new(|cx| Desktop::new(placeholder, start, initial_queue, w, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(handle) => {
                if !popup {
                    cx.update(|app| {
                        let _ = handle.update(app, |_, w, _| w.activate_window());
                    });
                }
            }
            Err(err) => {
                eprintln!("Failed to create {name}: {err:#}");
                cx.update(|app| app.quit());
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod shared_accent_tests {
    use super::{Material, app_accent, profile};
    use native_ui::{Accent, ThemeMode};

    #[test]
    fn only_our_application_accent_changes_light_and_dark_render_tokens() {
        let own = app_accent("accent.other=orange\n");
        assert_eq!(own, Accent::Green);
        let custom = app_accent("accent.flow=teal\naccent.other=berry\n");
        assert_eq!(custom, Accent::Teal);
        let before = profile("dark", own);
        let after = profile("dark", custom);
        assert_eq!(after.mode, ThemeMode::Dark);
        assert_eq!(after.material, Material::Solid);
        for dark in [true, false] {
            let mode = if dark { "dark" } else { "light" };
            let a = profile(mode, own).theme(dark).colors;
            let b = profile(mode, custom).theme(dark).colors;
            assert_ne!(a.action, b.action);
            assert_ne!(a.selected, b.selected);
            assert_eq!(a.paper, b.paper);
        }
        assert_eq!(before.density, after.density);
    }
}
