//! Exercise the real protocol executable and owner checks in an isolated profile.
//! Windows runs the installed GUI and its own worker in examples/verify.rs.
#![cfg(target_os = "linux")]
use native_bridge::host::handle;
use native_contracts::{
    Action, ConflictPolicy, Status, TransferMode, flow,
    runtime::{Catalog, request},
};
use native_flow::{Queue, uid};
use std::{fs, process::Command, sync::atomic::AtomicBool};

#[test]
fn bridge_round_trip() {
    // Changing the environment of the parent test process is unsafe in parallel suites.
    if std::env::var_os("FLOW_TEST_CHILD").is_none() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("Flow.exe");
        fs::copy(env!("CARGO_BIN_EXE_Flow"), &exe).unwrap();
        assert!(
            Command::new(exe)
                .env("LOCALAPPDATA", d.path())
                .arg("--native-register")
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "bridge_round_trip"])
                .env("FLOW_TEST_CHILD", "1")
                .env("LOCALAPPDATA", d.path())
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("Проект 01.txt");
    let dst = dir.path().join("Архив");
    fs::create_dir(&dst).unwrap();
    fs::write(&src, "Проверка передачи").unwrap();
    let q = Queue::current().unwrap();
    let c = Catalog::current().unwrap();
    // Two initial slashes form a valid network-style path on the wire and
    // resolve to the same temporary local file on Linux.
    let id = uid();
    let submit = request(
        "native.path",
        Action::TransferSubmit {
            mode: TransferMode::Copy,
            operation_id: id.clone(),
            conflict: ConflictPolicy::Ask,
            sources: vec![format!("/{}", src.display())],
            destination: format!("/{}", dst.display()),
        },
    )
    .unwrap();
    c.set_enabled("native.flow", false).unwrap();
    assert_eq!(handle(&c, &submit).status, Status::Denied);
    assert!(q.list().unwrap().is_empty());
    c.set_enabled("native.flow", true).unwrap();
    for _ in 0..2 {
        let ack = handle(&c, &submit);
        assert_eq!(ack.status, Status::Accepted);
        assert_eq!(ack.request_id, submit.request_id);
    }
    assert_eq!(q.list().unwrap().len(), 1);
    let cancel = request(
        "native.clip",
        Action::TransferCancel {
            operation_id: id.clone(),
        },
    )
    .unwrap();
    assert_eq!(handle(&c, &cancel).status, Status::Denied);
    q.step(&AtomicBool::new(false)).unwrap();
    let status = request(
        "native.path",
        Action::TransferStatus {
            operation_id: id.clone(),
        },
    )
    .unwrap();
    let reply = flow::call(&c, &status).unwrap().result.unwrap();
    assert_eq!(reply.state, "done");
    assert_eq!(reply.bytes, flow::progress(&id).unwrap().bytes);
    assert_eq!(
        fs::read(&src).unwrap(),
        fs::read(dst.join(src.file_name().unwrap())).unwrap()
    );
}
