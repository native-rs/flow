use native_contracts::{ConflictPolicy as Policy, TransferMode as Mode};
use native_flow::{Queue, Spec, uid};
use std::{fs, path::PathBuf, sync::atomic::AtomicBool, thread, time::Duration};
struct Fixture {
    _dir: tempfile::TempDir,
    q: Queue,
    src: PathBuf,
    dst: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let q = Queue::open(dir.path().join("store")).unwrap();
        let dst = dir.path().join("Копии");
        fs::create_dir(&dst).unwrap();
        let src = dir.path().join("Казань 01.txt");
        fs::write(&src, "данные").unwrap();
        Self {
            _dir: dir,
            q,
            src,
            dst,
        }
    }
    fn spec(&self) -> Spec {
        Spec {
            sources: vec![self.src.clone()],
            destination: self.dst.clone(),
            mode: Mode::Copy,
            conflict: Policy::Ask,
            sender: "native.flow".into(),
        }
    }
    fn run(&self) {
        self.q.step(&AtomicBool::new(false)).unwrap();
    }
    fn out(&self) -> PathBuf {
        self.dst.join(self.src.file_name().unwrap())
    }
}
#[test]
fn same_id_is_idempotent() {
    let f = Fixture::new();
    let id = uid();
    f.q.submit(id.clone(), f.spec()).unwrap();
    f.run();
    assert_eq!(f.q.submit(id.clone(), f.spec()).unwrap().state, "done");
    let mut s = f.spec();
    s.mode = Mode::Move;
    assert!(f.q.submit(id, s).is_err());
    assert_eq!(fs::read(&f.src).unwrap(), fs::read(f.out()).unwrap());
    assert_eq!(f.q.list().unwrap().len(), 1);
    f.q.clear_history().unwrap();
    assert!(f.q.list().unwrap().is_empty());
    assert!(f.out().exists())
}
#[test]
fn folder_nested_paths_empty_files_and_empty_folders() {
    let mut f = Fixture::new();
    f.src.set_file_name("Проект");
    fs::create_dir_all(f.src.join("Документы/Пусто")).unwrap();
    fs::write(f.src.join("a"), []).unwrap();
    fs::write(f.src.join("Документы/ёж.txt"), "пример").unwrap();
    let j = f.q.submit(uid(), f.spec()).unwrap();
    f.run();
    assert_eq!(f.q.read(&j.id).unwrap().state, "done");
    assert!(f.out().join("Документы/Пусто").is_dir());
    assert_eq!(
        fs::read_to_string(f.out().join("Документы/ёж.txt")).unwrap(),
        "пример"
    );
    assert!(f.out().join("a").exists());
}
#[test]
fn conflicting_names_never_overwrite() {
    for option in ["keep", "skip", "cancel"] {
        let f = Fixture::new();
        fs::write(f.out(), "оригинал").unwrap();
        let j = f.q.submit(uid(), f.spec()).unwrap();
        f.run();
        assert_eq!(f.q.read(&j.id).unwrap().state, "conflict");
        f.q.control(&j.id, option).unwrap();
        f.run();
        assert_eq!(fs::read_to_string(f.out()).unwrap(), "оригинал");
        assert!(f.src.is_file());
        assert_eq!(f.dst.join("Казань 01 (2).txt").is_file(), option == "keep");
        assert_eq!(
            f.q.read(&j.id).unwrap().skipped,
            usize::from(option == "skip")
        );
    }
}
#[test]
fn move_needs_confirmation_and_honours_cancel() {
    for option in ["resume", "cancel"] {
        let f = Fixture::new();
        let mut s = f.spec();
        s.mode = Mode::Move;
        s.sender = "native.path".into();
        let j = f.q.submit(uid(), s).unwrap();
        f.run();
        assert!(f.src.is_file());
        assert!(!f.out().exists());
        f.q.control(&j.id, option).unwrap();
        f.run();
        assert_eq!(f.src.exists(), option == "cancel");
        assert_eq!(f.out().exists(), option == "resume");
    }
}
#[test]
fn rejects_recursive_copy_and_bad_ids() {
    let f = Fixture::new();
    let parent = f.dst.join("nested");
    fs::create_dir(&parent).unwrap();
    let mut s = f.spec();
    s.sources = vec![f.dst.clone()];
    s.destination = parent.clone();
    let j = f.q.submit(uid(), s).unwrap();
    f.run();
    assert_eq!(f.q.read(&j.id).unwrap().state, "failed");
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
    assert!(f.q.submit("../corrupt".into(), f.spec()).is_err());
    assert!(f.q.control(&j.id, "delete").is_err());
}
#[test]
fn pause_recover_resume_and_cancel() {
    for choice in ["resume", "cancel", "modify", "keep"] {
        let f = Fixture::new();
        let data = vec![42u8; 2 * 1024 * 1024];
        fs::write(&f.src, &data).unwrap();
        f.q.set_limit(1).unwrap();
        let j = f.q.submit(uid(), f.spec()).unwrap();
        if choice == "keep" {
            fs::write(f.out(), "оригинал").unwrap();
            f.run();
            f.q.control(&j.id, "keep").unwrap();
        }
        let q = f.q.clone();
        let handle = thread::spawn(move || q.step(&AtomicBool::new(false)).unwrap());
        for _ in 0..400 {
            if f.q.read(&j.id).unwrap().bytes > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        f.q.control(&j.id, "pause").unwrap();
        handle.join().unwrap();
        let mut partial = f.q.read(&j.id).unwrap();
        assert_eq!(partial.state, "paused");
        assert!(partial.bytes > 0 && partial.bytes < partial.total);
        assert_eq!(f.out().exists(), choice == "keep");
        partial.state = "running".into();
        f.q.save(&partial).unwrap();
        f.q.recover().unwrap();
        assert_eq!(f.q.read(&j.id).unwrap().state, "paused");
        if choice == "modify" {
            fs::write(&f.src, vec![77; data.len()]).unwrap();
        }
        f.q.set_limit(0).unwrap();
        f.q.control(
            &j.id,
            if choice == "cancel" {
                "cancel"
            } else {
                "resume"
            },
        )
        .unwrap();
        f.run();
        let after = f.q.read(&j.id).unwrap();
        match choice {
            "keep" => {
                assert_eq!(after.state, "done");
                assert_eq!(fs::read_to_string(f.out()).unwrap(), "оригинал");
                assert_eq!(fs::read(f.dst.join("Казань 01 (2).txt")).unwrap(), data);
                assert_eq!(fs::read(&f.src).unwrap(), data);
            }
            "resume" => {
                assert_eq!(after.state, "done");
                assert_eq!(fs::read(f.out()).unwrap(), data)
            }
            "cancel" => {
                assert_eq!(after.state, "cancelled");
                assert_eq!(fs::read_dir(&f.dst).unwrap().count(), 0);
                assert!(f.src.is_file())
            }
            _ => {
                assert_eq!(after.state, "failed");
                assert!(!f.out().exists());
                assert!(f.src.is_file())
            }
        }
    }
}
#[cfg(unix)]
#[test]
fn do_not_follow_links() {
    let f = Fixture::new();
    let link = f.src.with_file_name("symlink");
    std::os::unix::fs::symlink(&f.src, &link).unwrap();
    let mut spec = f.spec();
    spec.sources = vec![link];
    let j = f.q.submit(uid(), spec).unwrap();
    f.run();
    assert_eq!(f.q.read(&j.id).unwrap().state, "failed");
}
#[test]
fn launcher_snapshot_contains_no_paths_and_clears_after_completion() {
    let f = Fixture::new();
    let j = f.q.submit(uid(), f.spec()).unwrap();
    let mut previous = None;
    let snapshot = f.q.0.join("current.json");
    f.q.publish_current(&f.q.list().unwrap(), &mut previous)
        .unwrap();
    assert_eq!(
        fs::read_to_string(&snapshot).unwrap(),
        format!("\"{}\"", j.id)
    );
    f.run();
    f.q.publish_current(&f.q.list().unwrap(), &mut previous)
        .unwrap();
    assert_eq!(fs::read_to_string(snapshot).unwrap(), "\"\"");
}
#[test]
fn cancel_waiting_job_while_first_is_running() {
    let f = Fixture::new();
    fs::write(&f.src, vec![7; 6 * 1024 * 1024]).unwrap();
    f.q.set_limit(1).unwrap();
    let first = f.q.submit(uid(), f.spec()).unwrap();
    let copy = f.q.clone();
    let worker = thread::spawn(move || copy.step(&AtomicBool::new(false)).unwrap());
    for _ in 0..300 {
        if f.q.read(&first.id).unwrap().state == "running" {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let second = f.q.submit(uid(), f.spec()).unwrap();
    f.q.control(&second.id, "cancel").unwrap();
    for _ in 0..300 {
        if f.q.read(&second.id).unwrap().state == "cancelled" {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(f.q.read(&second.id).unwrap().state, "cancelled");
    assert_eq!(f.q.read(&first.id).unwrap().state, "running");
    f.q.control(&first.id, "cancel").unwrap();
    worker.join().unwrap();
    assert!(!f.out().exists());
    assert!(f.src.is_file());
}

#[test]
fn merge_keeps_nested_duplicates_and_file_folder_collisions() {
    for mode in [Mode::Copy, Mode::Move] {
        let mut f = Fixture::new();
        f.src.set_file_name("Проект");
        fs::create_dir_all(f.src.join("Фото/Пусто")).unwrap();
        fs::create_dir_all(f.out().join("Фото")).unwrap();
        fs::write(f.src.join("Фото/a.txt"), "новый").unwrap();
        fs::write(f.out().join("Фото/a.txt"), "старый").unwrap();
        fs::write(f.out().join("Фото/a (2).txt"), "ещё").unwrap();
        fs::write(f.out().join("Фото/Пусто"), "файл").unwrap();
        let mut spec = f.spec();
        spec.mode = mode;
        let j = f.q.submit(uid(), spec).unwrap();
        f.run();
        assert!(f.q.read(&j.id).unwrap().can_merge);
        f.q.control(&j.id, "merge").unwrap();
        f.run();
        let result = f.q.read(&j.id).unwrap();
        assert_eq!(result.state, "done", "{}", result.message);
        assert_eq!(
            fs::read_to_string(f.out().join("Фото/a.txt")).unwrap(),
            "старый"
        );
        assert_eq!(
            fs::read_to_string(f.out().join("Фото/a (2).txt")).unwrap(),
            "ещё"
        );
        assert_eq!(
            fs::read_to_string(f.out().join("Фото/a (3).txt")).unwrap(),
            "новый"
        );
        assert!(f.out().join("Фото/Пусто (2)").is_dir());
        assert_eq!(
            fs::read_to_string(f.out().join("Фото/Пусто")).unwrap(),
            "файл"
        );
        assert_eq!(f.src.exists(), mode == Mode::Copy);
    }
}
#[cfg(target_os = "linux")]
#[test]
fn move_to_another_filesystem() {
    use std::os::unix::fs::MetadataExt;
    let other = tempfile::tempdir_in("/dev/shm").unwrap();
    let mut f = Fixture::new();
    assert_ne!(
        other.path().metadata().unwrap().dev(),
        f.src.metadata().unwrap().dev()
    );
    f.src.set_file_name("Файлы");
    fs::create_dir_all(f.src.join("Пусто")).unwrap();
    let bytes = vec![139; 512 * 1024 + 15];
    fs::write(f.src.join("data"), &bytes).unwrap();
    let mut s = f.spec();
    s.mode = Mode::Move;
    s.destination = other.path().to_owned();
    let j = f.q.submit(uid(), s).unwrap();
    f.run();
    let result = f.q.read(&j.id).unwrap();
    assert_eq!(result.state, "done", "{}", result.message);
    assert!(!f.src.exists());
    assert!(other.path().join("Файлы/Пусто").is_dir());
    assert_eq!(fs::read(other.path().join("Файлы/data")).unwrap(), bytes);
}
#[test]
fn interrupted_publication_never_replays_source_removal() {
    let f = Fixture::new();
    let mut j = f.q.submit(uid(), f.spec()).unwrap();
    j.change("finishing", "");
    f.q.save(&j).unwrap();
    f.q.recover().unwrap();
    assert!(f.q.read(&j.id).unwrap().review);
    assert!(f.q.control(&j.id, "resume").is_err());
    f.q.control(&j.id, "archive").unwrap();
    f.run();
    assert!(f.q.read(&j.id).unwrap().terminal());
    assert!(f.src.exists());
}
#[test]
fn shell_drops_are_only_drafts() {
    let f = Fixture::new();
    assert!(f.q.offer(vec!["relative".into()], None).is_err());
    f.q.offer(vec![f.src.clone()], Some(f.dst.clone())).unwrap();
    f.run();
    assert!(f.q.list().unwrap().is_empty());
    assert!(!f.out().exists());
    let offer = f.q.next_offer().unwrap().unwrap();
    assert_eq!(offer.sources, vec![f.src.clone()]);
    assert_eq!(offer.destination, Some(f.dst.clone()));
    let reopened = Queue::open(f.q.0.clone()).unwrap();
    assert_eq!(reopened.next_offer().unwrap().unwrap().id, offer.id);
    assert!(reopened.list().unwrap().is_empty());
    assert!(!f.out().exists());

    // A separate offer arriving while the first draft is open remains queued.
    reopened.offer(vec![f.src.clone()], None).unwrap();
    reopened.dismiss_offer(&offer.id).unwrap();
    let next = reopened.next_offer().unwrap().unwrap();
    assert_ne!(next.id, offer.id);
    assert!(next.destination.is_none());
    assert!(reopened.list().unwrap().is_empty());
    reopened.dismiss_offer(&next.id).unwrap();
    assert!(reopened.next_offer().unwrap().is_none());
}

#[test]
fn explorer_confirmation_is_durable_and_idempotent() {
    let f = Fixture::new();
    f.q.offer(vec![f.src.clone()], Some(f.dst.clone())).unwrap();
    let offer = f.q.next_offer().unwrap().unwrap();
    let first = f.q.submit_offer(&offer.id, f.spec()).unwrap();
    let second = f.q.submit_offer(&offer.id, f.spec()).unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(f.q.list().unwrap().len(), 1);
    assert!(f.q.next_offer().unwrap().is_none());
    f.run();
    assert_eq!(f.q.read(&offer.id).unwrap().state, "done");
    assert_eq!(fs::read(&f.src).unwrap(), fs::read(f.out()).unwrap());
}

#[test]
fn interrupted_ack_does_not_restore_confirmed_draft() {
    for clear_before_reopening in [false, true] {
        let f = Fixture::new();
        f.q.offer(vec![f.src.clone()], Some(f.dst.clone())).unwrap();
        let offer = f.q.next_offer().unwrap().unwrap();
        // Cut power after writing the job but before acknowledging its inbox entry.
        f.q.submit(offer.id.clone(), f.spec()).unwrap();
        f.run();
        if clear_before_reopening {
            f.q.clear_history().unwrap();
        }
        let reopened = Queue::open(f.q.0.clone()).unwrap();
        assert!(reopened.next_offer().unwrap().is_none());
        assert_eq!(fs::read(&f.src).unwrap(), fs::read(f.out()).unwrap());
        assert!(
            fs::read_dir(reopened.0.join("inbox"))
                .unwrap()
                .next()
                .is_none()
        );
        assert_eq!(
            reopened.list().unwrap().len(),
            usize::from(!clear_before_reopening)
        );
    }
}
