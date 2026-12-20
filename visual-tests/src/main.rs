//! Render Flow's actual Rust/GPUI presentation, with synthetic worker events.
//! No transfer, clipboard access, IPC or shell registration takes place.
#[path = "../../vendor/native-desktop/mod.rs"]
mod desktop;
#[path = "../../src/presentation.rs"]
mod presentation;
use gpui::{HeadlessAppContext, prelude::*, px, size};
use serde_json::json;
use std::sync::Arc;

fn main() {
    let out = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "flow-frames".into());
    std::fs::create_dir_all(&out).unwrap();
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Inter")),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    for theme in ["light", "dark"] {
        for (case, height) in [
            ("compact", 231.),
            ("details", 394.),
            ("paused", 394.),
            ("conflict", 348.),
            ("error", 248.),
            ("merge", 348.),
            ("queue", 606.),
            ("manager", 546.),
            ("cold-manager", 546.),
            ("cancel", 248.),
            ("done", 231.),
            ("long", 394.),
            ("confirm", 248.),
        ] {
            let width = if matches!(case, "cancel" | "conflict" | "error" | "merge" | "confirm") {
                440.
            } else {
                552.
            };
            if case == "cold-manager" {
                assert_eq!(presentation::starting_size(true), (width, height));
            }
            let handle = app
                .open_window(size(px(width), px(height)), |w, cx| {
                    cx.new(|cx| fixture(case, height, theme, w, cx))
                })
                .unwrap();
            app.run_until_parked();
            app.update_window(handle.into(), |_, w, cx| {
                w.refresh();
                let _ = w.draw(cx);
            })
            .unwrap();
            let image = app.capture_screenshot(handle.into()).unwrap();
            assert!(image.width() >= width as u32 && image.height() >= height as u32);
            image
                .save(out.join(format!("flow-{theme}-{case}.png")))
                .unwrap();
            // Exercise the real primary click targets after capturing their resting state.
            let expected = match case {
                "compact" => Some((71., 209., "details")),
                "details" => Some((490., 372., "inline_queue")),
                "paused" => Some((511., 78., "cancel")),
                _ => None,
            };
            if let Some((x, y, key)) = expected {
                use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point};
                let position = point(px(x), px(y));
                let button = MouseButton::Left;
                for input in [
                    PlatformInput::MouseDown(MouseDownEvent {
                        button,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    PlatformInput::MouseUp(MouseUpEvent {
                        button,
                        position,
                        modifiers: Default::default(),
                        click_count: 1,
                    }),
                ] {
                    app.update_window(handle.into(), |_, w, cx| {
                        w.dispatch_event(input, cx);
                    })
                    .unwrap();
                    app.run_until_parked();
                }
                app.update_window(handle.into(), |view, _, cx| {
                    let desktop = view.downcast::<desktop::Desktop>().ok().unwrap();
                    let value = &desktop.read(cx).local[key];
                    assert!(
                        value == true || value == "first",
                        "{case} click did not set {key}: {value}"
                    );
                })
                .unwrap();
            }
            app.update_window(handle.into(), |_, w, _| w.remove_window())
                .unwrap();
            app.run_until_parked();
        }
    }
}

fn fixture(
    case: &str,
    height: f32,
    theme: &str,
    w: &mut gpui::Window,
    cx: &mut gpui::Context<desktop::Desktop>,
) -> desktop::Desktop {
    let mut v = desktop::Desktop::new(
        "",
        Box::new(|_| {
            let (_, rx) = async_channel::bounded(1);
            (
                Box::new(|_| panic!("Capture must not dispatch transfer commands.")),
                rx,
            )
        }),
        case == "cold-manager",
        w,
        cx,
    );
    let mut j = json!({"id":"first","mode":"copy","source":"C:\\Фото\\Алтай, июнь","destination":"Архив (E:)",
                    "progress":{"bytes":9021000000u64,"total":13265000000u64,"state":"running","completed":87},
                    "current":"DSC_0487.RAW","files":128,"copied":87,"speed":101082726,"archived":false});
    // The input fixture follows the approved reference trace: bytes copied and bytes/s.
    // No paths or sampled points are embedded in the application.
    let history: Vec<[u64; 2]> = serde_json::from_str(include_str!("trace.json")).unwrap();
    let mut jobs = vec![];
    match case {
        "done" => {
            j["progress"]["state"] = json!("done");
            j["progress"]["bytes"] = j["progress"]["total"].clone();
            j["copied"] = json!(128);
        }
        "paused" => {
            j["progress"]["state"] = json!("paused");
            j["speed"] = json!(0);
        }
        "conflict" => {
            j["progress"]["state"] = json!("conflict");
            j["current"] = json!("Катунь.jpg");
            j["comparison"] = json!({"incoming":14784922,"existing":13002342});
        }
        "merge" => {
            j["progress"]["state"] = json!("conflict");
            j["canMerge"] = json!(true);
            j["current"] = json!("Алтай, июнь");
        }
        "confirm" => {
            j["mode"] = json!("move");
            j["progress"]["state"] = json!("confirm");
            j["progress"]["bytes"] = json!(0);
            j["progress"]["total"] = json!(0);
        }
        "error" => {
            j["progress"]["state"] = json!("failed");
            j["error"] = json!(
                "Подключите диск и повторите попытку. Flow проверит уже скопированную часть."
            );
        }
        "long" => {
            j["source"] = json!("Очень длинное название папки, часть названия должна быть скрыта");
            j["destination"] =
                json!("Вторая папка с очень длинным названием для хранения полезных документов");
            j["current"] = json!(
                "Копия документа с очень длинным названием и большим количеством подписей и примечаний (21).pdf"
            );
        }
        "queue" | "manager" | "cold-manager" => {
            let mut b = j.clone();
            b["id"] = json!("second");
            b["progress"]["state"] = json!("queued");
            b["source"] = json!("Видео с дрона");
            jobs.push(b);
            let mut c = j.clone();
            c["id"] = json!("third");
            c["source"] = json!("Маршруты");
            c["files"] = json!(12);
            c["progress"]["state"] = json!("done");
            jobs.push(c);
        }
        _ => {}
    }
    jobs.insert(0, j);
    if case != "cold-manager" {
        v.local["shown"] = json!("first");
    }
    v.local["history"] = json!(history);
    v.receive(
        json!({"core":{"theme":theme},"apps":jobs,"draft":{"sources":[]},"path":true}),
        w,
        cx,
    );
    v.sync_theme(w, cx);
    v.local["elapsed"] = json!(88_000);
    if case == "cold-manager" {
        assert!(
            v.local["queue"] == true,
            "startup snapshot replaced the explicit queue view"
        );
    }
    if matches!(case, "details" | "paused" | "long") {
        v.act(json!({"ui":"details"}), w, cx);
    }
    if case == "cancel" {
        v.act(
            json!({"cmd":"update","action":"cancel","id":"first"}),
            w,
            cx,
        );
    }
    if case == "queue" {
        v.act(json!({"ui":"details"}), w, cx);
        v.act(json!({"ui":"inline_queue"}), w, cx);
    }
    if case == "manager" {
        let mut world = v.data.clone();
        world["showQueue"] = json!(true);
        v.receive(world, w, cx);
        assert!(
            v.local["queue"] == true,
            "external activation needs to open queue"
        );
    }
    assert_eq!(
        v.local["layout"][0].as_f64(),
        Some(height as f64),
        "unexpected layout for {case}"
    );
    v
}
