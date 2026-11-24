//! User-activated file picking. The system dialog runs off the UI thread;
//! returned OS paths stay in Rust and enter the existing snapshot admission.

use std::{path::PathBuf, sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}}};

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickerRequest { pub request: u64 }

impl PickerRequest {
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.len() > 1024 { return Err("file picker request exceeds limit".into()); }
        let request: Self = serde_json::from_str(raw).map_err(|error| format!("invalid file picker request: {error}"))?;
        if request.request == 0 || request.request > 9_007_199_254_740_991 { return Err("invalid file picker request identity".into()); }
        Ok(request)
    }
}

#[derive(Clone, Debug)]
pub struct PickerOptions {
    pub owner: usize,
    pub patterns: Vec<String>,
    pub multiple: bool,
}

impl PickerOptions {
    pub fn new(owner: usize, accept: &str, multiple: bool) -> Result<Self, String> {
        if accept.len() > 1024 || accept.chars().any(char::is_control) { return Err("file accept filter exceeds limit or contains control characters".into()); }
        let mut patterns = Vec::new();
        if accept.trim().is_empty() { patterns.push("*.*".into()); }
        else {
            let values: Vec<_> = accept.split(',').map(str::trim).collect();
            if values.len() > 32 { return Err("file accept filter count exceeds limit".into()); }
            for value in values {
                let value = value.to_ascii_lowercase();
                let extensions: &[&str] = match value.as_str() {
                    "text/plain" => &["txt", "md", "log", "csv"], "text/csv" => &["csv"], "text/markdown" => &["md"],
                    "application/json" => &["json"], "application/pdf" => &["pdf"],
                    "image/png" => &["png"], "image/jpeg" => &["jpg", "jpeg"], "image/gif" => &["gif"],
                    "image/webp" => &["webp"], "image/svg+xml" => &["svg"],
                    "image/*" => &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico"],
                    "audio/wav" | "audio/x-wav" => &["wav"], "audio/mpeg" => &["mp3"], "audio/ogg" => &["ogg"],
                    "audio/*" => &["wav", "mp3", "ogg", "flac", "m4a", "aac"],
                    "video/mp4" => &["mp4"], "video/webm" => &["webm"], "video/*" => &["mp4", "webm", "mov", "avi", "mkv"],
                    _ if value.starts_with('.') && value.len() <= 33 && value.len() > 1
                        && value[1..].bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) => &[&value[1..]],
                    _ => return Err(format!("unsupported file accept filter: {value}")),
                };
                for extension in extensions {
                    let pattern = format!("*.{extension}");
                    if !patterns.contains(&pattern) { patterns.push(pattern); }
                }
            }
        }
        Ok(Self { owner, patterns, multiple })
    }

    pub fn decode_selection(buffer: &[u16], multiple: bool) -> Result<Vec<PathBuf>, String> {
        if buffer.len() > 32 * 1024 { return Err("file dialog selection exceeds buffer limit".into()); }
        let end = buffer.windows(2).position(|pair| pair == [0, 0]).ok_or("file dialog selection is not double terminated")?;
        if end == 0 || buffer[end..].iter().any(|value| *value != 0) { return Err("file dialog selection has an invalid terminator".into()); }
        let fields: Vec<String> = buffer[..end].split(|value| *value == 0)
            .map(|field| String::from_utf16(field).map_err(|_| "file dialog filename is not valid UTF-16".to_string())).collect::<Result<_, _>>()?;
        let first = &fields[0];
        let absolute = first.as_bytes().get(1) == Some(&b':') && first.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && first.as_bytes().get(2).is_some_and(|byte| b"\\/".contains(byte)) || first.starts_with("\\\\");
        if !absolute || first.starts_with("\\\\?\\") || first.starts_with("\\\\.\\") || first.len() > 8192
            || first.chars().any(char::is_control) || first.split(['\\', '/']).any(|part| matches!(part, "." | "..")) {
            return Err("file dialog returned an invalid absolute path".into());
        }
        if fields.len() == 1 { return Ok(vec![PathBuf::from(first)]); }
        if !multiple || fields.len() - 1 > super::file_drop::MAX_DROP_FILES { return Err("file dialog selection exceeds requested file count".into()); }
        let mut paths = Vec::new();
        for name in &fields[1..] {
            if name.is_empty() || name.len() > 1024 || name.ends_with([' ', '.'])
                || name.chars().any(|ch| ch.is_control() || "\\/<>:\"|?*".contains(ch)) {
                return Err("file dialog returned an invalid leaf filename".into());
            }
            let path = format!("{}\\{name}", first.trim_end_matches(['\\', '/']));
            if path.len() > 8192 { return Err("file dialog path exceeds limit".into()); }
            paths.push(PathBuf::from(path));
        }
        Ok(paths)
    }
}

pub struct PickerEvent {
    pub generation: u64,
    pub request: u64,
    pub target: u32,
    pub result: Result<Option<Vec<PathBuf>>, String>,
}

struct Command { generation: u64, request: u64, target: u32, options: PickerOptions }

pub struct PickerWorker {
    sender: Option<std::sync::mpsc::SyncSender<Command>>,
    generation: Arc<AtomicU64>,
    busy: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PickerWorker {
    pub fn spawn(mut dialog: impl FnMut(PickerOptions) -> Result<Option<Vec<PathBuf>>, String> + Send + 'static,
        send: impl Fn(PickerEvent) + Send + 'static) -> Self {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<Command>(1);
        let generation = Arc::new(AtomicU64::new(1));
        let busy = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let (epoch, occupied, retired) = (generation.clone(), busy.clone(), stopped.clone());
        let thread = std::thread::Builder::new().name("native-file-picker".into()).spawn(move || {
            while let Ok(command) = receiver.recv() {
                if retired.load(Ordering::Acquire) { break; }
                if command.generation != epoch.load(Ordering::Acquire) { occupied.store(false, Ordering::Release); continue; }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dialog(command.options)))
                    .unwrap_or_else(|_| Err("native file dialog worker panicked".into()));
                occupied.store(false, Ordering::Release);
                if !retired.load(Ordering::Acquire) && command.generation == epoch.load(Ordering::Acquire) {
                    send(PickerEvent { generation: command.generation, request: command.request, target: command.target, result });
                }
            }
        }).expect("native file picker worker");
        Self { sender: Some(sender), generation, busy, stopped, thread: Some(thread) }
    }

    pub fn choose(&self, request: u64, target: u32, options: PickerOptions) -> Result<(), String> {
        if request == 0 || request > 9_007_199_254_740_991 || target == 0 { return Err("invalid native file picker identity".into()); }
        if self.busy.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return Err("native file dialog is already in progress".into());
        }
        let command = Command { generation: self.generation(), request, target, options };
        let result = self.sender.as_ref().ok_or("native file picker is closed".to_string())
            .and_then(|sender| sender.try_send(command).map_err(|_| "native file picker is unavailable".to_string()));
        if result.is_err() { self.busy.store(false, Ordering::Release); }
        result
    }
    pub fn generation(&self) -> u64 { self.generation.load(Ordering::Acquire) }
    pub fn reset(&self) -> Result<(), String> {
        self.generation.fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| value.checked_add(1))
            .map(|_| ()).map_err(|_| "native file picker generation exhausted".into())
    }
}

impl Drop for PickerWorker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.sender.take();
        // A modal OS dialog may still be waiting for the user. Invalidate delivery,
        // never join it from a UI close or hot-remount operation.
        self.thread.take();
    }
}
