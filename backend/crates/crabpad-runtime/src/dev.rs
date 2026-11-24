use std::io::BufRead;
use std::path::PathBuf;
use crate::package::PackageSnapshot;

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevRevision {
    pub session_id: String,
    pub revision: u64,
}

impl DevRevision {
    pub fn from_package(package: &PackageSnapshot) -> Result<Self, String> {
        let bytes = package.files.get("dev.json").ok_or("missing development identity")?;
        let value: Self = serde_json::from_slice(bytes).map_err(|e| format!("invalid development revision: {e}"))?;
        if value.session_id.is_empty() || value.session_id.len() > 200
            || !value.session_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            || value.revision == 0 || value.revision > 9_007_199_254_740_991 {
            return Err("invalid development session/revision".into());
        }
        Ok(value)
    }

    pub fn validate_next(&self, next: &Self) -> Result<(), String> {
        if self.session_id != next.session_id { return Err("development session mismatch".into()); }
        if next.revision <= self.revision { return Err(format!("stale development generation: revision={} accepted={}", next.revision, self.revision)); }
        Ok(())
    }
}

pub fn measurement_request(message: &serde_json::Value, enabled: bool) -> Result<String, String> {
    if !enabled { return Err("native measurement snapshots are disabled".into()); }
    let object = message.as_object().ok_or("invalid native measurement request")?;
    if object.len() != 2 || message["op"].as_str() != Some("measure") {
        return Err("invalid native measurement request fields".into());
    }
    let id = message["id"].as_str().ok_or("missing native measurement identity")?;
    if id.is_empty() || id.len() > 64
        || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte)) {
        return Err("invalid native measurement identity".into());
    }
    Ok(id.to_string())
}

pub enum DevEvent {
    Update { root: PathBuf, snapshot: PackageSnapshot },
    Error(String),
    Measure(String),
    Close,
}

/// Development-only parent pipe; no listening socket and no polling in the UI loop.
pub fn listen(allowed_root: PathBuf, send: impl Fn(DevEvent) + Send + 'static) {
    std::thread::Builder::new().name("native-dev-pipe".into()).spawn(move || {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        loop {
            let mut line = Vec::new();
            let read = {
                use std::io::Read;
                input.by_ref().take(65_537).read_until(b'\n', &mut line)
            };
            match read {
                Ok(0) => { send(DevEvent::Close); return; }
                Ok(_) if line.len() <= 65_536 => {}
                _ => { send(DevEvent::Error("development command exceeds 64 KiB or pipe read failed".into())); return; }
            }
            let message: serde_json::Value = match serde_json::from_slice(&line) {
                Ok(value) => value,
                Err(error) => { send(DevEvent::Error(format!("invalid development command: {error}"))); continue; }
            };
            match message["op"].as_str() {
                Some("close") => { send(DevEvent::Close); return; }
                Some("measure") => {
                    let enabled = std::env::var("CRABPAD_MEASURE").ok().as_deref() == Some("1");
                    match measurement_request(&message, enabled) {
                        Ok(id) => send(DevEvent::Measure(id)),
                        Err(error) => send(DevEvent::Error(error)),
                    }
                }
                Some("error") => send(DevEvent::Error(message["message"].as_str().unwrap_or("build failed").chars().take(8000).collect())),
                Some("update") => {
                    let root = PathBuf::from(message["root"].as_str().unwrap_or(""));
                    if !root.is_absolute() || root.parent() != Some(allowed_root.as_path()) {
                        send(DevEvent::Error("development generation must be a direct child of the project build directory".into()));
                        continue;
                    }
                    match PackageSnapshot::load(&root) {
                        Ok(snapshot) if snapshot.files.contains_key("dev.json") => send(DevEvent::Update { root, snapshot }),
                        Ok(_) => send(DevEvent::Error("development generation is missing dev.json".into())),
                        Err(error) => send(DevEvent::Error(error)),
                    }
                }
                _ => send(DevEvent::Error("unknown development command".into())),
            }
        }
    }).expect("development pipe thread");
}
