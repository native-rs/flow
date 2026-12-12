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
        (404., 208.),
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
                "sender":j.spec.sender,"canMerge":j.can_merge,"review":j.review,"archived":j.archived,"progress":j.progress(),"current":j.current,"error":j.message,"created":j.created,"speed":j.speed,"files":j.files}))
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

use native_ui::{Icon, gpui_kit::gpui_rgb};
fn line() -> Div {
    div().flex().flex_wrap().gap(px(5.)).items_center()
}
fn mb(value: &Value) -> String {
    format!("{:.1}", value.as_u64().unwrap_or(0) as f64 / 1048576.)
}
impl Desktop {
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
                    gpui::size(px(440.), px(255.))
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
            "v" if ctrl => (self.send)(json!({"cmd":"paste"})),
            "m" if ctrl => self.act(json!({"ui":"mini"}), w, cx),
            "escape" if self.local["mini"] == true => self.act(json!({"ui":"mini"}), w, cx),
            "escape" => self.local["clear"] = json!(false),
            _ => {}
        }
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
        head = head.child(self.button(
            "mini",
            if mini {
                "Развернуть"
            } else {
                "Мини"
            },
            mini,
            json!({"ui":"mini"}),
            cx,
        ));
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
        shell
            .on_drop(cx.listener(|this, files: &gpui::ExternalPaths, w, cx| {
                if this.local["mini"] == true {
                    this.act(json!({"ui":"mini"}), w, cx)
                }
                (this.send)(json!({"cmd":"drop","paths":files.paths()}));
            }))
            .child(head)
            .child(pane)
            .child(self.theme.status_bar(
                self.data["message"].as_str().unwrap_or("").to_string(),
                "Ctrl+M",
            ))
    }
}
