//! GPUI host shared by native. desktop clients. Workers publish state over Rust channels.
//! No network, disk IO, process launching or timers in render().
#![allow(dead_code)]
pub mod input;
use gpui::{prelude::*, *};
use input::{InputEvent, InputState};
use native_ui::{
    Button, ColorScheme, Icon, Interaction,
    gpui_kit::{NativeTheme, gpui_rgb},
};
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
    pub selected: usize,
    pub page: String,
    pub search: String,
    pub theme_name: String,
    pub send: SendAction,
    pub hwnd: usize,
    name: &'static str,
    caption: bool,
    _subscriptions: Vec<Subscription>,
}
fn palette(theme: &str, w: &Window) -> NativeTheme {
    let dark = match theme {
        "dark" => true,
        "light" => false,
        _ => matches!(
            w.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    NativeTheme::new(if dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    })
}
const CAPTION_HEIGHT: f32 = 32.;
impl Desktop {
    /// The window's own title bar, as in Path: the mark, the name and thin caption buttons. Windows
    /// does the dragging, snapping and the buttons' actions through the control areas.
    fn caption_bar(&self, w: &Window) -> Div {
        let c = self.theme.tokens.colors;
        let m = self.theme.tokens.metrics;
        let button = |id: &'static str, icon: Icon, area: WindowControlArea, close: bool| {
            let ink = if close { c.action_text } else { c.ink };
            let (hover, pressed) = if close {
                (gpui_rgb(c.danger), gpui_rgb(c.danger_pressed))
            } else {
                (gpui_rgb(c.hover), gpui_rgb(c.pressed))
            };
            div()
                .id(id)
                .w(px(46.))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .occlude()
                .window_control_area(area)
                .hover(move |s| s.bg(hover).text_color(gpui_rgb(ink)))
                .active(move |s| s.bg(pressed))
                .child(self.theme.icon(icon).text_size(px(10.)))
        };
        let size = if w.is_maximized() {
            Icon::WindowRestore
        } else {
            Icon::WindowMaximize
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(CAPTION_HEIGHT))
            .text_color(gpui_rgb(c.ink))
            .font_family(self.theme.tokens.typography.family)
            .flex()
            .items_center()
            .child(
                div()
                    .id("caption-drag")
                    .flex_1()
                    .h_full()
                    .pl(px(f32::from(m.gap_md)))
                    .flex()
                    .items_center()
                    .gap(px(f32::from(m.gap_sm)))
                    .window_control_area(WindowControlArea::Drag)
                    .child(self.theme.mark(14.))
                    .child(div().text_size(px(12.)).child(self.name)),
            )
            .child(button(
                "caption-min",
                Icon::WindowMinimize,
                WindowControlArea::Min,
                false,
            ))
            .child(button("caption-max", size, WindowControlArea::Max, false))
            .child(button(
                "caption-close",
                Icon::WindowClose,
                WindowControlArea::Close,
                true,
            ))
    }
    fn new(
        name: &'static str,
        caption: bool,
        placeholder: &'static str,
        start: Start,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hwnd = match HasWindowHandle::window_handle(w)
            .expect("native window handle")
            .as_raw()
        {
            RawWindowHandle::Win32(win) => win.hwnd.get() as usize,
            _ => unreachable!(),
        };
        let theme = palette("system", w);
        cx.set_global(theme);
        let query = cx.new(|cx| InputState::new(placeholder, cx));
        let focus = cx.focus_handle();
        if placeholder.is_empty() {
            w.focus(&focus, cx);
        } else {
            query.update(cx, |v, cx| v.focus(w, cx));
        }
        let subscriptions = vec![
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
            name,
            caption,
            query,
            focus,
            send,
            selected: 0,
            page: "main".into(),
            search: String::new(),
            scroll: ScrollHandle::new(),
            theme_name: "system".into(),
            data: json!({}),
            local: json!({}),
            _subscriptions: subscriptions,
        }
    }
    pub fn sync_theme(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let t = palette(&self.theme_name, w);
        if t.scheme != self.theme.scheme {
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
    pub fn filter(&self) -> Div {
        let c = self.theme.tokens.colors;
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h(px(32.))
            .items_center()
            .pl(px(10.))
            .rounded(px(6.))
            .bg(gpui_rgb(c.paper))
            .border_1()
            .border_color(gpui_rgb(c.edge))
            .child(self.theme.icon(Icon::Search))
            .child(self.query.clone())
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
            Button::Primary
        } else {
            Button::Quiet
        };
        let hovered = self.theme.tokens.button(
            role,
            Interaction {
                hovered: true,
                ..Default::default()
            },
        );
        self.theme
            .button(role, Interaction::default(), label)
            .id(id.into())
            .flex_shrink_0()
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(gpui_rgb(hovered.fill)))
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.act(action.clone(), w, cx);
                cx.notify();
            }))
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
        let mut shell = self.theme.window_surface();
        if !translucent() {
            shell = shell.bg(gpui_rgb(self.theme.tokens.colors.canvas));
        }
        // The shell keeps the whole window, so what the application hangs on it (dropped files,
        // keys) works over the title bar too. The title bar is painted after the application's
        // content, so a dialog that covers the shell leaves the window's own buttons usable.
        let caption = self.caption.then(|| self.caption_bar(w));
        if caption.is_some() {
            shell = shell.pt(px(CAPTION_HEIGHT));
        }
        let shell = shell.track_focus(&self.focus).on_key_down(cx.listener(
            |this, e: &KeyDownEvent, w, cx| {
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
            },
        ));
        div()
            .size_full()
            .relative()
            .child(self.draw(shell, w, cx))
            .children(caption)
    }
}
/// Whether the window sits on Mica: Windows has the material (11 22H2 and later) and its
/// "Transparency effects" switch is on. Otherwise the canvas is opaque, as in Path.
fn translucent() -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    fn read(root: HKEY, key: &str, name: &str, kind: u32, out: &mut [u16; 16]) -> bool {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut len = 32u32;
        unsafe {
            RegGetValueW(
                root,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                kind,
                std::ptr::null_mut(),
                out.as_mut_ptr().cast(),
                &mut len,
            ) == 0
        }
    }
    *ON.get_or_init(|| {
        let mut build = [0u16; 16];
        let mut effects = [0u16; 16];
        let has_mica = read(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
            RRF_RT_REG_SZ,
            &mut build,
        ) && String::from_utf16_lossy(&build)
            .trim_end_matches('\0')
            .parse::<u32>()
            .is_ok_and(|n| n >= 22621);
        let effects_off = read(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
            RRF_RT_REG_DWORD,
            &mut effects,
        ) && effects[0] == 0
            && effects[1] == 0;
        has_mica && !effects_off
    })
}
pub fn open(
    name: &'static str,
    dimensions: (f32, f32),
    minimum: (f32, f32),
    popup: bool,
    placeholder: &'static str,
    start: Start,
) {
    gpui_platform::application().run(move |cx| {
        input::bind_keys(cx);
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
            // The canvas is a tint over Mica, as in Path.
            window_background: if translucent() {
                WindowBackgroundAppearance::MicaAltBackdrop
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        };
        let opened = cx.open_window(options, move |w, cx| {
            cx.new(|cx| {
                let short = name.rsplit(" / ").next().unwrap_or(name);
                Desktop::new(short, !popup, placeholder, start, w, cx)
            })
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
