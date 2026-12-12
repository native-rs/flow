//! Test only in an isolated profile with the installed package.
#[cfg(windows)]
fn main() {
    use native_contracts::{
        Action, ConflictPolicy, Status, TransferMode, flow,
        runtime::{Catalog, request},
    };
    use native_flow::{Queue, uid};
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };
    let q = Queue::current().unwrap();
    let c = Catalog::current().unwrap();
    let exe = c
        .resolve("native.flow", Some("flow.transfer.submit"))
        .unwrap();
    assert_eq!(
        exe,
        std::path::PathBuf::from(std::env::var_os("FLOW_TEST_EXE").unwrap())
    );
    let temp = tempfile::tempdir().unwrap();
    let src = temp.path().join("Проект 01");
    let dest = temp.path().join("Копии");
    fs::create_dir_all(src.join("Пусто")).unwrap();
    fs::create_dir_all(&dest).unwrap();
    let bytes = vec![42u8; 2 * 1024 * 1024];
    fs::write(src.join("отчёт.bin"), &bytes).unwrap();
    let submit = |mode: TransferMode| {
        let id = uid();
        let req = request(
            "native.path",
            Action::TransferSubmit {
                mode,
                sources: vec![src.to_str().unwrap().into()],
                destination: dest.to_str().unwrap().into(),
                operation_id: id.clone(),
                conflict: ConflictPolicy::Ask,
            },
        )
        .unwrap();
        let ack = native_bridge::host::handle(&c, &req);
        assert_eq!(ack.status, Status::Accepted, "{:?}", ack);
        assert_eq!(ack.request_id, req.request_id);
        id
    };
    let wait = |id: &str, expect: &str| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let j = q.read(id).unwrap();
            if j.state == expect {
                return;
            }
            assert!(j.state != "failed" && Instant::now() < deadline, "{:?}", j);
            thread::sleep(Duration::from_millis(100))
        }
    };
    let first = submit(TransferMode::Copy);
    wait(&first, "done");
    let progress = flow::call(
        &c,
        &request(
            "native.path",
            Action::TransferStatus {
                operation_id: first.clone(),
            },
        )
        .unwrap(),
    )
    .unwrap()
    .result
    .unwrap();
    assert_eq!(progress.bytes, bytes.len() as u64);
    assert_eq!(progress.state, "done");
    let copy = dest.join("Проект 01");
    assert_eq!(fs::read(copy.join("отчёт.bin")).unwrap(), bytes);
    assert!(copy.join("Пусто").is_dir());
    let second = submit(TransferMode::Copy);
    wait(&second, "conflict");
    let cancel = request(
        "native.path",
        Action::TransferCancel {
            operation_id: second.clone(),
        },
    )
    .unwrap();
    assert_eq!(flow::call(&c, &cancel).unwrap().status, Status::Accepted);
    wait(&second, "cancelled");
    let third = submit(TransferMode::Move);
    wait(&third, "confirm");
    q.control(&third, "cancel").unwrap();
    wait(&third, "cancelled");
    assert!(src.exists());
    q.set_limit(1).unwrap();
    let fourth = submit(TransferMode::Copy);
    wait(&fourth, "conflict");
    q.control(&fourth, "keep").unwrap();
    wait(&fourth, "running");
    q.control(&fourth, "pause").unwrap();
    wait(&fourth, "paused");
    q.control(&fourth, "resume").unwrap();
    wait(&fourth, "done");
    assert_eq!(
        fs::read(dest.join("Проект 01 (2)/отчёт.bin")).unwrap(),
        bytes
    );
    q.set_limit(0).unwrap();
    println!("Transfer, verification, status, collision, cancellation and resume passed.");
}
#[cfg(not(windows))]
fn main() {}
