use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use crabpad_runtime::input::file_drop::{DropWorker, DropEvent, FileRequest};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("drop-worker-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Scratch { fn drop(&mut self) { std::fs::remove_dir_all(&self.0).unwrap(); } }

#[test]
fn worker_reads_os_paths_off_thread_and_returns_only_owned_metadata_and_results() {
    let scratch = Scratch::new();
    let file = scratch.file("会议.txt", "Hi 会议".as_bytes());
    let (send, receive) = mpsc::channel();
    let worker = DropWorker::spawn(move |event| { send.send((std::thread::current().id(), event)).unwrap(); });
    worker.admit(2, [20.0, 30.0], vec![file]).unwrap();
    let (thread, event) = receive.recv_timeout(Duration::from_secs(5)).expect("OS file admission must actually reach the worker callback");
    assert_ne!(thread, std::thread::current().id(), "disk work cannot execute on the UI caller");
    let DropEvent::Admitted { epoch, target, position, result } = event else { panic!("expected admission callback") };
    assert_eq!(target, 2);
    assert_eq!(position, [20.0, 30.0]);
    assert_eq!(epoch, worker.epoch());
    let files = result.unwrap();
    worker.request(FileRequest { request: 1, handle: files[0].handle.clone(), mode: "text".into() }).unwrap();
    let (_, event) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    let DropEvent::Replied { epoch: reply_epoch, reply } = event else { panic!("expected read callback") };
    assert_eq!(reply_epoch, epoch);
    assert_eq!(reply.json()["text"], "Hi 会议");
}

#[test]
fn worker_reset_changes_the_epoch_synchronously_and_revokes_old_handles_in_queue_order() {
    let scratch = Scratch::new();
    let file = scratch.file("same.txt", b"old");
    let (send, receive) = mpsc::channel();
    let worker = DropWorker::spawn(move |event| { send.send(event).unwrap(); });
    worker.admit(2, [0.0; 2], vec![file.clone()]).unwrap();
    let DropEvent::Admitted { epoch: old_epoch, result, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected admission") };
    let old_handle = result.unwrap().remove(0).handle;
    worker.reset().unwrap();
    assert_ne!(worker.epoch(), old_epoch, "already queued callbacks become stale before reset returns");
    worker.request(FileRequest { request: 2, handle: old_handle.clone(), mode: "text".into() }).unwrap();
    let DropEvent::Replied { epoch, reply } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected reply") };
    assert_eq!(epoch, worker.epoch());
    assert_eq!(reply.json()["ok"], false);
    worker.admit(2, [0.0; 2], vec![file]).unwrap();
    let DropEvent::Admitted { result, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected admission") };
    assert_ne!(result.unwrap()[0].handle, old_handle, "new runtime cannot recycle an old capability");
}

#[test]
fn worker_close_does_not_block_the_ui_caller_on_an_inflight_delivery() {
    let scratch = Scratch::new();
    let (ready, entered) = mpsc::channel();
    let (resume, wait) = mpsc::channel();
    let worker = DropWorker::spawn(move |_| { ready.send(()).unwrap(); wait.recv().unwrap(); });
    worker.admit(2, [0.0; 2], vec![scratch.file("close.txt", b"closing")]).unwrap();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let (closed, completed) = mpsc::channel();
    let closing = std::thread::spawn(move || { drop(worker); closed.send(()).unwrap(); });
    let responsive = completed.recv_timeout(Duration::from_millis(250)).is_ok();
    resume.send(()).unwrap();
    closing.join().unwrap();
    assert!(responsive, "closing the UI must not wait for a file worker syscall or delivery to finish");
}

#[test]
fn worker_reports_invalid_os_files_without_losing_its_read_loop() {
    let scratch = Scratch::new();
    let (send, receive) = mpsc::channel();
    let worker = DropWorker::spawn(move |event| { send.send(event).unwrap(); });
    worker.admit(2, [0.0; 2], vec![scratch.0.join("missing")]).unwrap();
    let DropEvent::Admitted { result, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected failed admission") };
    assert!(result.is_err(), "missing files are a readable failed callback, not a silent drop");
    worker.admit(2, [0.0; 2], vec![scratch.file("good.txt", b"good")]).unwrap();
    let DropEvent::Admitted { result, .. } = receive.recv_timeout(Duration::from_secs(5)).unwrap()
        else { panic!("expected successful admission after failure") };
    assert!(result.is_ok());
}
