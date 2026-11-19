//! OS file admission and read-only snapshots. Only the worker touches disk;
//! component requests can name an admitted handle, never a filesystem path.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};

pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_DROP_FILES: usize = 32;
const MAX_STORE_BYTES: usize = 64 * 1024 * 1024;
const MAX_REQUEST: u64 = 9_007_199_254_740_991;
static NEXT_STORE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, serde::Serialize)]
pub struct DroppedFile {
    pub handle: String,
    pub name: String,
    pub size: u64,
    #[serde(rename = "lastModified")]
    pub last_modified: u64,
    #[serde(rename = "type")]
    pub mime: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRequest {
    pub request: u64,
    pub handle: String,
    pub mode: String,
}

impl FileRequest {
    pub fn parse(raw: &str) -> Result<Self, String> {
        if raw.len() > 1024 { return Err("file request exceeds limit".into()); }
        let request: Self = serde_json::from_str(raw).map_err(|error| format!("invalid file request: {error}"))?;
        request.validate()?;
        Ok(request)
    }

    fn validate(&self) -> Result<(), String> {
        let components = self.handle.strip_prefix("drop-").map(|value| value.split('-').collect::<Vec<_>>()).unwrap_or_default();
        let valid_handle = components.len() == 3 && components.iter().all(|value| !value.starts_with('0')
            && value.bytes().all(|byte| byte.is_ascii_digit()) && value.parse::<u64>().is_ok_and(|value| value > 0));
        if self.request == 0 || self.request > MAX_REQUEST || self.handle.len() > 128 || !valid_handle
            || !matches!(self.mode.as_str(), "text" | "bytes" | "release") {
            return Err("invalid file request identity, handle or mode".into());
        }
        Ok(())
    }
}

pub struct FileReply {
    pub request: u64,
    pub mode: String,
    pub result: Result<String, String>,
}

impl FileReply {
    pub fn json(&self) -> serde_json::Value {
        match &self.result {
            Ok(value) => serde_json::json!({ "request": self.request, "mode": self.mode, "ok": true,
                if self.mode == "bytes" { "base64" } else { "text" }: value }),
            Err(error) => serde_json::json!({ "request": self.request, "mode": self.mode, "ok": false, "error": error }),
        }
    }
}

pub enum DropEvent {
    Admitted { epoch: u64, target: u32, position: [f32; 2], result: Result<Vec<DroppedFile>, String> },
    Replied { epoch: u64, reply: FileReply },
}

enum DropCommand {
    Admit { epoch: u64, target: u32, position: [f32; 2], paths: Vec<PathBuf> },
    Request { epoch: u64, request: FileRequest },
    Reset { epoch: u64 },
    Wake,
}

pub struct DropWorker {
    sender: Option<std::sync::mpsc::SyncSender<DropCommand>>,
    epoch: Arc<AtomicU64>,
    revoked: Arc<std::sync::Mutex<BTreeSet<String>>>,
    stopped: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DropWorker {
    pub fn spawn(send: impl Fn(DropEvent) + Send + 'static) -> Self {
        let (sender, receiver) = std::sync::mpsc::sync_channel(16);
        let epoch = Arc::new(AtomicU64::new(1));
        let revoked = Arc::new(std::sync::Mutex::new(BTreeSet::<String>::new()));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let active_epoch = epoch.clone();
        let active_revoked = revoked.clone();
        let active_stop = stopped.clone();
        let thread = std::thread::Builder::new().name("native-file-drop".into()).spawn(move || {
            let mut store = DropStore::default();
            let mut store_epoch = 1;
            while let Ok(command) = receiver.recv() {
                if active_stop.load(Ordering::Acquire) { break; }
                let current = active_epoch.load(Ordering::Acquire);
                if store_epoch != current { store.reset(); store_epoch = current; }
                let handles = std::mem::take(&mut *active_revoked.lock().unwrap());
                for handle in handles {
                    if let Some(bytes) = store.files.remove(&handle) { store.bytes -= bytes.len(); }
                }
                let event = match command {
                    DropCommand::Admit { epoch, target, position, paths } if epoch == current =>
                        Some(DropEvent::Admitted { epoch, target, position, result: store.admit(&paths) }),
                    DropCommand::Request { epoch, request } if epoch == current =>
                        Some(DropEvent::Replied { epoch, reply: store.request(request) }),
                    DropCommand::Reset { epoch } if epoch == current => None,
                    _ => None,
                };
                if !active_stop.load(Ordering::Acquire) && active_epoch.load(Ordering::Acquire) == current {
                    if let Some(event) = event { send(event); }
                }
            }
        }).expect("file drop worker thread");
        Self { sender: Some(sender), epoch, revoked, stopped, thread: Some(thread) }
    }

    fn send(&self, command: DropCommand) -> Result<(), String> {
        self.sender.as_ref().ok_or("file worker is closed")?.try_send(command).map_err(|error| match error {
            std::sync::mpsc::TrySendError::Full(_) => "file worker queue limit exceeded".into(),
            std::sync::mpsc::TrySendError::Disconnected(_) => "file worker is unavailable".into(),
        })
    }

    pub fn admit(&self, target: u32, position: [f32; 2], paths: Vec<PathBuf>) -> Result<(), String> {
        if target == 0 || !position.iter().all(|value| value.is_finite()) || paths.is_empty() || paths.len() > MAX_DROP_FILES
            || paths.iter().any(|path| path.as_os_str().len() > 8192) {
            return Err("file drop target, position or path count exceeds the admission contract".into());
        }
        self.send(DropCommand::Admit { epoch: self.epoch(), target, position, paths })
    }

    pub fn request(&self, request: FileRequest) -> Result<(), String> {
        request.validate()?;
        self.send(DropCommand::Request { epoch: self.epoch(), request })
    }

    pub fn reset(&self) -> Result<(), String> {
        let epoch = self.epoch.fetch_update(Ordering::AcqRel, Ordering::Acquire, |epoch| epoch.checked_add(1))
            .map_err(|_| "file worker generation exhausted")? + 1;
        match self.send(DropCommand::Reset { epoch }) {
            // Every dequeued command checks the epoch before touching the store;
            // a full queue already provides a wakeup and cannot postpone revocation.
            Err(error) if error == "file worker queue limit exceeded" => Ok(()),
            result => result,
        }
    }

    pub fn revoke(&self, handles: &[String]) -> Result<(), String> {
        if handles.len() > MAX_DROP_FILES { return Err("file revocation count limit exceeded".into()); }
        for handle in handles { FileRequest { request: 1, handle: handle.clone(), mode: "release".into() }.validate()?; }
        let mut pending = self.revoked.lock().map_err(|_| "file revocation lock is unavailable")?;
        if pending.len() + handles.len() > MAX_DROP_FILES { return Err("file revocation queue limit exceeded".into()); }
        pending.extend(handles.iter().cloned());
        drop(pending);
        match self.send(DropCommand::Wake) {
            Err(error) if error == "file worker queue limit exceeded" => Ok(()),
            result => result,
        }
    }

    pub fn epoch(&self) -> u64 { self.epoch.load(Ordering::Acquire) }
}

impl Drop for DropWorker {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.sender.take();
        // An in-flight filesystem read cannot be canceled by joining. Retire
        // delivery now; the thread drops its snapshots when the read returns.
        self.thread.take();
    }
}

pub struct DropStore {
    identity: u64,
    generation: u64,
    next: u64,
    bytes: usize,
    files: BTreeMap<String, Arc<[u8]>>,
}

impl Default for DropStore {
    fn default() -> Self {
        Self { identity: NEXT_STORE.fetch_add(1, Ordering::Relaxed), generation: 1, next: 1,
            bytes: 0, files: BTreeMap::new() }
    }
}

impl DropStore {
    pub fn admit(&mut self, paths: &[PathBuf]) -> Result<Vec<DroppedFile>, String> {
        if paths.is_empty() || paths.len() > MAX_DROP_FILES || self.files.len() + paths.len() > MAX_DROP_FILES {
            return Err("file count limit exceeded (32 admitted files)".into());
        }
        let mut total = self.bytes;
        let mut pending = Vec::with_capacity(paths.len());
        for path in paths {
            let (mut entry, bytes) = snapshot(path)?;
            total = total.checked_add(bytes.len()).filter(|total| *total <= MAX_STORE_BYTES)
                .ok_or("file snapshot memory limit exceeded (64 MiB)")?;
            let sequence = self.next.checked_add(pending.len() as u64).ok_or("file handle sequence exhausted")?;
            entry.handle = format!("drop-{}-{}-{sequence}", self.identity, self.generation);
            pending.push((entry, Arc::<[u8]>::from(bytes)));
        }
        self.next = self.next.checked_add(pending.len() as u64).ok_or("file handle sequence exhausted")?;
        self.bytes = total;
        Ok(pending.into_iter().map(|(entry, bytes)| {
            self.files.insert(entry.handle.clone(), bytes);
            entry
        }).collect())
    }

    pub fn request(&mut self, request: FileRequest) -> FileReply {
        let result = request.validate().and_then(|_| {
            if request.mode == "release" {
                let bytes = self.files.remove(&request.handle).ok_or("file capability is unavailable or released")?;
                self.bytes -= bytes.len();
                return Ok(String::new());
            }
            let bytes = self.files.get(&request.handle).ok_or("file capability is unavailable or released")?;
            if request.mode == "bytes" { Ok(base64(bytes)) }
            else { std::str::from_utf8(bytes).map(str::to_string).map_err(|_| "file text is not valid UTF-8; use arrayBuffer()".into()) }
        });
        FileReply { request: request.request, mode: request.mode, result }
    }

    pub fn reset(&mut self) {
        self.files.clear();
        self.bytes = 0;
        self.generation = self.generation.saturating_add(1);
    }
    pub fn len(&self) -> usize { self.files.len() }
    pub fn is_empty(&self) -> bool { self.files.is_empty() }
}

pub enum FileEvent {
    Admitted { generation: u64, target: u32, files: Result<Vec<DroppedFile>, String> },
    Reply { generation: u64, reply: FileReply },
}

pub struct FileWorker {
    worker: DropWorker,
}

impl FileWorker {
    pub fn spawn(send: impl Fn(FileEvent) + Send + 'static) -> Self {
        let worker = DropWorker::spawn(move |event| send(match event {
            DropEvent::Admitted { epoch, target, result, .. } => FileEvent::Admitted { generation: epoch, target, files: result },
            DropEvent::Replied { epoch, reply } => FileEvent::Reply { generation: epoch, reply },
        }));
        Self { worker }
    }
    pub fn generation(&self) -> u64 { self.worker.epoch() }
    pub fn reset(&self) -> Result<(), String> { self.worker.reset() }
    pub fn admit(&self, target: u32, paths: Vec<PathBuf>) -> Result<(), String> { self.worker.admit(target, [0.0; 2], paths) }
    pub fn request(&self, request: FileRequest) -> Result<(), String> { self.worker.request(request) }
    pub fn revoke(&self, handles: &[String]) -> Result<(), String> { self.worker.revoke(handles) }
}

fn plain_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() { return Err("file drop requires an absolute OS path".into()); }
    let mut current = PathBuf::new();
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::CurDir) { return Err("file drop path traversal is not allowed".into()); }
        if let Component::Normal(name) = component {
            let name = name.to_str().ok_or("file drop name is not Unicode")?;
            if name.chars().any(|ch| ch.is_control() || "<>:\"|?*".contains(ch)) || name.ends_with([' ', '.']) {
                return Err("file drop name contains a forbidden path form".into());
            }
        }
        current.push(component.as_os_str());
        let meta = std::fs::symlink_metadata(&current).map_err(|error| format!("file drop metadata unavailable: {error}"))?;
        #[cfg(windows)]
        let linked = { use std::os::windows::fs::MetadataExt; meta.file_attributes() & 0x400 != 0 };
        #[cfg(not(windows))]
        let linked = meta.file_type().is_symlink();
        if linked || meta.file_type().is_symlink() { return Err("linked file drop paths are not allowed".into()); }
    }
    Ok(())
}

fn snapshot(path: &Path) -> Result<(DroppedFile, Vec<u8>), String> {
    plain_path(path)?;
    let name = path.file_name().and_then(|name| name.to_str()).filter(|name| name.len() <= 1024)
        .ok_or("file drop has no bounded Unicode filename")?.to_string();
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)] {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT: never follow a replaced leaf link.
    }
    let mut file = options.open(path).map_err(|error| format!("file drop read failed: {error}"))?;
    let before = file.metadata().map_err(|error| format!("file drop handle metadata failed: {error}"))?;
    if !before.is_file() { return Err("file drop requires a regular file, not a directory or device".into()); }
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if before.file_attributes() & 0x400 != 0 { return Err("linked file drop handles are not allowed".into()); }
    }
    if before.len() > MAX_FILE_BYTES as u64 { return Err("file size limit exceeded (8 MiB)".into()); }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&mut file).take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)
        .map_err(|error| format!("file drop read failed: {error}"))?;
    let after = file.metadata().map_err(|error| format!("file drop handle metadata failed: {error}"))?;
    plain_path(path)?;
    if bytes.len() > MAX_FILE_BYTES { return Err("file size limit exceeded while reading (8 MiB)".into()); }
    if before.len() != bytes.len() as u64 || after.len() != before.len() || before.modified().ok() != after.modified().ok() {
        return Err("file changed during drop snapshot admission".into());
    }
    let mime = match path.extension().and_then(|extension| extension.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "txt" | "md" | "log" | "csv" => "text/plain", "json" => "application/json",
        "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif",
        "webp" => "image/webp", "svg" => "image/svg+xml", _ => "application/octet-stream",
    }.to_string();
    let last_modified = before.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_millis().min(MAX_REQUEST as u128) as u64);
    Ok((DroppedFile { handle: String::new(), name, size: bytes.len() as u64, last_modified, mime }, bytes))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = (chunk[0] as u32) << 16 | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        result.push(ALPHABET[(bits >> 18) as usize] as char);
        result.push(ALPHABET[((bits >> 12) & 63) as usize] as char);
        result.push(if chunk.len() > 1 { ALPHABET[((bits >> 6) & 63) as usize] as char } else { '=' });
        result.push(if chunk.len() > 2 { ALPHABET[(bits & 63) as usize] as char } else { '=' });
    }
    result
}
