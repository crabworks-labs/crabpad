use std::{path::PathBuf, sync::{mpsc, Arc, atomic::{AtomicBool, Ordering}}, time::Duration};
use crabpad_runtime::input::file_picker::{PickerOptions, PickerRequest, PickerWorker};

#[test]
fn picker_requests_are_bounded_monotonic_identifiers_not_paths_or_filter_overrides() {
    assert_eq!(PickerRequest::parse(r#"{"request":1}"#).unwrap().request, 1);
    for raw in [r#"{"request":0}"#, r#"{"request":-1}"#, r#"{"request":1.5}"#,
        r#"{"request":9007199254740992}"#, r#"{"request":1,"path":"C:/private.txt"}"#,
        r#"{"request":1,"accept":"*.*"}"#, r#"{"request":"1"}"#] {
        assert!(PickerRequest::parse(raw).is_err(), "invalid picker request must fail closed: {raw}");
    }
    assert!(PickerRequest::parse(&" ".repeat(1025)).is_err());
}

#[test]
fn picker_filters_preserve_extension_and_mime_choices_and_reject_unsupported_or_injected_forms() {
    let options = PickerOptions::new(0, ".txt,.md,text/plain,image/png", true).unwrap();
    assert!(options.multiple);
    assert!(options.patterns.contains(&"*.txt".to_string()));
    assert!(options.patterns.contains(&"*.md".to_string()));
    assert!(options.patterns.contains(&"*.png".to_string()));
    assert_eq!(options.patterns.iter().filter(|value| *value == "*.txt").count(), 1);
    assert_eq!(PickerOptions::new(0, "", false).unwrap().patterns, ["*.*"]);
    for accept in ["../private", ".txt;*.exe", ".txt\0*.*", "application/unsupported", "image/svg+xml,unknown/type"] {
        assert!(PickerOptions::new(0, accept, false).is_err(), "unsupported filters need readable errors: {accept:?}");
    }
}

#[test]
fn windows_selection_buffer_distinguishes_one_full_path_from_a_directory_and_multiple_names() {
    fn wide(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
    assert_eq!(PickerOptions::decode_selection(&wide("C:\\资料\\会议 notes.txt\0\0"), false).unwrap(),
        [PathBuf::from("C:\\资料\\会议 notes.txt")]);
    assert_eq!(PickerOptions::decode_selection(&wide("C:\\资料\0会议 notes.txt\0second.md\0\0"), true).unwrap(),
        [PathBuf::from("C:\\资料\\会议 notes.txt"), PathBuf::from("C:\\资料\\second.md")]);
    for value in ["C:\\资料\0..\\private.txt\0\0", "C:\\资料\0C:\\private.txt\0\0",
        "C:\\资料\0notes.txt\0", "\0\0"] {
        assert!(PickerOptions::decode_selection(&wide(value), true).is_err(), "invalid system response: {value:?}");
    }
    assert!(PickerOptions::decode_selection(&[0xd800, 0, 0], false).is_err(), "do not lossy-convert a malformed UTF-16 filename");
    assert!(PickerOptions::decode_selection(&wide("C:\\资料\0first.txt\0second.txt\0\0"), false).is_err());
}

#[test]
fn picker_runs_on_a_worker_and_returns_selected_os_paths_without_blocking_the_ui() {
    let (send, receive) = mpsc::channel();
    let caller = std::thread::current().id();
    let worker = PickerWorker::spawn(move |options| {
        assert_ne!(std::thread::current().id(), caller);
        assert_eq!(options.patterns, ["*.txt"]);
        Ok(Some(vec![PathBuf::from("C:/selected.txt")]))
    }, move |event| { send.send(event).unwrap(); });
    worker.choose(7, 3, PickerOptions::new(0, ".txt", false).unwrap()).unwrap();
    let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(event.request, 7);
    assert_eq!(event.target, 3);
    assert_eq!(event.generation, worker.generation());
    assert_eq!(event.result.unwrap().unwrap(), [PathBuf::from("C:/selected.txt")]);
}

#[test]
fn picker_cancel_and_failure_are_different_results_and_leave_the_worker_reusable() {
    let (send, receive) = mpsc::channel();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = calls.clone();
    let worker = PickerWorker::spawn(move |_| match count.fetch_add(1, Ordering::AcqRel) {
        0 => Ok(None), 1 => Err("Windows file dialog failed: 0x3003".into()), _ => Ok(Some(vec![PathBuf::from("C:/good.txt")])),
    }, move |event| { send.send(event).unwrap(); });
    for request in 1..=3 {
        worker.choose(request, 2, PickerOptions::new(0, "", false).unwrap()).unwrap();
        let event = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        match request { 1 => assert!(event.result.unwrap().is_none()), 2 => assert!(event.result.unwrap_err().contains("0x3003")),
            _ => assert!(event.result.unwrap().is_some()) }
    }
}

#[test]
fn picker_busy_reset_and_shutdown_do_not_queue_duplicate_dialogs_or_deliver_to_the_next_generation() {
    let (started, entered) = mpsc::channel();
    let (resume, waiting) = mpsc::channel();
    let (send, receive) = mpsc::channel();
    let returned = Arc::new(AtomicBool::new(false));
    let done = returned.clone();
    let worker = PickerWorker::spawn(move |_| {
        started.send(()).unwrap(); waiting.recv().unwrap(); done.store(true, Ordering::Release);
        Ok(Some(vec![PathBuf::from("C:/old.txt")]))
    }, move |event| { send.send(event).unwrap(); });
    worker.choose(1, 2, PickerOptions::new(0, "", false).unwrap()).unwrap();
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(worker.choose(2, 2, PickerOptions::new(0, "", false).unwrap()).unwrap_err().contains("in progress"));
    let previous = worker.generation();
    worker.reset().unwrap();
    assert_ne!(worker.generation(), previous);
    let start = std::time::Instant::now();
    drop(worker);
    assert!(start.elapsed() < Duration::from_millis(250), "UI shutdown must not join a modal system dialog");
    resume.send(()).unwrap();
    for _ in 0..100 { if returned.load(Ordering::Acquire) { break; } std::thread::sleep(Duration::from_millis(5)); }
    assert!(returned.load(Ordering::Acquire));
    assert!(receive.recv_timeout(Duration::from_millis(100)).is_err(), "retired picker completion cannot reach another runtime");
}
