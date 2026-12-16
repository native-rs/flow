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
    // Assert the result of a real transfer driven through the Windows desktop UI.
    if let Some(report) = std::env::var_os("FLOW_TEST_VERIFY_HOLD") {
        let data: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        let id = data["id"].as_str().unwrap();
        q.set_limit(0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let job = q.read(id).unwrap();
            if job.state == "done" {
                assert_eq!(job.skipped, 0);
                assert_eq!(job.bytes, job.total);
                break;
            }
            assert!(
                job.state != "failed" && Instant::now() < deadline,
                "{job:?}"
            );
            thread::sleep(Duration::from_millis(100));
        }
        let source = std::path::Path::new(data["source"].as_str().unwrap());
        let target = std::path::Path::new(data["target"].as_str().unwrap());
        for entry in source.read_dir().unwrap() {
            let entry = entry.unwrap();
            assert_eq!(
                fs::read(entry.path()).unwrap(),
                fs::read(target.join(entry.file_name())).unwrap()
            );
        }
        fs::remove_dir_all(source.parent().unwrap()).unwrap();
        println!("Window-driven pause, resume, close and restarted transfer verified.");
        return;
    }
    let c = Catalog::current().unwrap();
    let exe = c
        .resolve("native.flow", Some("flow.transfer.submit"))
        .unwrap();
    assert_eq!(
        exe,
        std::path::PathBuf::from(std::env::var_os("FLOW_TEST_EXE").unwrap())
    );
    if let Some(report) = std::env::var_os("FLOW_TEST_CANCEL_HOLD") {
        let hold = tempfile::tempdir().unwrap().keep();
        let source = hold.join("Отдельная проба отмены");
        let target = hold.join("Результат");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&target).unwrap();
        // A selected folder commits atomically after every child has copied.
        // Select files individually to observe a completed top-level object before stopping.
        let sources = (1..=16)
            .map(|n| {
                let path = source.join(format!("test-{n:02}.bin"));
                fs::write(&path, vec![n; 2 * 1024 * 1024]).unwrap();
                path.to_string_lossy().into_owned()
            })
            .collect();
        let id = uid();
        q.set_limit(1).unwrap();
        let req = request(
            "native.path",
            Action::TransferSubmit {
                mode: TransferMode::Copy,
                sources,
                destination: target.to_string_lossy().into_owned(),
                operation_id: id.clone(),
                conflict: ConflictPolicy::Ask,
            },
        )
        .unwrap();
        assert_eq!(flow::call(&c, &req).unwrap().status, Status::Accepted);
        fs::write(
            report,
            serde_json::to_vec(&serde_json::json!({
                "id": id, "status": q.0.join("status").join(format!("{id}.json")),
                "source": source, "target": target
            }))
            .unwrap(),
        )
        .unwrap();
        return;
    }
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
    let merged = submit(TransferMode::Copy);
    wait(&merged, "conflict");
    q.control(&merged, "merge").unwrap();
    wait(&merged, "done");
    assert_eq!(fs::read(copy.join("отчёт (2).bin")).unwrap(), bytes);
    assert_eq!(fs::read(copy.join("отчёт.bin")).unwrap(), bytes);

    // Hosted runners normally put the workspace on D: and the user profile on C:.
    let profile = tempfile::tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap()).unwrap();
    let scratch = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    if profile.path().components().next() != scratch.path().components().next() {
        let folder = profile.path().join("Данные");
        fs::create_dir_all(folder.join("Пусто")).unwrap();
        fs::write(folder.join("test.bin"), &bytes).unwrap();
        let id = uid();
        let req = request(
            "native.path",
            Action::TransferSubmit {
                mode: TransferMode::Move,
                sources: vec![folder.to_str().unwrap().into()],
                destination: scratch.path().to_str().unwrap().into(),
                operation_id: id.clone(),
                conflict: ConflictPolicy::Ask,
            },
        )
        .unwrap();
        assert_eq!(
            native_bridge::host::handle(&c, &req).status,
            Status::Accepted
        );
        wait(&id, "confirm");
        q.control(&id, "resume").unwrap();
        wait(&id, "done");
        assert!(!folder.exists());
        assert_eq!(
            fs::read(scratch.path().join("Данные/test.bin")).unwrap(),
            bytes
        );
        assert!(scratch.path().join("Данные/Пусто").is_dir());
    }
    // For the window pictures: leave one slow copy running after this program exits.
    if let Some(report) = std::env::var_os("FLOW_TEST_HOLD") {
        let hold = temp.keep();
        let big = hold.join("Архив 2026");
        fs::create_dir_all(&big).unwrap();
        for n in 1..=32 {
            fs::write(big.join(format!("часть {n}.bin")), &bytes).unwrap();
        }
        fs::create_dir_all(hold.join("Диск")).unwrap();
        q.set_limit(1).unwrap();
        let id = uid();
        let req = request(
            "native.path",
            Action::TransferSubmit {
                mode: TransferMode::Copy,
                sources: vec![big.to_str().unwrap().into()],
                destination: hold.join("Диск").to_str().unwrap().into(),
                operation_id: id.clone(),
                conflict: ConflictPolicy::Ask,
            },
        )
        .unwrap();
        assert_eq!(flow::call(&c, &req).unwrap().status, Status::Accepted);
        wait(&id, "running");
        fs::write(
            report,
            serde_json::to_vec(&serde_json::json!({
                "id":id,
                "status":q.0.join("status").join(format!("{id}.json")),
                "source":big,
                "target":hold.join("Диск").join("Архив 2026")
            }))
            .unwrap(),
        )
        .unwrap();
    }
    println!("Transfer, verification, status, collision, cancellation, merge and resume passed.");
}
#[cfg(not(windows))]
fn main() {}
