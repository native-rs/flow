use super::*;
use crate::desktop::{self, Desktop};
use gpui::{Context, Div, IntoElement, KeyDownEvent, Window, div, prelude::*, px};
use native_bridge::instance::SingleInstance;
use serde_json::{Value, json};
use std::{
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};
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
    desktop::open(
        "native. / Flow",
        (810., 560.),
        (464., 324.),
        false,
        "",
        Box::new(move |target| {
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

                            message = draft
                                .perform(&queue, cmd, target)
                                .unwrap_or_else(|e| e.to_string());
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if draft.offer.is_none()
                        && draft.sources.is_empty()
                        && draft.destination.is_none()
                    {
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
                    let path_enabled =
                        native_contracts::runtime::Catalog::current().is_ok_and(|c| {
                            c.enabled(ID)
                                && c.resolve("native.path", Some("path.folder.open")).is_ok()
                        });
                    let views=jobs.iter().filter(|j|!j.terminal()).chain(jobs.iter().rev().filter(|j|j.terminal()).take(100))
                .map(|j|serde_json::json!({"id":j.id,"mode":j.spec.mode,"source":j.spec.sources.first(),"count":j.spec.sources.len(),"destination":j.spec.destination,
                "sender":j.spec.sender,"canMerge":j.can_merge,"review":j.review,"archived":j.archived,"progress":j.progress(),"current":j.current,"error":j.message,"created":j.created,"speed":j.speed,"files":j.files,"copied":j.copied}))
                .collect::<Vec<_>>();
                    if checked.elapsed() >= Duration::from_secs(1) {
                        checked = std::time::Instant::now();
                        let next = native_contracts::core::preferences(ID);

                        core = next;
                    }
                    let payload = serde_json::json!({"core":core,"apps":views,"path":path_enabled,"draft":draft,"limit":queue.limit(),"message":message});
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
            (
                Box::new(move |v| {
                    if let Ok(cmd) = serde_json::from_value::<Command>(v) {
                        let _ = send.try_send(cmd);
                    }
                }),
                updates,
            )
        }),
    );
    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
    Ok(())
}
use native_contracts::{ConflictPolicy, TransferMode};
use native_flow::{Spec, uid};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
    fn perform(&mut self, q: &Queue, cmd: Command, _target: usize) -> io::Result<String> {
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
                    self.sources = files
                }
            }
            Command::Folder => {
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("Что передать")
                    .pick_folders()
                {
                    self.sources = files
                }
            }
            Command::Paste => self.sources = clipboard_files()?,
            Command::Destination => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Папка назначения")
                    .pick_folder()
                {
                    self.destination = Some(path)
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

use native_ui::{
    Icon,
    gpui_kit::{gpui_rgb, gpui_rgba},
};
fn line() -> Div {
    div().flex().flex_wrap().gap(px(5.)).items_center()
}
struct CommandHint(&'static str, native_ui::gpui_kit::NativeTheme);

impl gpui::Render for CommandHint {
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

const GRAPH_SAMPLES: usize = 64;
fn active(job: &Value) -> bool {
    job["archived"] != true
        && !matches!(
            job["progress"]["state"].as_str(),
            Some("done" | "cancelled") | None
        )
}
/// The transfer the compact view follows: the running one, else the first that waits.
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
/// Done part of a transfer, 0 to 1.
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
/// Milliseconds since Flow started, for the graph motion.
fn now() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64() * 1000.
}
/// Windows "Animation effects" setting; off means the graph jumps straight to its new state.
fn animated() -> bool {
    let mut on = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0);
    }
    on != 0
}
impl Desktop {
    /// Where the graph motion is: 0 to 1 through the current step, and the share drawn now.
    fn motion(&self) -> (f32, f64) {
        let (Some(tick), Some(to)) = (self.local["tick"].as_f64(), self.local["to"].as_f64())
        else {
            return (1., 0.);
        };
        let step = if animated() {
            ((now() - tick) / self.local["span"].as_f64().unwrap_or(1.)).clamp(0., 1.)
        } else {
            1.
        };
        let was = self.local["was"].as_f64().unwrap_or(to);
        (step as f32, was + (to - was) * step)
    }
    pub(crate) fn receive(&mut self, update: Value, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = update.get("flowOnly") {
            self.data["flow"] = f.clone();
            return;
        }
        self.theme_name = update["core"]["theme"].as_str().unwrap_or("system").into();
        if update["draft"]["offer"].is_string()
            && self.data["draft"]["offer"] != update["draft"]["offer"]
            && self.local["mini"] == true
        {
            self.act(json!({"ui":"mini"}), w, cx);
        }
        self.page = "no-search".into();
        // The graph follows the transfer shown in the compact view.
        let shown = shown(&update).cloned().unwrap_or_default();
        // The graph stays after the transfer ends and starts over with the next one.
        if shown["id"].is_string() && self.local["shown"] != shown["id"] {
            self.local["shown"] = shown["id"].clone();
            self.local["speeds"] = json!([]);
            self.local["was"] = json!(0.);
            self.local["to"] = json!(0.);
            // A new transfer that starts on its own (from Path or the menu) opens compact;
            // falling back to one already in the queue leaves the window as it is.
            let known = self.data["apps"]
                .as_array()
                .is_some_and(|jobs| jobs.iter().any(|j| j["id"] == shown["id"]));
            if !known
                && self.local["mini"] != true
                && update["draft"]["sources"]
                    .as_array()
                    .is_none_or(Vec::is_empty)
            {
                self.act(json!({"ui":"mini"}), w, cx);
            }
        }
        let followed = update["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|j| j["id"] == self.local["shown"]);
        if let Some(j) = followed {
            let running = j["progress"]["state"] == "running";
            let to = share(j);
            if running || Some(to) != self.local["to"].as_f64() {
                // The graph eases from what is on screen now to the new state over about
                // the time between two updates, so the curve moves without steps.
                let (was, at) = (self.motion().1, now());
                let span = at - self.local["tick"].as_f64().unwrap_or(at);
                self.local["was"] = json!(was);
                self.local["to"] = json!(to);
                self.local["span"] = json!(span.clamp(120., 1000.));
                self.local["tick"] = json!(at);
                self.local["slid"] = json!(running);
            }
            if running {
                let mut speeds: Vec<u64> =
                    serde_json::from_value(self.local["speeds"].take()).unwrap_or_default();
                // One sample more than drawn: the oldest slides out while the newest slides in.
                native_flow::compact::push_sample(
                    &mut speeds,
                    j["speed"].as_u64().unwrap_or(0),
                    GRAPH_SAMPLES + 1,
                );
                self.local["speeds"] = json!(speeds);
            }
        }
        self.data = update;
    }
    pub(crate) fn act(&mut self, a: Value, w: &mut Window, _: &mut Context<Self>) {
        match a["ui"].as_str() {
            Some("mini") => {
                let mini = self.local["mini"] != true;
                self.local["mini"] = json!(mini);
                if mini {
                    self.local["size"] = json!([
                        f32::from(w.bounds().size.width),
                        f32::from(w.bounds().size.height)
                    ])
                }
                let old = &self.local["size"];
                w.resize(if mini {
                    gpui::size(px(f32::from(native_ui::desktop::FLOW_WIDTH)), px(330.))
                } else {
                    gpui::size(
                        px(old[0].as_f64().unwrap_or(810.) as f32),
                        px(old[1].as_f64().unwrap_or(560.) as f32),
                    )
                });
                unsafe {
                    SetWindowPos(
                        self.hwnd as _,
                        if mini { HWND_TOPMOST } else { HWND_NOTOPMOST },
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
            Some("policy") => self.local["policy"] = a["value"].clone(),
            Some("clear") => self.local["clear"] = json!(true),
            Some("dismiss") => self.local["clear"] = json!(false),
            None => {
                self.local["clear"] = json!(false);
                (self.send)(a)
            }
            _ => {}
        }
    }
    pub(crate) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let ctrl = e.keystroke.modifiers.control;
        match e.keystroke.key.as_str() {
            "v" if ctrl => {
                // The pasted files need a destination, which is chosen in the full window.
                if self.local["mini"] == true {
                    self.act(json!({"ui":"mini"}), w, cx)
                }
                (self.send)(json!({"cmd":"paste"}))
            }
            "m" if ctrl => self.act(json!({"ui":"mini"}), w, cx),
            "escape" if self.local["mini"] == true => self.act(json!({"ui":"mini"}), w, cx),
            "escape" => self.local["clear"] = json!(false),
            _ => {}
        }
    }
    /// The speed graph doubles as the progress bar, the way the Windows copy dialog draws it:
    /// the samples fill the box from the left up to `share`, `label` sits in its corner.
    fn graph(&self, id: &Value, share: f32, live: bool, label: String) -> Div {
        let c = self.theme.tokens.colors;
        // The samples belong to one transfer; any other is drawn as a plain fill.
        let speeds: Vec<u64> = self.local["speeds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|_| self.local["shown"] == *id)
            .filter_map(Value::as_u64)
            .collect();
        let ink = match (live, self.theme.scheme) {
            (false, _) => c.muted,
            (_, native_ui::ColorScheme::Light) => native_ui::Rgb::from_hex(0x1f6b45),
            (_, native_ui::ColorScheme::Dark) => native_ui::Rgb::from_hex(0x8fd3a8),
        };
        let rule = gpui_rgb(c.rule);
        let (line, fill) = (gpui_rgb(ink), gpui_rgba(ink, 0x26));
        let own = self.local["shown"] == *id;
        let (step, eased) = if own { self.motion() } else { (1., 0.) };
        let share = if own {
            eased as f32
        } else {
            share.clamp(0., 1.)
        };
        let slide = if self.local["slid"] == true { step } else { 1. };
        let full = speeds.len() > GRAPH_SAMPLES;
        let curve = gpui::canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if step < 1. {
                    window.request_animation_frame();
                }
                let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let mut grid = gpui::PathBuilder::stroke(px(1.));
                for col in 1..20 {
                    let gx = px(x + w * col as f32 / 20.);
                    grid.move_to(gpui::point(gx, px(y)));
                    grid.line_to(gpui::point(gx, px(y + h)));
                }
                for row in 1..4 {
                    let gy = px(y + h * row as f32 / 4.);
                    grid.move_to(gpui::point(px(x), gy));
                    grid.line_to(gpui::point(px(x + w), gy));
                }
                if let Ok(grid) = grid.build() {
                    window.paint_path(grid, rule);
                }
                let points: Vec<gpui::Point<gpui::Pixels>> =
                    native_flow::compact::curve(&speeds, slide, full, w * share, h)
                        .into_iter()
                        .map(|(px_, py)| gpui::point(px(x + px_), px(y + py)))
                        .collect();
                // Quadratic segments through the midpoints give a line without corners.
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
                    window.paint_path(area, fill);
                }
                let mut stroke = gpui::PathBuilder::stroke(px(1.5));
                stroke.move_to(points[0]);
                trace(&mut stroke);
                if let Ok(stroke) = stroke.build() {
                    window.paint_path(stroke, line);
                }
            },
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .h(px(f32::from(native_ui::desktop::FLOW_CHART_HEIGHT)))
            .border_1()
            .border_color(rule)
            .overflow_hidden()
            .bg(gpui_rgb(c.paper))
            .child(curve)
            .child(
                div()
                    .absolute()
                    .bottom(px(0.))
                    .left(px(0.))
                    .w(gpui::relative(share))
                    .h(px(3.))
                    .bg(line),
            )
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .right(px(8.))
                    .bg(gpui_rgb(c.paper))
                    .px(px(4.))
                    .child(self.caption(label).text_color(gpui_rgb(c.ink))),
            )
    }
    /// The compact view: one transfer, what is left, the speed graph.
    fn compact(&mut self, cx: &mut Context<Self>) -> Div {
        use native_flow::compact::{left, plural, size};
        let jobs: Vec<&Value> = self.data["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|j| active(j))
            .collect();
        let more = self.button("more", "Подробнее", false, json!({"ui":"mini"}), cx);
        let c = self.theme.tokens.colors;
        let mut view = div()
            .flex_1()
            .flex()
            .flex_col()
            .bg(gpui_rgb(c.paper))
            .px(px(f32::from(native_ui::desktop::FLOW_PADDING)))
            .py(px(14.))
            .gap(px(9.));
        let Some(j) = shown(&self.data) else {
            // Nothing is running: show the result of the last transfer.
            let last = self.data["apps"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|j| !active(j));
            let mut foot = line().child(div().flex_1());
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
                        foot = foot.child(self.button(
                            "open-last",
                            if self.data["path"] == true {
                                "Открыть в Path"
                            } else {
                                "Открыть папку"
                            },
                            true,
                            json!({"cmd":"open","id":j["id"]}),
                            cx,
                        ));
                    }
                    let share = j["progress"]["bytes"].as_f64().unwrap_or(0.)
                        / j["progress"]["total"].as_f64().unwrap_or(1.).max(1.);
                    let total = j["progress"]["total"].as_u64().unwrap_or(0);
                    view.child(self.heading(title))
                        .child(self.caption(format!(
                            "{}  →  {}",
                            folder(&j["source"]),
                            folder(&j["destination"]),
                        )))
                        .child(self.graph(
                            &j["id"],
                            if done { 1. } else { share as f32 },
                            done,
                            String::new(),
                        ))
                        // The line under the graph keeps its place from the running view.
                        .child(self.caption(if done {
                            format!("Готово · {}", size(total))
                        } else {
                            // A copy cancelled while it was still counting has no full size yet.
                            match j["progress"]["bytes"].as_u64().unwrap_or(0) {
                                0 => "Ничего не скопировано".into(),
                                bytes => format!("Скопировано {}", size(bytes)),
                            }
                        }))
                }
                None => view
                    .child(self.heading("Передач нет"))
                    .child(self.caption("Перетащите файлы в окно или вставьте их   Ctrl+V")),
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
        let share = if total == 0 {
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
            "running" if total > 0 => {
                let percent = (share * 100.).floor().min(99.);
                if moving {
                    format!("Перенесено {percent} %")
                } else {
                    format!("Скопировано {percent} %")
                }
            }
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
            &j["id"],
            share as f32,
            state == "running",
            if state == "running" {
                format!("{}/с", size(speed))
            } else {
                String::new()
            },
        );

        let mut commands = div().flex().items_center().gap(px(6.));
        let mut controls = div().flex().items_center().gap(px(6.));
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
                let request = json!({"cmd":"update","id":id,"action":action});
                let icon = match action {
                    "pause" => Some(Icon::Pause),
                    "resume" if state == "paused" => Some(Icon::Play),
                    "cancel" => Some(Icon::Cancel),
                    _ => None,
                };
                if let Some(icon) = icon {
                    let theme = self.theme;
                    controls = controls.child(
                        theme
                            .icon_button(Default::default(), icon)
                            .id(action)
                            .tooltip(move |_, cx| cx.new(|_| CommandHint(label, theme)).into())
                            .cursor_pointer()
                            .hover(move |d| d.bg(gpui_rgb(c.hover)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.act(request.clone(), w, cx);
                                cx.notify();
                            })),
                    );
                } else {
                    commands = commands.child(self.button(
                        format!("{id}-{action}"),
                        label,
                        false,
                        request,
                        cx,
                    ));
                }
            }
        }
        let status = if jobs.len() > 1 {
            format!("Ещё в очереди · {}", jobs.len() - 1)
        } else {
            detail
        };
        let counter = if total > 0 {
            format!("{} из {}", size(bytes), size(total))
        } else {
            size(bytes)
        };
        let current = folder(&j["current"]);
        view.child(
            div()
                .flex()
                .items_center()
                .child(self.heading(title).text_size(px(20.)).flex_1().truncate())
                .child(controls),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(self.theme.icon(Icon::Folder))
                .child(div().truncate().child(route)),
        )
        .child(graph)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().truncate().flex_1().child(current))
                .child(self.caption(counter).flex_shrink_0()),
        )
        .child(div().flex_1())
        .child(
            div()
                .border_t_1()
                .border_color(gpui_rgb(c.rule))
                .pt(px(6.))
                .flex()
                .items_center()
                .child(more)
                .child(div().flex_1())
                .child(commands)
                .child(self.caption(status)),
        )
    }
    pub(crate) fn draw(
        &mut self,
        shell: Div,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mini = self.local["mini"] == true;
        let draft = &self.data["draft"];
        let n = draft["sources"].as_array().map_or(0, Vec::len);
        let limit = self.data["limit"].as_u64().unwrap_or_default();
        let mut head = self
            .theme
            .toolbar()
            .child(self.heading("Flow"))
            .child(div().flex_1());
        if !mini {
            head = head
                .child(self.button("files", "Файлы", false, json!({"cmd":"files"}), cx))
                .child(self.button("folder", "Папка", false, json!({"cmd":"folder"}), cx))
                .child(self.button("paste", "Вставить", false, json!({"cmd":"paste"}), cx));
        }
        head = head.child(self.button("mini", "Компактно", mini, json!({"ui":"mini"}), cx));
        let shell = shell.on_drop(cx.listener(|this, files: &gpui::ExternalPaths, w, cx| {
            if this.local["mini"] == true {
                this.act(json!({"ui":"mini"}), w, cx)
            }
            (this.send)(json!({"cmd":"drop","paths":files.paths()}));
        }));
        if mini {
            return shell.child(self.compact(cx));
        }
        let mut pane = self.panel();
        if !mini {
            let mut box_ = div().px(px(10.)).py(px(8.)).flex().flex_col().gap(px(6.));
            if n > 0 || draft["destination"].is_string() {
                box_ = box_
                    .child(
                        line()
                            .child(self.theme.icon(Icon::Folder))
                            .child(
                                self.labels(
                                    format!("Выбрано · {n}"),
                                    draft["sources"][0]
                                        .as_str()
                                        .unwrap_or("Выберите файлы")
                                        .to_owned(),
                                ),
                            )
                            .child(self.button(
                                "reset",
                                "Сбросить",
                                false,
                                json!({"cmd":"reset"}),
                                cx,
                            )),
                    )
                    .child(
                        line()
                            .child(
                                self.labels(
                                    "Куда",
                                    draft["destination"]
                                        .as_str()
                                        .unwrap_or("Папка назначения")
                                        .to_owned(),
                                ),
                            )
                            .child(self.button(
                                "dest",
                                "Выбрать",
                                false,
                                json!({"cmd":"destination"}),
                                cx,
                            )),
                    );
                let policy = self.local["policy"].as_str().unwrap_or("ask");
                let mut ops = line().child(self.caption("При совпадении"));
                for (id, l) in [
                    ("ask", "Спросить"),
                    ("skip", "Пропустить"),
                    ("keep_both", "Оба"),
                ] {
                    ops = ops.child(self.button(
                        id,
                        l,
                        policy == id,
                        json!({"ui":"policy","value":id}),
                        cx,
                    ));
                }
                if n > 0 && draft["destination"].is_string() {
                    for (mode, label) in [("copy", "Копировать"), ("move", "Перенести")]
                    {
                        ops = ops.child(self.button(
                            mode,
                            label,
                            mode == "copy",
                            json!({"cmd":"submit","mode":mode,"conflict":policy}),
                            cx,
                        ))
                    }
                }
                box_ = box_.child(ops);
            } else {
                box_ = box_.child(
                    self.caption("Перетащите файлы сюда или вставьте их из буфера   Ctrl+V"),
                );
            }
            let mut speeds = line().child(self.caption("МиБ/с"));
            for value in [0, 5, 10, 25, 50, 100, 250, 500, 1024] {
                speeds = speeds.child(self.button(
                    format!("speed-{value}"),
                    if value == 0 {
                        "Без лимита".to_owned()
                    } else {
                        value.to_string()
                    },
                    value == limit,
                    json!({"cmd":"limit","value":value}),
                    cx,
                ));
            }
            pane = pane.child(box_.child(speeds));
        }
        let mut count = 0;
        let mut history = false;
        for j in self.data["apps"].as_array().into_iter().flatten() {
            let id = j["id"].as_str().unwrap_or("");
            let p = &j["progress"];
            let state = p["state"].as_str().unwrap_or("");
            let complete = j["archived"] == true || matches!(state, "done" | "cancelled");
            if complete && mini {
                continue;
            }
            if complete && !history {
                history = true;
                let mut h = self
                    .item()
                    .child(self.heading("История"))
                    .child(div().flex_1());
                if self.local["clear"] == true {
                    h = h
                        .child(self.button("dismiss", "Назад", false, json!({"ui":"dismiss"}), cx))
                        .child(self.button(
                            "clear",
                            "Очистить историю",
                            true,
                            json!({"cmd":"clear"}),
                            cx,
                        ));
                } else {
                    h = h.child(self.button("clear", "Очистить", false, json!({"ui":"clear"}), cx));
                }
                pane = pane.child(h);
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
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .p(px(10.))
                .border_b_1()
                .border_color(gpui_rgb(self.theme.tokens.colors.rule));
            let mode = if j["mode"] == "move" {
                "Перенос"
            } else {
                "Копирование"
            };
            block = block.child(self.labels(
                format!(
                    "{mode} · {title}   {} / {} МиБ   {} МиБ/с",
                    mb(&p["bytes"]),
                    mb(&p["total"]),
                    mb(&j["speed"])
                ),
                format!(
                    "{}  →  {}",
                    j["source"].as_str().unwrap_or(""),
                    j["destination"].as_str().unwrap_or("")
                ),
            ));
            if !complete {
                block = block.child(
                    div()
                        .h(px(4.))
                        .rounded_full()
                        .bg(gpui_rgb(self.theme.tokens.colors.rule))
                        .child(
                            div()
                                .rounded_full()
                                .h_full()
                                .w(gpui::relative(frac))
                                .bg(gpui_rgb(self.theme.tokens.colors.muted)),
                        ),
                );
                for k in ["current", "error"] {
                    if let Some(s) = j[k].as_str().filter(|s| !s.is_empty()) {
                        block = block.child(self.caption(s.to_owned()));
                    }
                }
            }
            let mut cmds = line();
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
                    cmds = cmds.child(self.button(
                        format!("{id}-{action}"),
                        label,
                        false,
                        json!({"cmd":"update","id":id,"action":action}),
                        cx,
                    ));
                }
            }
            pane = pane.child(block.child(cmds.child(self.button(
                format!("open-{id}"),
                if self.data["path"] == true {
                    "В Path"
                } else {
                    "В папку"
                },
                false,
                json!({"cmd":"open","id":id}),
                cx,
            ))));
        }
        if count == 0 {
            pane = pane.child(
                self.item()
                    .child(self.theme.icon(Icon::Copy))
                    .child(self.caption("Очередь пуста")),
            )
        }
        shell.child(head).child(pane).child(self.theme.status_bar(
            self.data["message"].as_str().unwrap_or("").to_string(),
            "Ctrl+M",
        ))
    }
}
