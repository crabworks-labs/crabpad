use std::path::{Path, PathBuf};
use crabpad_runtime::input::file_drop::{DropStore, FileRequest, MAX_FILE_BYTES, MAX_DROP_FILES};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("file-drop-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let file = self.0.join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    }
}
impl Drop for Scratch { fn drop(&mut self) { std::fs::remove_dir_all(&self.0).unwrap(); } }

fn read(store: &mut DropStore, handle: &str, mode: &str) -> serde_json::Value {
    store.request(FileRequest { request: 1, handle: handle.into(), mode: mode.into() }).json()
}

#[test]
fn admitted_files_expose_names_and_scoped_handles_not_original_paths() {
    let scratch = Scratch::new();
    let file = scratch.file("会议.txt", "Hi 会议".as_bytes());
    let mut store = DropStore::default();
    let admitted = store.admit(&[file.clone()]).unwrap();
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].name, "会议.txt");
    assert_eq!(admitted[0].size, 9);
    assert_eq!(admitted[0].mime, "text/plain");
    let payload = serde_json::to_string(&admitted).unwrap();
    assert!(!payload.contains(&scratch.0.to_string_lossy().replace('\\', "\\\\")), "metadata must not expose private absolute paths");
    assert!(!payload.contains("\"path\""));
    let result = read(&mut store, &admitted[0].handle, "text");
    assert_eq!(result["ok"], true);
    assert_eq!(result["text"], "Hi 会议");
    assert_eq!(read(&mut store, file.to_str().unwrap(), "text")["ok"], false, "a path is not a file capability");
}

#[test]
fn drop_reads_consume_the_admitted_snapshot_not_a_later_file_replacement() {
    let scratch = Scratch::new();
    let file = scratch.file("data.bin", &[65, 0, 255]);
    let mut store = DropStore::default();
    let admitted = store.admit(&[file.clone()]).unwrap();
    std::fs::write(&file, b"changed").unwrap();
    std::fs::remove_file(&file).unwrap();
    let result = read(&mut store, &admitted[0].handle, "bytes");
    assert_eq!(result["ok"], true);
    assert_eq!(result["base64"], "QQD/", "binary transport remains bounded and preserves every byte");
    let invalid = read(&mut store, &admitted[0].handle, "text");
    assert_eq!(invalid["ok"], false);
    assert!(invalid["error"].as_str().unwrap().contains("UTF-8"), "text() rejects binary content rather than guessing an encoding");
}

#[test]
fn file_admission_rejects_relative_traversal_directories_and_missing_inputs_atomically() {
    let scratch = Scratch::new();
    let file = scratch.file("ok.txt", b"accepted");
    let mut store = DropStore::default();
    for candidate in [PathBuf::from("ok.txt"), scratch.0.clone(), scratch.0.join("missing.txt"),
        scratch.0.join("nested").join("..").join("ok.txt")] {
        assert!(store.admit(&[file.clone(), candidate]).is_err(), "invalid OS path must fail the whole batch");
        assert_eq!(store.len(), 0, "failed admission cannot leave a half-published file capability");
    }
}

#[test]
fn file_limits_are_checked_before_reading_or_publishing_handles() {
    let scratch = Scratch::new();
    let file = scratch.file("large.bin", b"");
    std::fs::File::options().write(true).open(&file).unwrap().set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
    let mut store = DropStore::default();
    assert!(store.admit(&[file.clone()]).unwrap_err().contains("limit"));
    assert_eq!(store.len(), 0);
    let small = scratch.file("small.txt", b"ok");
    assert!(store.admit(&vec![small; MAX_DROP_FILES + 1]).unwrap_err().contains("limit"));
    assert_eq!(store.len(), 0);
}

#[test]
fn release_and_runtime_reset_revoke_the_handles_even_when_a_name_is_reused() {
    let scratch = Scratch::new();
    let file = scratch.file("same.txt", b"old");
    let mut store = DropStore::default();
    let first = store.admit(&[file.clone()]).unwrap().remove(0);
    assert_eq!(read(&mut store, &first.handle, "release")["ok"], true);
    assert_eq!(read(&mut store, &first.handle, "text")["ok"], false);
    let second = store.admit(&[file.clone()]).unwrap().remove(0);
    assert_ne!(first.handle, second.handle);
    store.reset();
    assert_eq!(store.len(), 0);
    assert_eq!(read(&mut store, &second.handle, "text")["ok"], false);
    let third = store.admit(&[file]).unwrap().remove(0);
    assert_ne!(second.handle, third.handle, "remount cannot revive an earlier runtime's capability");
    let mut other = DropStore::default();
    assert_eq!(read(&mut other, &third.handle, "text")["ok"], false, "handles are local to one host");
}

#[test]
fn malformed_file_requests_cannot_widen_the_host_read_contract() {
    for raw in [r#"{"request":0,"handle":"drop-1-1","mode":"text"}"#,
        r#"{"request":1,"handle":"../secret","mode":"text"}"#,
        r#"{"request":1,"handle":"drop-1-1","mode":"write"}"#,
        r#"{"request":1,"handle":"drop-1-1","mode":"text","path":"secret"}"#,
        r#"{"request":1,"handle":"drop-arbitrary","mode":"text"}"#,
        r#"{"request":1,"handle":"drop-1-1","mode":"text"}"#,
        r#"{"request":1,"handle":"drop-01-1-1","mode":"text"}"#] {
        assert!(FileRequest::parse(raw).is_err(), "invalid host request: {raw}");
    }
    assert!(FileRequest::parse(r#"{"request":1,"handle":"drop-1-1-1","mode":"text"}"#).is_ok());
}

#[test]
fn admission_rejects_linked_directories_and_preserves_the_link_target() {
    let scratch = Scratch::new();
    let target = scratch.0.join("real");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("ok.txt"), b"real").unwrap();
    let link = scratch.0.join("linked");
    #[cfg(windows)] {
        let result = std::process::Command::new("cmd").args(["/C", "mklink", "/J"])
            .arg(&link).arg(&target).output().unwrap();
        assert!(result.status.success(), "junction fixture creation failed: {}", String::from_utf8_lossy(&result.stderr));
    }
    #[cfg(unix)] std::os::unix::fs::symlink(&target, &link).unwrap();
    let mut store = DropStore::default();
    assert!(store.admit(&[link.join("ok.txt")]).unwrap_err().contains("linked"));
    assert_eq!(store.len(), 0);
    #[cfg(windows)] std::fs::remove_dir(&link).unwrap();
    #[cfg(unix)] std::fs::remove_file(&link).unwrap();
    assert_eq!(std::fs::read(target.join("ok.txt")).unwrap(), b"real", "link cleanup must not follow into the real directory");
}

#[test]
fn file_worker_reads_and_replies_off_the_callers_thread_and_reset_revokes_old_handles() {
    use crabpad_runtime::input::file_drop::{FileWorker, FileEvent};
    let scratch = Scratch::new();
    let file = scratch.file("worker.txt", b"worker snapshot");
    let (send, receive) = std::sync::mpsc::channel();
    let main_thread = std::thread::current().id();
    let worker = FileWorker::spawn(move |event| { send.send((std::thread::current().id(), event)).unwrap(); });
    worker.admit(7, vec![file.clone()]).unwrap();
    let (thread, event) = receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert_ne!(thread, main_thread, "disk admission cannot execute in the UI thread");
    let FileEvent::Admitted { generation, target, files } = event else { panic!("expected admitted file") };
    assert_eq!(target, 7);
    assert_eq!(generation, worker.generation());
    let handle = files.unwrap().remove(0).handle;
    worker.request(FileRequest { request: 2, handle: handle.clone(), mode: "text".into() }).unwrap();
    let (_, event) = receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let FileEvent::Reply { generation, reply } = event else { panic!("expected file reply") };
    assert_eq!(generation, worker.generation());
    assert_eq!(reply.json()["text"], "worker snapshot");
    worker.reset().unwrap();
    worker.request(FileRequest { request: 3, handle, mode: "text".into() }).unwrap();
    let (_, event) = receive.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let FileEvent::Reply { generation, reply } = event else { panic!("expected revoked reply") };
    assert_eq!(generation, worker.generation());
    assert_eq!(reply.json()["ok"], false, "reset cannot revive handles from a prior runtime generation");
}

#[test]
fn empty_plain_files_are_valid_readable_snapshots() {
    let scratch = Scratch::new();
    let file = scratch.file("empty.txt", b"");
    let mut store = DropStore::default();
    let admitted = store.admit(&[file]).unwrap();
    assert_eq!(read(&mut store, &admitted[0].handle, "text")["text"], "");
    assert_eq!(read(&mut store, &admitted[0].handle, "bytes")["base64"], "");
    assert_eq!(store.len(), 1);
    assert!(Path::new(&admitted[0].handle).is_relative());
}
