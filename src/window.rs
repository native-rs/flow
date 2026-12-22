use super::*;
use crate::desktop;
use native_bridge::instance::SingleInstance;
use serde_json::Value;
use std::{
    ptr::{null, null_mut},
    sync::mpsc,
    time::Duration,
};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};
pub fn run(queue: Queue, show_queue: bool) -> Result<(), Box<dyn std::error::Error>> {
    // A one-way activation flag from a secondary instance to the open window.
    // Cold starts carry their mode directly through window creation instead.
    let activation = queue.0.join("show-queue");
    let _guard = match SingleInstance::acquire(&ID[7..]) {
        Ok(g) => g,
        Err(native_bridge::instance::InstanceError::AlreadyRunning) => {
            if show_queue {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&activation)?;
            }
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
    // The UI owns the named instance mutex. The transfer owns a different lock;
    // a reopened window must not recover or interrupt somebody else's active job.
    let owns_queue = match runner.try_lock().map_err(std::io::Error::from) {
        Ok(()) => {
            queue.recover()?;
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
        Err(e) => return Err(e.into()),
    };
    let ui_closed = Arc::new(AtomicBool::new(false));
    let end = ui_closed.clone();
    let closed = ui_closed.clone();
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || -> std::io::Result<()> {
        if !owns_queue {
            loop {
                match runner.try_lock().map_err(std::io::Error::from) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        // Somebody is still finishing in the background. A second
                        // closed window should not sit around waiting for that job.
                        if end.load(Ordering::Acquire)
                            && !worker_queue.list()?.iter().any(|j| j.state == "queued")
                            && std::fs::read_dir(worker_queue.0.join("control"))?
                                .next()
                                .is_none()
                        {
                            return Ok(());
                        }
                        std::thread::sleep(Duration::from_millis(220));
                    }
                    Err(e) => return Err(e),
                }
            }
            worker_queue.recover()?;
        }
        let _lock = runner;
        let process_stop = AtomicBool::new(false); // The window close is not cancellation.
        loop {
            let progressed = match worker_queue.step(&process_stop) {
                Ok(progressed) => progressed,
                Err(e) if end.load(Ordering::Acquire) => return Err(e),
                Err(_) => {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            if !progressed {
                if end.load(Ordering::Acquire) {
                    // Clear a completed Current task even when no UI is polling.
                    worker_queue.publish_current(&worker_queue.list()?, &mut None)?;
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(220));
            }
        }
    });
    desktop::open(
        "native. / Flow",
        crate::presentation::starting_size(show_queue),
        (430., 228.),
        false,
        "",
        show_queue,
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
                    let show_queue = std::fs::remove_file(&activation).is_ok();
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
                    let views = jobs
                        .iter()
                        .filter(|j| !j.terminal())
                        .chain(jobs.iter().rev().filter(|j| j.terminal()).take(100))
                        .map(|job| transfer_snapshot(job, &last))
                        .collect::<Vec<_>>();
                    if checked.elapsed() >= Duration::from_secs(1) {
                        checked = std::time::Instant::now();
                        let next = native_contracts::core::preferences(ID);

                        core = next;
                    }
                    let payload = serde_json::json!({"core":core,"apps":views,"path":path_enabled,"draft":draft,"limit":queue.limit(),"message":message,"showQueue":show_queue});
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
    ui_closed.store(true, Ordering::Release);
    drop(_guard); // A new launch can open a fresh window while this process drains.
    worker
        .join()
        .map_err(|_| std::io::Error::other("transfer worker panicked"))??;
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
            Command::Reset => {
                if let Some(id) = &self.offer {
                    q.dismiss_offer(id)?;
                }
                *self = Self::default();
            }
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
                if let Some(id) = &self.offer {
                    q.submit_offer(id, spec)?;
                } else {
                    q.submit(uid(), spec)?;
                }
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

/// Resolve the two file sizes once per conflict on the snapshot producer.
/// Avoid repeatedly touching a disconnected or slow disk on each UI tick.
fn transfer_snapshot(job: &native_flow::Job, previous: &Value) -> Value {
    let source = job
        .spec
        .sources
        .get(job.cursor)
        .or_else(|| job.spec.sources.first());
    let comparison = if job.state == "conflict" {
        previous["apps"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|j| j["id"] == job.id && j["cursor"] == job.cursor && j["comparison"].is_object())
            .map(|j| j["comparison"].clone())
            .or_else(|| {
                source.and_then(|src| {
                    let existing = job.spec.destination.join(src.file_name()?);
                    let length = |p: &std::path::Path| {
                        std::fs::symlink_metadata(p)
                            .ok()
                            .filter(|m| m.is_file())
                            .map(|m| m.len())
                    };
                    Some(serde_json::json!({"incoming":length(src),"existing":length(&existing)}))
                })
            })
    } else {
        None
    };
    serde_json::json!({
        "id":job.id, "mode":job.spec.mode, "source":source,
        "comparison":comparison, "cursor":job.cursor,
        "count":job.spec.sources.len(), "destination":job.spec.destination,
        "sender":job.spec.sender, "canMerge":job.can_merge, "review":job.review,
        "archived":job.archived, "progress":job.progress(), "current":job.current,
        "error":job.message, "created":job.created, "speed":job.speed,
        "files":job.files, "copied":job.copied
    })
}
