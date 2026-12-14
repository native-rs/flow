use super::*;
use gpui::{
    App, Context, Div, ExternalPaths, IntoElement, KeyDownEvent, Render, SharedString, Window, div,
    prelude::*, px,
};
use native_bridge::instance::SingleInstance;
use native_contracts::{ConflictPolicy, TransferMode};
use native_flow::{Spec, uid};
use native_ui::{
    Icon, Profile, ThemeMode,
    gpui_kit::{
        Button, Empty, Frame, NativeTheme, Progress, Scroll, WindowSpec, dip, gpui_rgb, gpui_rgba,
        icon_in, init, open_window,
    },
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};

type SendAction = Arc<dyn Fn(Value) + Send + Sync>;

pub fn run(queue: Queue) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = match SingleInstance::acquire(&ID[7..]) {
        Ok(g) => g,
        Err(native_bridge::instance::InstanceError::AlreadyRunning) => {
            unsafe {
                let old = FindWindowW(null(), w!("native. / Flow"));
                if !old.is_null() {
                    if IsIconic(old) != 0 {
                        ShowWindow(old, SW_RESTORE);
                    }
                    SetForegroundWindow(old);
                }
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let runner = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(queue.0.join("worker.lock"))?;
    runner.try_lock()?;
    queue.recover()?;
    let stop = Arc::new(AtomicBool::new(false));
    let end = stop.clone();
    let closed = stop.clone();
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || {
        let _lock = runner;
        while !end.load(Ordering::Relaxed) {
            match worker_queue.step(&end) {
                Ok(true) => continue,
                Ok(false) => std::thread::sleep(Duration::from_millis(220)),
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    });

    let (send, events) = mpsc::sync_channel::<Command>(32);
    let (publish, updates) = async_channel::bounded::<Value>(8);
    std::thread::spawn(move || {
        let mut draft = Draft::default();
        let mut last = Value::Null;
        let mut current = None;
        let mut core = native_contracts::core::preferences(ID);
        let mut checked = std::time::Instant::now();
        let mut message = String::new();
        while !closed.load(Ordering::Relaxed) {
            let mut changed = false;
            match events.recv_timeout(Duration::from_millis(270)) {
                Ok(cmd) => {
                    changed = true;
                    message = draft.perform(&queue, cmd).unwrap_or_else(|e| e.to_string());
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if draft.offer.is_none() && draft.sources.is_empty() && draft.destination.is_none() {
                match queue.next_offer() {
                    Ok(Some(offer)) => {
                        message.clear();
                        draft = Draft {
                            offer: Some(offer.id),
                            sources: offer.sources,
                            destination: offer.destination,
                        };
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => message = e.to_string(),
                }
            }
            let jobs = match queue.list() {
                Ok(j) => j,
                Err(e) => {
                    message = e.to_string();
                    vec![]
                }
            };
            let _ = queue.publish_current(&jobs, &mut current);
            let path_enabled = native_contracts::runtime::Catalog::current().is_ok_and(|c| {
                c.enabled(ID) && c.resolve("native.path", Some("path.folder.open")).is_ok()
            });
            let views = jobs
                .iter()
                .filter(|j| !j.terminal())
                .chain(jobs.iter().rev().filter(|j| j.terminal()).take(100))
                .map(|j| {
                    serde_json::json!({
                        "id": j.id,
                        "mode": j.spec.mode,
                        "source": j.spec.sources.first(),
                        "count": j.spec.sources.len(),
                        "destination": j.spec.destination,
                        "sender": j.spec.sender,
                        "canMerge": j.can_merge,
                        "review": j.review,
                        "archived": j.archived,
                        "progress": j.progress(),
                        "current": j.current,
                        "error": j.message,
                        "created": j.created,
                        "speed": j.speed,
                        "files": j.files,
                        "copied": j.copied,
                    })
                })
                .collect::<Vec<_>>();
            if checked.elapsed() >= Duration::from_secs(1) {
                checked = std::time::Instant::now();
                core = native_contracts::core::preferences(ID);
            }
            let payload = serde_json::json!({
                "core": core,
                "apps": views,
                "path": path_enabled,
                "draft": draft,
                "limit": queue.limit(),
                "message": message,
            });
            if !changed && last == payload {
                continue;
            }
            if publish.send_blocking(payload.clone()).is_err() {
                break;
            }
            last = payload;
        }
    });
    let _ = send.try_send(Command::Refresh);
    let action: SendAction = Arc::new(move |v| {
        if let Ok(cmd) = serde_json::from_value::<Command>(v) {
            let _ = send.try_send(cmd);
        }
    });

    gpui_platform::application().run(move |cx: &mut App| {
        init(Profile::DEFAULT, cx);
        open_window(
            WindowSpec::new("native. / Flow", 810., 560.).min_size(404., 208.),
            cx,
            move |window, cx| FlowView::new(action.clone(), updates.clone(), window, cx),
        );
    });

    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Refresh,
    Drop {
        paths: Vec<PathBuf>,
    },
    Files,
    Folder,
    Paste,
    Destination,
    Reset,
    Clear,
    Open {
        id: String,
    },
    Limit {
        value: u64,
    },
    Update {
        id: String,
        action: String,
    },
    Submit {
        mode: TransferMode,
        conflict: ConflictPolicy,
    },
}

#[derive(Default, Serialize)]
struct Draft {
    offer: Option<String>,
    sources: Vec<PathBuf>,
    destination: Option<PathBuf>,
}

impl Draft {
    fn perform(&mut self, q: &Queue, cmd: Command) -> io::Result<String> {
        match cmd {
            Command::Refresh => {}
            Command::Drop { paths } => {
                if paths.is_empty() || paths.len() > 4096 {
                    return Err(io::Error::other("Проверьте выбранные файлы"));
                }
                if self.sources.is_empty() {
                    self.sources = paths;
                } else {
                    q.offer(paths, None)?;
                }
            }
            Command::Reset => *self = Self::default(),
            Command::Clear => q.clear_history()?,
            Command::Open { id } => {
                let folder = q.read(&id)?.spec.destination;
                if !folder.is_dir() {
                    return Err(io::ErrorKind::NotFound.into());
                }
                use native_contracts::{
                    Action,
                    runtime::{Catalog, request},
                };
                if let Ok(c) = Catalog::current()
                    && c.enabled(ID)
                    && let Ok(req) = request(
                        ID,
                        Action::OpenFolder {
                            folder: folder.to_string_lossy().into_owned(),
                        },
                    )
                    && c.dispatch(&req).is_ok()
                {
                    return Ok(String::new());
                }
                let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
                let _child = std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
                    .arg(folder)
                    .spawn()?;
            }
            Command::Files => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Выберите файлы")
                    .pick_files()
                {
                    self.sources = files;
                }
            }
            Command::Folder => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Что передать")
                    .pick_folders()
                {
                    self.sources = files;
                }
            }
            Command::Paste => self.sources = clipboard_files()?,
            Command::Destination => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Папка назначения")
                    .pick_folder()
                {
                    self.destination = Some(path);
                }
            }
            Command::Limit { value } => q.set_limit(value)?,
            Command::Update { id, action } => q.control(&id, &action)?,
            Command::Submit { mode, conflict } => {
                let spec = Spec {
                    mode,
                    conflict,
                    sources: self.sources.clone(),
                    destination: self
                        .destination
                        .clone()
                        .ok_or_else(|| io::Error::other("Выберите папку назначения"))?,
                    sender: ID.into(),
                };
                q.submit(uid(), spec)?;
                *self = Self::default();
                return Ok("Задание добавлено в очередь".into());
            }
        }
        Ok(String::new())
    }
}

pub(super) fn clipboard_files() -> io::Result<Vec<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            Ole::CF_HDROP,
        },
        UI::Shell::DragQueryFileW,
    };
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _guard = Guard;
        let h = GetClipboardData(CF_HDROP as u32);
        if h.is_null() {
            return Err(io::Error::other(
                "Скопируйте файлы или папки в буфер обмена",
            ));
        }
        let count = DragQueryFileW(h, u32::MAX, null_mut(), 0);
        if !(1..=4096).contains(&count) {
            return Err(io::Error::other("Выберите от 1 до 4096 объектов"));
        }
        let mut paths = Vec::new();
        for index in 0..count {
            let size = DragQueryFileW(h, index, null_mut(), 0);
            if !(1..=32767).contains(&size) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut data = vec![0; size as usize + 1];
            if DragQueryFileW(h, index, data.as_mut_ptr(), size + 1) != size {
                return Err(io::ErrorKind::InvalidData.into());
            }
            paths.push(PathBuf::from(OsString::from_wide(&data[..size as usize])));
        }
        Ok(paths)
    }
}

const GRAPH_SAMPLES: usize = 64;

fn active(job: &Value) -> bool {
    job["archived"] != true
        && !matches!(
            job["progress"]["state"].as_str(),
            Some("done" | "cancelled") | None
        )
}

fn shown(data: &Value) -> Option<&Value> {
    let jobs = || {
        data["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|j| active(j))
    };
    jobs()
        .find(|j| j["progress"]["state"] == "running")
        .or_else(|| jobs().next())
}

fn folder(path: &Value) -> String {
    let path = std::path::Path::new(path.as_str().unwrap_or(""));
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn mb(value: &Value) -> String {
    format!("{:.1}", value.as_u64().unwrap_or(0) as f64 / 1048576.)
}

fn share(job: &Value) -> f64 {
    let total = job["progress"]["total"].as_f64().unwrap_or(0.);
    if job["progress"]["state"] == "done" {
        1.
    } else if total > 0. {
        (job["progress"]["bytes"].as_f64().unwrap_or(0.) / total).clamp(0., 1.)
    } else {
        0.
    }
}

fn now() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64() * 1000.
}

fn animated() -> bool {
    let mut on = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0);
    }
    on != 0
}

fn hwnd_of(window: &Window) -> Option<isize> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn set_topmost(window: &Window, topmost: bool) {
    if let Some(hwnd) = hwnd_of(window) {
        unsafe {
            SetWindowPos(
                hwnd as _,
                if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn theme_mode(name: &str) -> ThemeMode {
    match name {
        "light" => ThemeMode::Light,
        "dark" => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

struct FlowView {
    send: SendAction,
    data: Value,
    mini: bool,
    saved_size: (f32, f32),
    policy: String,
    confirm_clear: bool,
    shown_id: String,
    speeds: Vec<u64>,
    was: f64,
    to: f64,
    tick: Option<f64>,
    span: f64,
    slid: bool,
    applied_theme: String,
}

impl FlowView {
    fn new(
        send: SendAction,
        updates: async_channel::Receiver<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                let ok = this.update_in(cx, |view, w, cx| {
                    view.receive(update, w, cx);
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            send,
            data: Value::Null,
            mini: false,
            saved_size: (810., 560.),
            policy: "ask".into(),
            confirm_clear: false,
            shown_id: String::new(),
            speeds: Vec::new(),
            was: 0.,
            to: 0.,
            tick: None,
            span: 1.,
            slid: false,
            applied_theme: String::new(),
        }
    }

    fn motion(&self) -> (f32, f64) {
        let Some(tick) = self.tick else {
            return (1., 0.);
        };
        let step = if animated() {
            ((now() - tick) / self.span).clamp(0., 1.)
        } else {
            1.
        };
        (step as f32, self.was + (self.to - self.was) * step)
    }

    fn set_mini(&mut self, mini: bool, window: &mut Window) {
        if self.mini == mini {
            return;
        }
        if mini {
            self.saved_size = (
                f32::from(window.bounds().size.width),
                f32::from(window.bounds().size.height),
            );
        }
        self.mini = mini;
        let (w, h) = if mini { (440., 212.) } else { self.saved_size };
        window.resize(gpui::size(px(w), px(h)));
        set_topmost(window, mini);
    }

    fn receive(&mut self, update: Value, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = update.get("flowOnly") {
            self.data["flow"] = f.clone();
            return;
        }
        let mode_name = update["core"]["theme"]
            .as_str()
            .unwrap_or("system")
            .to_string();
        if mode_name != self.applied_theme {
            self.applied_theme = mode_name.clone();
            NativeTheme::set_profile(
                Profile {
                    mode: theme_mode(&mode_name),
                    ..Profile::DEFAULT
                },
                cx,
            );
        }
        if update["draft"]["offer"].is_string()
            && self.data["draft"]["offer"] != update["draft"]["offer"]
            && self.mini
        {
            self.set_mini(false, window);
        }
        let next_shown = shown(&update).cloned().unwrap_or_default();
        if let Some(next_id) = next_shown["id"].as_str()
            && self.shown_id != next_id
        {
            self.shown_id = next_id.to_owned();
            self.speeds.clear();
            self.was = 0.;
            self.to = 0.;
            let known = self.data["apps"]
                .as_array()
                .is_some_and(|jobs| jobs.iter().any(|j| j["id"].as_str() == Some(next_id)));
            if !known
                && !self.mini
                && update["draft"]["sources"]
                    .as_array()
                    .is_none_or(Vec::is_empty)
            {
                self.set_mini(true, window);
            }
        }
        let followed = update["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|j| j["id"].as_str() == Some(self.shown_id.as_str()));
        if let Some(j) = followed {
            let running = j["progress"]["state"] == "running";
            let to = share(j);
            if running || to != self.to {
                let (was, at) = (self.motion().1, now());
                let span = at - self.tick.unwrap_or(at);
                self.was = was;
                self.to = to;
                self.span = span.clamp(120., 1000.);
                self.tick = Some(at);
                self.slid = running;
            }
            if running {
                native_flow::compact::push_sample(
                    &mut self.speeds,
                    j["speed"].as_u64().unwrap_or(0),
                    GRAPH_SAMPLES + 1,
                );
            }
        }
        self.data = update;
    }

    fn handle_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = e.keystroke.modifiers.control;
        match e.keystroke.key.as_str() {
            "v" if ctrl => {
                if self.mini {
                    self.set_mini(false, window);
                }
                (self.send)(json!({"cmd": "paste"}));
                cx.notify();
            }
            "m" if ctrl => {
                self.set_mini(!self.mini, window);
                cx.notify();
            }
            "escape" if self.mini => {
                self.set_mini(false, window);
                cx.notify();
            }
            "escape" => {
                self.confirm_clear = false;
                cx.notify();
            }
            _ => {}
        }
    }

    fn graph(&self, id: &str, share: f32, live: bool, label: String, cx: &App) -> Div {
        let t = NativeTheme::get(cx).tokens;
        let c = t.colors;
        let ty = t.typography;
        let m = t.metrics;
        let own = self.shown_id == id;
        let speeds = if own { self.speeds.clone() } else { Vec::new() };
        let ink = if live { c.action } else { c.muted };
        let (line_color, fill_color) = (gpui_rgb(ink), gpui_rgba(ink, 0x26));
        let (step, eased) = if own { self.motion() } else { (1., 0.) };
        let share = if own {
            eased as f32
        } else {
            share.clamp(0., 1.)
        };
        let slide = if self.slid { step } else { 1. };
        let full = speeds.len() > GRAPH_SAMPLES;
        let curve = gpui::canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if step < 1. {
                    window.request_animation_frame();
                }
                let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let points: Vec<gpui::Point<gpui::Pixels>> =
                    native_flow::compact::curve(&speeds, slide, full, w * share, h)
                        .into_iter()
                        .map(|(px_, py)| gpui::point(px(x + px_), px(y + py)))
                        .collect();
                if points.is_empty() {
                    return;
                }
                let trace = |path: &mut gpui::PathBuilder| {
                    for pair in points[1..].windows(2) {
                        let mid =
                            gpui::point((pair[0].x + pair[1].x) / 2., (pair[0].y + pair[1].y) / 2.);
                        path.curve_to(mid, pair[0]);
                    }
                    path.line_to(points[points.len() - 1]);
                };
                let mut area = gpui::PathBuilder::fill();
                area.move_to(gpui::point(px(x), px(y + h)));
                area.line_to(points[0]);
                trace(&mut area);
                area.line_to(gpui::point(px(x + w * share), px(y + h)));
                area.close();
                if let Ok(area) = area.build() {
                    window.paint_path(area, fill_color);
                }
                let mut stroke = gpui::PathBuilder::stroke(px(1.5));
                stroke.move_to(points[0]);
                trace(&mut stroke);
                if let Ok(stroke) = stroke.build() {
                    window.paint_path(stroke, line_color);
                }
            },
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .h(px(56.))
            .rounded(dip(m.control_radius))
            .overflow_hidden()
            .bg(gpui_rgb(c.panel))
            .border_1()
            .border_color(gpui_rgb(c.rule))
            .child(curve)
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(8.))
                    .text_size(dip(ty.secondary_size))
                    .text_color(gpui_rgb(c.muted))
                    .child(label),
            )
    }

    fn cmd_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        primary: bool,
        payload: Value,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut btn =
            Button::new(id.into(), label.into()).on_click(cx.listener(move |this, _, _, cx| {
                this.confirm_clear = false;
                (this.send)(payload.clone());
                cx.notify();
            }));
        if primary {
            btn = btn.primary();
        }
        btn
    }

    fn render_compact(&self, cx: &mut Context<Self>) -> Div {
        use native_flow::compact::{left, plural, size};
        let t = NativeTheme::get(cx).tokens;
        let c = t.colors;
        let m = t.metrics;
        let ty = t.typography;

        let jobs: Vec<&Value> = self.data["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|j| active(j))
            .collect();
        let more = Button::new("more", "Подробнее").on_click(cx.listener(|this, _, window, cx| {
            this.set_mini(false, window);
            cx.notify();
        }));

        let mut view = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .p(dip(m.gap_lg))
            .gap(dip(m.gap_sm));

        let Some(j) = shown(&self.data) else {
            let last = self.data["apps"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|j| !active(j));
            let mut foot = div()
                .flex()
                .items_center()
                .gap(dip(m.gap_sm))
                .child(div().flex_1());
            view = match last {
                Some(j) => {
                    let files = j["files"].as_u64().unwrap_or(0);
                    let done = j["progress"]["state"] == "done";
                    let verb = match (done, j["mode"] == "move") {
                        (false, _) => "Отменено",
                        (true, true) => "Перенесено",
                        (true, false) => "Скопировано",
                    };
                    let title = if done && files > 0 {
                        format!(
                            "{verb}: {files} {}",
                            plural(files, ["файл", "файла", "файлов"])
                        )
                    } else {
                        verb.to_owned()
                    };
                    if done {
                        let open_label = if self.data["path"] == true {
                            "Открыть в Path"
                        } else {
                            "Открыть папку"
                        };
                        foot = foot.child(self.cmd_button(
                            "open-last",
                            open_label,
                            true,
                            json!({"cmd": "open", "id": j["id"]}),
                            cx,
                        ));
                    }
                    let ratio = j["progress"]["bytes"].as_f64().unwrap_or(0.)
                        / j["progress"]["total"].as_f64().unwrap_or(1.).max(1.);
                    let total = j["progress"]["total"].as_u64().unwrap_or(0);
                    let id = j["id"].as_str().unwrap_or("");
                    view.child(
                        div()
                            .text_size(dip(ty.heading_size))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(gpui_rgb(c.ink))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(dip(ty.secondary_size))
                            .text_color(gpui_rgb(c.muted))
                            .truncate()
                            .child(format!(
                                "{}  →  {}",
                                folder(&j["source"]),
                                folder(&j["destination"])
                            )),
                    )
                    .child(self.graph(
                        id,
                        if done { 1. } else { ratio as f32 },
                        done,
                        String::new(),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(dip(ty.secondary_size))
                            .text_color(gpui_rgb(c.muted))
                            .child(if done {
                                format!("Готово · {}", size(total))
                            } else {
                                match j["progress"]["bytes"].as_u64().unwrap_or(0) {
                                    0 => "Ничего не скопировано".into(),
                                    bytes => format!("Скопировано {}", size(bytes)),
                                }
                            }),
                    )
                }
                None => view
                    .child(
                        div()
                            .text_size(dip(ty.heading_size))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(gpui_rgb(c.ink))
                            .child("Передач нет"),
                    )
                    .child(
                        div()
                            .text_size(dip(ty.secondary_size))
                            .text_color(gpui_rgb(c.muted))
                            .child("Перетащите файлы в окно или вставьте их   Ctrl+V"),
                    ),
            };
            return view.child(div().flex_1()).child(foot.child(more));
        };

        let id = j["id"].as_str().unwrap_or("");
        let p = &j["progress"];
        let state = p["state"].as_str().unwrap_or("");
        let (bytes, total) = (
            p["bytes"].as_u64().unwrap_or(0),
            p["total"].as_u64().unwrap_or(0),
        );
        let speed = j["speed"].as_u64().unwrap_or(0);
        let files = j["files"].as_u64().unwrap_or(0);
        let done = j["copied"].as_u64().unwrap_or(0);
        let ratio = if total == 0 {
            0.
        } else {
            (bytes as f64 / total as f64).clamp(0., 1.)
        };
        let moving = j["mode"] == "move";
        let title = match state {
            "scanning" => "Подготовка".to_owned(),
            "queued" => "В очереди".to_owned(),
            "paused" => "Пауза".to_owned(),
            "conflict" => "Имя занято".to_owned(),
            "confirm" => "Копия проверена".to_owned(),
            "verifying" => "Проверка копии".to_owned(),
            "finishing" => "Завершение".to_owned(),
            "failed" => "Требуется проверка".to_owned(),
            _ if files > 0 => format!(
                "{} {files} {}",
                if moving {
                    "Перенос"
                } else {
                    "Копирование"
                },
                plural(files, ["файла", "файлов", "файлов"])
            ),
            _ if moving => "Перенос".to_owned(),
            _ => "Копирование".to_owned(),
        };
        let route = format!("{}  →  {}", folder(&j["source"]), folder(&j["destination"]));
        let detail = match state {
            "running" | "paused" | "verifying" => left(
                files.saturating_sub(done),
                total.saturating_sub(bytes),
                speed,
            ),
            "scanning" | "queued" | "finishing" => String::new(),
            _ => j["error"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or(j["current"].as_str())
                .unwrap_or("")
                .to_owned(),
        };

        let graph = self.graph(
            id,
            ratio as f32,
            state == "running",
            if state == "running" {
                format!("{}/с", size(speed))
            } else {
                String::new()
            },
            cx,
        );

        let mut commands = div().flex().flex_wrap().items_center().gap(dip(m.gap_sm));
        for (action, label, allowed) in [
            (
                "pause",
                "Пауза",
                matches!(state, "queued" | "scanning" | "running" | "verifying"),
            ),
            (
                "resume",
                if state == "confirm" {
                    "Удалить исходники"
                } else {
                    "Продолжить"
                },
                j["review"] != true && matches!(state, "confirm" | "failed" | "paused"),
            ),
            ("skip", "Пропустить", state == "conflict"),
            ("keep", "Оставить оба", state == "conflict"),
            (
                "merge",
                "Объединить",
                state == "conflict" && j["canMerge"] == true,
            ),
            (
                "cancel",
                "Отменить",
                j["review"] != true && state != "finishing",
            ),
        ] {
            if allowed {
                commands = commands.child(self.cmd_button(
                    format!("{id}-{action}"),
                    label,
                    false,
                    json!({"cmd": "update", "id": id, "action": action}),
                    cx,
                ));
            }
        }
        if jobs.len() > 1 {
            let waiting = jobs.len() as u64 - 1;
            commands = commands.child(
                div()
                    .text_size(dip(ty.secondary_size))
                    .text_color(gpui_rgb(c.muted))
                    .child(format!("и ещё {waiting} в очереди")),
            );
        }

        view.child(
            div()
                .flex()
                .items_baseline()
                .gap(dip(m.gap_sm))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(dip(ty.heading_size))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui_rgb(c.ink))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(dip(ty.heading_size))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui_rgb(c.ink))
                        .child(format!("{:.0} %", ratio * 100.)),
                ),
        )
        .child(
            div()
                .text_size(dip(ty.secondary_size))
                .text_color(gpui_rgb(c.muted))
                .truncate()
                .child(route),
        )
        .child(graph)
        .child(
            div()
                .text_size(dip(ty.secondary_size))
                .text_color(gpui_rgb(c.muted))
                .truncate()
                .child(detail),
        )
        .child(div().flex_1())
        .child(commands.child(div().flex_1()).child(more))
    }

    fn render_full(&self, cx: &mut Context<Self>) -> Div {
        let t = NativeTheme::get(cx).tokens;
        let c = t.colors;
        let m = t.metrics;
        let ty = t.typography;

        let draft = &self.data["draft"];
        let n = draft["sources"].as_array().map_or(0, Vec::len);
        let limit = self.data["limit"].as_u64().unwrap_or_default();

        let toolbar = div()
            .flex()
            .items_center()
            .gap(dip(m.gap_sm))
            .px(dip(m.gap_lg))
            .py(dip(m.gap_sm))
            .border_b_1()
            .border_color(gpui_rgb(c.rule))
            .child(self.cmd_button("files", "Файлы", false, json!({"cmd": "files"}), cx))
            .child(self.cmd_button("folder", "Папка", false, json!({"cmd": "folder"}), cx))
            .child(self.cmd_button("paste", "Вставить", false, json!({"cmd": "paste"}), cx))
            .child(div().flex_1())
            .child(Button::new("mini", "Компактно").on_click(cx.listener(
                |this, _, window, cx| {
                    this.set_mini(true, window);
                    cx.notify();
                },
            )));

        let mut draft_box = div()
            .flex()
            .flex_col()
            .gap(dip(m.gap_sm))
            .px(dip(m.gap_lg))
            .py(dip(m.gap_md))
            .border_b_1()
            .border_color(gpui_rgb(c.rule));

        if n > 0 || draft["destination"].is_string() {
            let src_detail = draft["sources"][0]
                .as_str()
                .unwrap_or("Выберите файлы")
                .to_owned();
            let dst_detail = draft["destination"]
                .as_str()
                .unwrap_or("Папка назначения")
                .to_owned();
            draft_box = draft_box
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(dip(m.gap_sm))
                        .child(icon_in(Icon::Folder, c.muted, cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(dip(ty.body_size))
                                        .text_color(gpui_rgb(c.ink))
                                        .child(format!("Выбрано · {n}")),
                                )
                                .child(
                                    div()
                                        .text_size(dip(ty.secondary_size))
                                        .text_color(gpui_rgb(c.muted))
                                        .truncate()
                                        .child(src_detail),
                                ),
                        )
                        .child(self.cmd_button(
                            "reset",
                            "Сбросить",
                            false,
                            json!({"cmd": "reset"}),
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(dip(m.gap_sm))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(dip(ty.body_size))
                                        .text_color(gpui_rgb(c.ink))
                                        .child("Куда"),
                                )
                                .child(
                                    div()
                                        .text_size(dip(ty.secondary_size))
                                        .text_color(gpui_rgb(c.muted))
                                        .truncate()
                                        .child(dst_detail),
                                ),
                        )
                        .child(self.cmd_button(
                            "dest",
                            "Выбрать",
                            false,
                            json!({"cmd": "destination"}),
                            cx,
                        )),
                );

            let mut ops = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(dip(m.gap_sm))
                .child(
                    div()
                        .text_size(dip(ty.secondary_size))
                        .text_color(gpui_rgb(c.muted))
                        .child("При совпадении"),
                );
            for (id, label) in [
                ("ask", "Спросить"),
                ("skip", "Пропустить"),
                ("keep_both", "Оба"),
            ] {
                let active_policy = self.policy == id;
                let id_str = id.to_owned();
                let mut b = Button::new(format!("policy-{id}"), label).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.policy = id_str.clone();
                        cx.notify();
                    },
                ));
                if active_policy {
                    b = b.primary();
                }
                ops = ops.child(b);
            }
            if n > 0 && draft["destination"].is_string() {
                let policy = self.policy.clone();
                for (mode, label) in [("copy", "Копировать"), ("move", "Перенести")]
                {
                    ops = ops.child(self.cmd_button(
                        mode,
                        label,
                        mode == "copy",
                        json!({"cmd": "submit", "mode": mode, "conflict": policy}),
                        cx,
                    ));
                }
            }
            draft_box = draft_box.child(ops);
        } else {
            draft_box = draft_box.child(
                div()
                    .text_size(dip(ty.secondary_size))
                    .text_color(gpui_rgb(c.muted))
                    .child("Перетащите файлы сюда или вставьте их из буфера   Ctrl+V"),
            );
        }

        let mut speeds = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(dip(m.gap_xs))
            .child(
                div()
                    .text_size(dip(ty.secondary_size))
                    .text_color(gpui_rgb(c.muted))
                    .mr(dip(m.gap_xs))
                    .child("МиБ/с"),
            );
        for value in [0, 5, 10, 25, 50, 100, 250, 500, 1024] {
            let label = if value == 0 {
                "Без лимита".to_owned()
            } else {
                value.to_string()
            };
            speeds = speeds.child(self.cmd_button(
                format!("speed-{value}"),
                label,
                value == limit,
                json!({"cmd": "limit", "value": value}),
                cx,
            ));
        }
        draft_box = draft_box.child(speeds);

        let mut list = div().flex().flex_col();
        let mut count = 0usize;
        let mut history = false;
        for j in self.data["apps"].as_array().into_iter().flatten() {
            let id = j["id"].as_str().unwrap_or("");
            let p = &j["progress"];
            let state = p["state"].as_str().unwrap_or("");
            let complete = j["archived"] == true || matches!(state, "done" | "cancelled");
            if complete && !history {
                history = true;
                let mut header = div()
                    .flex()
                    .items_center()
                    .gap(dip(m.gap_sm))
                    .px(dip(m.gap_lg))
                    .py(dip(m.gap_sm))
                    .border_b_1()
                    .border_color(gpui_rgb(c.rule))
                    .child(
                        div()
                            .flex_1()
                            .text_size(dip(ty.secondary_size))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(gpui_rgb(c.muted))
                            .child("История"),
                    );
                if self.confirm_clear {
                    header = header
                        .child(Button::new("dismiss", "Назад").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.confirm_clear = false;
                                cx.notify();
                            },
                        )))
                        .child(
                            Button::new("clear-confirm", "Очистить историю")
                                .destructive()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_clear = false;
                                    (this.send)(json!({"cmd": "clear"}));
                                    cx.notify();
                                })),
                        );
                } else {
                    header = header.child(Button::new("clear", "Очистить").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.confirm_clear = true;
                            cx.notify();
                        },
                    )));
                }
                list = list.child(header);
            }
            count += 1;
            let title = match state {
                "running" => "Передача",
                "queued" => "В очереди",
                "paused" => "Пауза",
                "cancelled" => "Отменено",
                "done" => "Готово",
                "conflict" => "Имя занято",
                "confirm" => "Копия проверена",
                "verifying" => "Проверка",
                "scanning" => "Подготовка",
                "finishing" => "Завершение",
                _ => "Требуется проверка",
            };
            let frac = (p["bytes"].as_f64().unwrap_or(0.)
                / p["total"].as_f64().unwrap_or(1.).max(1.))
            .clamp(0., 1.) as f32;
            let mode = if j["mode"] == "move" {
                "Перенос"
            } else {
                "Копирование"
            };
            let mut block = div()
                .flex()
                .flex_col()
                .gap(dip(m.gap_xs))
                .px(dip(m.gap_lg))
                .py(dip(m.gap_md))
                .border_b_1()
                .border_color(gpui_rgb(c.rule))
                .child(
                    div()
                        .text_size(dip(ty.body_size))
                        .text_color(gpui_rgb(c.ink))
                        .child(format!(
                            "{mode} · {title}   {} / {} МиБ   {} МиБ/с",
                            mb(&p["bytes"]),
                            mb(&p["total"]),
                            mb(&j["speed"])
                        )),
                )
                .child(
                    div()
                        .text_size(dip(ty.secondary_size))
                        .text_color(gpui_rgb(c.muted))
                        .truncate()
                        .child(format!(
                            "{}  →  {}",
                            j["source"].as_str().unwrap_or(""),
                            j["destination"].as_str().unwrap_or("")
                        )),
                );
            if !complete {
                block = block.child(Progress::new(Some(frac)));
                for k in ["current", "error"] {
                    if let Some(s) = j[k].as_str().filter(|s| !s.is_empty()) {
                        block = block.child(
                            div()
                                .text_size(dip(ty.secondary_size))
                                .text_color(if k == "error" {
                                    gpui_rgb(c.danger)
                                } else {
                                    gpui_rgb(c.muted)
                                })
                                .truncate()
                                .child(s.to_owned()),
                        );
                    }
                }
            }
            let mut cmds = div().flex().flex_wrap().items_center().gap(dip(m.gap_xs));
            for (action, label, allowed) in [
                (
                    "pause",
                    "Пауза",
                    matches!(state, "queued" | "scanning" | "running" | "verifying"),
                ),
                (
                    "resume",
                    if state == "confirm" {
                        "Удалить исходники"
                    } else {
                        "Продолжить"
                    },
                    j["review"] != true && matches!(state, "confirm" | "failed" | "paused"),
                ),
                ("skip", "Пропустить", state == "conflict"),
                ("keep", "Оставить оба", state == "conflict"),
                (
                    "merge",
                    "Объединить",
                    state == "conflict" && j["canMerge"] == true,
                ),
                (
                    "archive",
                    "В историю",
                    state == "failed" && j["review"] == true,
                ),
                (
                    "cancel",
                    "Отменить",
                    j["review"] != true && state != "finishing",
                ),
            ] {
                if allowed && !complete {
                    cmds = cmds.child(self.cmd_button(
                        format!("{id}-{action}"),
                        label,
                        false,
                        json!({"cmd": "update", "id": id, "action": action}),
                        cx,
                    ));
                }
            }
            let open_label = if self.data["path"] == true {
                "В Path"
            } else {
                "В папку"
            };
            cmds = cmds.child(self.cmd_button(
                format!("open-{id}"),
                open_label,
                false,
                json!({"cmd": "open", "id": id}),
                cx,
            ));
            list = list.child(block.child(cmds));
        }

        let body: Div = if count == 0 {
            div().flex_1().min_h_0().child(Empty::new("Очередь пуста"))
        } else {
            div()
                .flex_1()
                .min_h_0()
                .child(Scroll::new("flow-queue").child(list))
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(draft_box)
            .child(body)
    }
}

impl Render for FlowView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on_key = cx.listener(Self::handle_key);
        let on_drop = cx.listener(|this, files: &ExternalPaths, window, cx| {
            if this.mini {
                this.set_mini(false, window);
            }
            (this.send)(json!({"cmd": "drop", "paths": files.paths()}));
            cx.notify();
        });
        let content = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_drop(on_drop)
            .child(if self.mini {
                self.render_compact(cx)
            } else {
                self.render_full(cx)
            });

        let mut frame = Frame::new("Flow").content(content).on_key(on_key);
        if !self.mini {
            let msg = self.data["message"].as_str().unwrap_or("").to_owned();
            frame = frame.status(msg, "Ctrl+M");
        }
        frame
    }
}
