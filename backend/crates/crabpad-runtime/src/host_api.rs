//! Cross-platform host service RPC for the standalone native runtime:
//! - Application identity (`app.identifier`) and OS-standard data directory resolution
//! - Bounded atomic JSON KV store (`store.get` / `store.set` / `store.remove` / `store.keys` / `store.clear`)
//! - Clipboard text read/write (`clipboard.readText` / `clipboard.writeText`)
//!
//! Uses a single request/response envelope so future capabilities (save/folder dialogs,
//! notifications, custom IPC invoke) plug in without changing the runtime ABI.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};
use crate::capabilities::{CapabilityPolicy, CommandRegistry};
use crate::platform::{
    MessageBoxButtons, MessageBoxKind, MessageBoxOptions, MessageBoxOutcome, OpenFolderOptions,
    SaveFileOptions, validate_external_url,
};
use crate::window::WindowConfig;

pub const DEFAULT_APP_IDENTIFIER: &str = "crabpad.native.app";
pub const MAX_IDENTIFIER_LEN: usize = 128;
pub const MAX_REQUESTS_PER_FLUSH: usize = 64;
pub const MAX_STORE_KEYS: usize = 1024;
pub const MAX_STORE_KEY_LEN: usize = 128;
pub const MAX_STORE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CLIPBOARD_CHARS: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    pub identifier: String,
    pub name: String,
    pub version: String,
}

impl Default for AppIdentity {
    fn default() -> Self {
        Self {
            identifier: DEFAULT_APP_IDENTIFIER.to_string(),
            name: "Native Vue".to_string(),
            version: "0.1.0".to_string(),
        }
    }
}

pub fn validate_identifier(value: &str) -> Result<String, String> {
    if value.is_empty() || value.len() > MAX_IDENTIFIER_LEN {
        return Err(format!(
            "invalid app.identifier: length must be 1..={MAX_IDENTIFIER_LEN}"
        ));
    }
    if value.starts_with('.') || value.ends_with('.') || value.contains("..") {
        return Err("invalid app.identifier: leading, trailing, or consecutive dots are not allowed".into());
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("invalid app.identifier: only ASCII letters, digits, '.', '-', '_' are allowed".into());
    }
    Ok(value.to_string())
}

impl AppIdentity {
    pub fn from_json_value(root: &serde_json::Value) -> Result<Self, String> {
        let mut identity = Self::default();
        if let Some(app) = root.get("app") {
            if !app.is_null() {
                let obj = app
                    .as_object()
                    .ok_or_else(|| "invalid app config: expected object".to_string())?;
                if let Some(val) = obj.get("identifier") {
                    if !val.is_null() {
                        let raw = val
                            .as_str()
                            .ok_or_else(|| "invalid app.identifier: expected string".to_string())?;
                        identity.identifier = validate_identifier(raw)?;
                    }
                }
                if let Some(val) = obj.get("name") {
                    if !val.is_null() {
                        let raw = val
                            .as_str()
                            .ok_or_else(|| "invalid app.name: expected string".to_string())?;
                        identity.name = raw.to_string();
                    }
                }
                if let Some(val) = obj.get("version") {
                    if !val.is_null() {
                        let raw = val
                            .as_str()
                            .ok_or_else(|| "invalid app.version: expected string".to_string())?;
                        identity.version = raw.to_string();
                    }
                }
            }
        }
        Ok(identity)
    }

    /// Resolve cross-platform per-app data directory.
    /// `CRABPAD_APP_DATA_DIR` overrides the OS location for isolated testing.
    pub fn data_dir(&self) -> Result<PathBuf, String> {
        if let Ok(override_dir) = std::env::var("CRABPAD_APP_DATA_DIR") {
            let trimmed = override_dir.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(&self.identifier));
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                if !local.trim().is_empty() {
                    return Ok(PathBuf::from(local).join(&self.identifier));
                }
            }
            if let Ok(roaming) = std::env::var("APPDATA") {
                if !roaming.trim().is_empty() {
                    return Ok(PathBuf::from(roaming).join(&self.identifier));
                }
            }
            Err("cannot resolve Windows application data directory (LOCALAPPDATA/APPDATA unset)".into())
        }
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var("HOME")
                .map_err(|_| "cannot resolve macOS HOME directory".to_string())?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(&self.identifier))
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
                if !xdg.trim().is_empty() {
                    return Ok(PathBuf::from(xdg).join(&self.identifier));
                }
            }
            let home = std::env::var("HOME")
                .map_err(|_| "cannot resolve XDG_DATA_HOME or HOME directory".to_string())?;
            Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(&self.identifier))
        }
    }
}

/// Bounded persistent JSON KV store backed by `<data_dir>/store.json`.
pub struct KvStore {
    file: PathBuf,
    entries: BTreeMap<String, serde_json::Value>,
    loaded: bool,
}

impl KvStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            file: data_dir.join("store.json"),
            entries: BTreeMap::new(),
            loaded: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    fn validate_key(key: &str) -> Result<(), String> {
        if key.is_empty() || key.len() > MAX_STORE_KEY_LEN {
            return Err(format!("invalid store key length (1..={MAX_STORE_KEY_LEN})"));
        }
        if key.chars().any(|c| c.is_control()) {
            return Err("invalid store key: control characters are not allowed".into());
        }
        Ok(())
    }

    fn ensure_loaded(&mut self) -> Result<(), String> {
        if self.loaded {
            return Ok(());
        }
        if !self.file.exists() {
            self.loaded = true;
            return Ok(());
        }
        let meta = std::fs::symlink_metadata(&self.file)
            .map_err(|e| format!("cannot stat store file: {e}"))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err("store file must be a regular non-symlink file".into());
        }
        if meta.len() as usize > MAX_STORE_BYTES {
            return Err(format!("store file exceeds {MAX_STORE_BYTES} bytes"));
        }
        let bytes = std::fs::read(&self.file)
            .map_err(|e| format!("cannot read store file: {e}"))?;
        let parsed: BTreeMap<String, serde_json::Value> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("corrupted store JSON: {e}"))?;
        if parsed.len() > MAX_STORE_KEYS {
            return Err(format!("store exceeds maximum {MAX_STORE_KEYS} keys"));
        }
        self.entries = parsed;
        self.loaded = true;
        Ok(())
    }

    fn persist(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.entries)
            .map_err(|e| format!("cannot serialize store: {e}"))?;
        if bytes.len() > MAX_STORE_BYTES {
            return Err(format!("store payload exceeds {MAX_STORE_BYTES} bytes"));
        }
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create store directory: {e}"))?;
        }
        let tmp = self.file.with_extension("json.tmp");
        std::fs::write(&tmp, &bytes).map_err(|e| format!("cannot write temporary store: {e}"))?;
        // On Windows, `rename` fails if the destination exists; remove destination after tmp is written.
        #[cfg(windows)]
        if self.file.exists() {
            let _ = std::fs::remove_file(&self.file);
        }
        std::fs::rename(&tmp, &self.file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot commit store file: {e}")
        })?;
        Ok(())
    }

    pub fn get(&mut self, key: &str) -> Result<serde_json::Value, String> {
        Self::validate_key(key)?;
        self.ensure_loaded()?;
        Ok(self.entries.get(key).cloned().unwrap_or(serde_json::Value::Null))
    }

    pub fn set(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        Self::validate_key(key)?;
        self.ensure_loaded()?;
        if !self.entries.contains_key(key) && self.entries.len() >= MAX_STORE_KEYS {
            return Err(format!("store key limit ({MAX_STORE_KEYS}) reached"));
        }
        let previous = self.entries.insert(key.to_string(), value);
        if let Err(err) = self.persist() {
            match previous {
                Some(old) => {
                    self.entries.insert(key.to_string(), old);
                }
                None => {
                    self.entries.remove(key);
                }
            }
            return Err(err);
        }
        Ok(())
    }

    pub fn remove(&mut self, key: &str) -> Result<bool, String> {
        Self::validate_key(key)?;
        self.ensure_loaded()?;
        let removed = self.entries.remove(key);
        if removed.is_some() {
            if let Err(err) = self.persist() {
                if let Some(old) = removed {
                    self.entries.insert(key.to_string(), old);
                }
                return Err(err);
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn keys(&mut self) -> Result<Vec<String>, String> {
        self.ensure_loaded()?;
        Ok(self.entries.keys().cloned().collect())
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.ensure_loaded()?;
        let previous = std::mem::take(&mut self.entries);
        if let Err(err) = self.persist() {
            self.entries = previous;
            return Err(err);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct HostRequest {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HostResponse {
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl HostResponse {
    pub fn ok(id: u64, result: serde_json::Value) -> Self {
        Self {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: u64, message: impl Into<String>) -> Self {
        Self {
            id,
            ok: false,
            result: None,
            error: Some(message.into()),
        }
    }
}

pub fn parse_host_requests(raw: &str) -> Result<Vec<HostRequest>, String> {
    let requests: Vec<HostRequest> =
        serde_json::from_str(raw).map_err(|e| format!("invalid host requests: {e}"))?;
    if requests.len() > MAX_REQUESTS_PER_FLUSH {
        return Err(format!(
            "too many host requests in one flush: {} (max {MAX_REQUESTS_PER_FLUSH})",
            requests.len()
        ));
    }
    for req in &requests {
        if req.id == 0 {
            return Err("invalid host request: id must be > 0".into());
        }
        if req.method.is_empty() || req.method.len() > 64 {
            return Err("invalid host request: method length out of bounds".into());
        }
    }
    Ok(requests)
}

/// Platform service boundary used by `dispatch_host_request`.
pub trait HostPlatform {
    fn clipboard_read(&mut self) -> Result<String, String>;
    fn clipboard_write(&mut self, text: &str) -> Result<(), String>;
    fn save_file(&mut self, options: &SaveFileOptions) -> Result<Option<PathBuf>, String>;
    fn open_folder(&mut self, options: &OpenFolderOptions) -> Result<Option<PathBuf>, String>;
    fn message_box(&mut self, options: &MessageBoxOptions) -> Result<MessageBoxOutcome, String>;
    fn open_external(&mut self, url: &str) -> Result<(), String>;
}

/// Default production platform implementation backed by `crate::platform`.
pub struct SystemHostPlatform;

impl HostPlatform for SystemHostPlatform {
    fn clipboard_read(&mut self) -> Result<String, String> {
        crate::platform::clipboard_get()
    }
    fn clipboard_write(&mut self, text: &str) -> Result<(), String> {
        crate::platform::clipboard_set(text)
    }
    fn save_file(&mut self, options: &SaveFileOptions) -> Result<Option<PathBuf>, String> {
        crate::platform::save_file(options)
    }
    fn open_folder(&mut self, options: &OpenFolderOptions) -> Result<Option<PathBuf>, String> {
        crate::platform::open_folder(options)
    }
    fn message_box(&mut self, options: &MessageBoxOptions) -> Result<MessageBoxOutcome, String> {
        crate::platform::message_box(options)
    }
    fn open_external(&mut self, url: &str) -> Result<(), String> {
        crate::platform::open_external(url)
    }
}

pub struct HostContext<'a> {
    pub identity: &'a AppIdentity,
    pub args: &'a [String],
    pub owner: usize,
    pub window_label: &'a str,
    pub open_windows: &'a [String],
    pub capabilities: &'a CapabilityPolicy,
    pub commands: &'a CommandRegistry,
    pub store: &'a mut KvStore,
}

/// Side-effect requested by a host RPC to be executed by the event loop
/// (multi-window lifecycle and cross-window event bus delivery).
#[derive(Clone, Debug, PartialEq)]
pub enum HostAction {
    EmitEvent {
        target: Option<String>,
        source: String,
        event: String,
        payload: serde_json::Value,
    },
    OpenWindow {
        label: String,
        config: WindowConfig,
        route: Option<String>,
    },
    CloseWindow {
        label: String,
    },
    FocusWindow {
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostDispatchOutcome {
    pub response: HostResponse,
    pub action: Option<HostAction>,
}

pub fn validate_window_label(label: &str) -> Result<String, String> {
    if label.is_empty() || label.len() > 64 {
        return Err("invalid window label: length must be 1..=64".into());
    }
    if !label
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("invalid window label: only ASCII letters, digits, '-', '_' are allowed".into());
    }
    Ok(label.to_string())
}

pub fn validate_event_name(event: &str) -> Result<String, String> {
    if event.is_empty() || event.len() > 128 {
        return Err("invalid event name: length must be 1..=128".into());
    }
    if !event
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b':' | b'-' | b'_' | b'/'))
    {
        return Err("invalid event name: unsupported characters".into());
    }
    Ok(event.to_string())
}

fn optional_bounded_string(
    params: &serde_json::Value,
    key: &str,
    max_len: usize,
) -> Result<Option<String>, String> {
    let Some(val) = params.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let raw = val
        .as_str()
        .ok_or_else(|| format!("invalid param '{key}': expected string"))?;
    if raw.len() > max_len {
        return Err(format!("invalid param '{key}': exceeds {max_len} bytes"));
    }
    if raw.chars().any(|c| c == '\0') {
        return Err(format!("invalid param '{key}': null character not allowed"));
    }
    Ok(Some(raw.to_string()))
}

fn parse_extensions(params: &serde_json::Value) -> Result<Vec<String>, String> {
    let Some(val) = params.get("extensions") else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let arr = val
        .as_array()
        .ok_or_else(|| "invalid param 'extensions': expected string array".to_string())?;
    if arr.len() > 32 {
        return Err("invalid param 'extensions': at most 32 extensions allowed".into());
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let raw = item
            .as_str()
            .ok_or_else(|| "invalid extension entry: expected string".to_string())?
            .trim()
            .trim_start_matches('.');
        if raw.is_empty() || raw.len() > 16 || !raw.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!("invalid file extension: {raw:?}"));
        }
        out.push(raw.to_string());
    }
    Ok(out)
}

/// Dispatch a single validated host RPC request against the runtime's capability
/// policy, KV store, custom command registry, multi-window/event actions, and
/// cross-platform desktop services.
pub fn dispatch_host_request(
    request: &HostRequest,
    ctx: &mut HostContext<'_>,
    platform: &mut dyn HostPlatform,
) -> HostDispatchOutcome {
    let id = request.id;
    let reply = |response: HostResponse| HostDispatchOutcome {
        response,
        action: None,
    };

    if let Err(err) = ctx.capabilities.check_method(&request.method) {
        return reply(HostResponse::err(id, err));
    }

    match request.method.as_str() {
        "app.info" => reply(HostResponse::ok(
            id,
            serde_json::json!({
                "identifier": ctx.identity.identifier,
                "name": ctx.identity.name,
                "version": ctx.identity.version,
                "platform": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "args": ctx.args,
                "windowLabel": ctx.window_label,
            }),
        )),
        "clipboard.readText" => reply(match platform.clipboard_read() {
            Ok(text) => HostResponse::ok(id, serde_json::Value::String(text)),
            Err(err) => HostResponse::err(id, err),
        }),
        "clipboard.writeText" => {
            let Some(text) = request.params.get("text").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "clipboard.writeText requires string param 'text'",
                ));
            };
            if text.len() > MAX_CLIPBOARD_CHARS {
                return reply(HostResponse::err(id, "clipboard text exceeds size limit"));
            }
            reply(match platform.clipboard_write(text) {
                Ok(()) => HostResponse::ok(id, serde_json::Value::Null),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "store.get" => {
            let Some(key) = request.params.get("key").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(id, "store.get requires string param 'key'"));
            };
            reply(match ctx.store.get(key) {
                Ok(val) => HostResponse::ok(id, val),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "store.set" => {
            let Some(key) = request.params.get("key").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(id, "store.set requires string param 'key'"));
            };
            let value = request
                .params
                .get("value")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            reply(match ctx.store.set(key, value) {
                Ok(()) => HostResponse::ok(id, serde_json::Value::Null),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "store.remove" => {
            let Some(key) = request.params.get("key").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(id, "store.remove requires string param 'key'"));
            };
            reply(match ctx.store.remove(key) {
                Ok(removed) => HostResponse::ok(id, serde_json::Value::Bool(removed)),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "store.keys" => reply(match ctx.store.keys() {
            Ok(keys) => HostResponse::ok(id, serde_json::json!(keys)),
            Err(err) => HostResponse::err(id, err),
        }),
        "store.clear" => reply(match ctx.store.clear() {
            Ok(()) => HostResponse::ok(id, serde_json::Value::Null),
            Err(err) => HostResponse::err(id, err),
        }),
        "dialog.saveFile" => {
            let title = match optional_bounded_string(&request.params, "title", 256) {
                Ok(v) => v,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let default_name = match optional_bounded_string(&request.params, "defaultName", 256) {
                Ok(v) => v,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            if let Some(name) = default_name.as_deref() {
                if name.contains(['\\', '/']) {
                    return reply(HostResponse::err(
                        id,
                        "dialog.saveFile defaultName must be a bare filename",
                    ));
                }
            }
            let extensions = match parse_extensions(&request.params) {
                Ok(v) => v,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let options = SaveFileOptions {
                owner: ctx.owner,
                title,
                default_name,
                extensions,
            };
            reply(match platform.save_file(&options) {
                Ok(Some(path)) => HostResponse::ok(
                    id,
                    serde_json::Value::String(path.to_string_lossy().into_owned()),
                ),
                Ok(None) => HostResponse::ok(id, serde_json::Value::Null),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "dialog.openFolder" => {
            let title = match optional_bounded_string(&request.params, "title", 256) {
                Ok(v) => v,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let options = OpenFolderOptions {
                owner: ctx.owner,
                title,
            };
            reply(match platform.open_folder(&options) {
                Ok(Some(path)) => HostResponse::ok(
                    id,
                    serde_json::Value::String(path.to_string_lossy().into_owned()),
                ),
                Ok(None) => HostResponse::ok(id, serde_json::Value::Null),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "dialog.message" => {
            let title = match optional_bounded_string(&request.params, "title", 256) {
                Ok(Some(v)) => v,
                Ok(None) => ctx.identity.name.clone(),
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let message = match optional_bounded_string(&request.params, "message", 4096) {
                Ok(Some(v)) => v,
                Ok(None) => {
                    return reply(HostResponse::err(
                        id,
                        "dialog.message requires string param 'message'",
                    ));
                }
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let kind = match request
                .params
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("info")
            {
                "info" => MessageBoxKind::Info,
                "warning" => MessageBoxKind::Warning,
                "error" => MessageBoxKind::Error,
                other => {
                    return reply(HostResponse::err(
                        id,
                        format!("invalid dialog.message kind: {other}"),
                    ));
                }
            };
            let buttons = match request
                .params
                .get("buttons")
                .and_then(|v| v.as_str())
                .unwrap_or("ok")
            {
                "ok" => MessageBoxButtons::Ok,
                "okCancel" => MessageBoxButtons::OkCancel,
                "yesNo" => MessageBoxButtons::YesNo,
                other => {
                    return reply(HostResponse::err(
                        id,
                        format!("invalid dialog.message buttons: {other}"),
                    ));
                }
            };
            let options = MessageBoxOptions {
                owner: ctx.owner,
                title,
                message,
                kind,
                buttons,
            };
            reply(match platform.message_box(&options) {
                Ok(outcome) => {
                    HostResponse::ok(id, serde_json::Value::String(outcome.as_str().into()))
                }
                Err(err) => HostResponse::err(id, err),
            })
        }
        "shell.openExternal" => {
            let Some(url) = request.params.get("url").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "shell.openExternal requires string param 'url'",
                ));
            };
            let safe = match validate_external_url(url) {
                Ok(u) => u,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            reply(match platform.open_external(safe) {
                Ok(()) => HostResponse::ok(id, serde_json::Value::Null),
                Err(err) => HostResponse::err(id, err),
            })
        }
        "events.emit" => {
            let Some(raw_event) = request.params.get("event").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "events.emit requires string param 'event'",
                ));
            };
            let event = match validate_event_name(raw_event) {
                Ok(ev) => ev,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let target = match request.params.get("target") {
                None | Some(serde_json::Value::Null) => None,
                Some(v) => match v.as_str().ok_or_else(|| "events.emit target must be string".to_string()).and_then(validate_window_label) {
                    Ok(label) => Some(label),
                    Err(err) => return reply(HostResponse::err(id, err)),
                },
            };
            let payload = request
                .params
                .get("payload")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            HostDispatchOutcome {
                response: HostResponse::ok(id, serde_json::Value::Null),
                action: Some(HostAction::EmitEvent {
                    target,
                    source: ctx.window_label.to_string(),
                    event,
                    payload,
                }),
            }
        }
        "windows.list" => reply(HostResponse::ok(id, serde_json::json!(ctx.open_windows))),
        "windows.open" => {
            let Some(raw_label) = request.params.get("label").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "windows.open requires string param 'label'",
                ));
            };
            let label = match validate_window_label(raw_label) {
                Ok(l) => l,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            if label == "main" {
                return reply(HostResponse::err(
                    id,
                    "cannot open reserved 'main' window label",
                ));
            }
            if ctx.open_windows.iter().any(|existing| existing == &label) {
                return HostDispatchOutcome {
                    response: HostResponse::ok(id, serde_json::json!({ "label": label, "reused": true })),
                    action: Some(HostAction::FocusWindow { label }),
                };
            }
            let route = match optional_bounded_string(&request.params, "route", 256) {
                Ok(r) => r,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            let wrapped = serde_json::json!({ "window": request.params });
            let config = match WindowConfig::from_json_value(&wrapped) {
                Ok(cfg) => cfg,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            HostDispatchOutcome {
                response: HostResponse::ok(id, serde_json::json!({ "label": label, "reused": false })),
                action: Some(HostAction::OpenWindow { label, config, route }),
            }
        }
        "windows.close" => {
            let Some(raw_label) = request.params.get("label").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "windows.close requires string param 'label'",
                ));
            };
            let label = match validate_window_label(raw_label) {
                Ok(l) => l,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            HostDispatchOutcome {
                response: HostResponse::ok(id, serde_json::Value::Null),
                action: Some(HostAction::CloseWindow { label }),
            }
        }
        "windows.focus" => {
            let Some(raw_label) = request.params.get("label").and_then(|v| v.as_str()) else {
                return reply(HostResponse::err(
                    id,
                    "windows.focus requires string param 'label'",
                ));
            };
            let label = match validate_window_label(raw_label) {
                Ok(l) => l,
                Err(err) => return reply(HostResponse::err(id, err)),
            };
            HostDispatchOutcome {
                response: HostResponse::ok(id, serde_json::Value::Null),
                action: Some(HostAction::FocusWindow { label }),
            }
        }
        other => match ctx.commands.invoke(other, &request.params) {
            Some(Ok(result)) => reply(HostResponse::ok(id, result)),
            Some(Err(err)) => reply(HostResponse::err(id, err)),
            None => reply(HostResponse::err(id, format!("unknown host method: {other}"))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_app_identity_and_rejects_traversal() {
        let id = AppIdentity::from_json_value(&json!({
            "app": { "identifier": "com.acme.notes_1", "name": "Notes", "version": "1.2.0" }
        }))
        .expect("valid app identity");
        assert_eq!(id.identifier, "com.acme.notes_1");
        assert_eq!(id.name, "Notes");
        assert_eq!(id.version, "1.2.0");

        for bad in ["", "..", "a..b", ".hidden", "bad/slash", "bad space"] {
            assert!(
                AppIdentity::from_json_value(&json!({ "app": { "identifier": bad } })).is_err(),
                "expected invalid identifier: {bad}"
            );
        }
    }

    fn test_scratch_dir(prefix: &str) -> PathBuf {
        let base = std::env::var_os("CRABPAD_TEST_TMP")
            .or_else(|| std::env::var_os("CARGO_TARGET_TMPDIR"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let target = std::env::var_os("CARGO_TARGET_DIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
                target.join("tmp")
            });
        base.join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    struct MockPlatform {
        clipboard: String,
        opened_urls: Vec<String>,
    }

    impl HostPlatform for MockPlatform {
        fn clipboard_read(&mut self) -> Result<String, String> {
            Ok(self.clipboard.clone())
        }
        fn clipboard_write(&mut self, text: &str) -> Result<(), String> {
            self.clipboard = text.to_string();
            Ok(())
        }
        fn save_file(&mut self, options: &SaveFileOptions) -> Result<Option<PathBuf>, String> {
            Ok(Some(PathBuf::from(
                options.default_name.as_deref().unwrap_or("saved.txt"),
            )))
        }
        fn open_folder(&mut self, _options: &OpenFolderOptions) -> Result<Option<PathBuf>, String> {
            Ok(Some(PathBuf::from("/workspace/demo")))
        }
        fn message_box(&mut self, options: &MessageBoxOptions) -> Result<MessageBoxOutcome, String> {
            Ok(match options.buttons {
                MessageBoxButtons::YesNo => MessageBoxOutcome::Yes,
                _ => MessageBoxOutcome::Ok,
            })
        }
        fn open_external(&mut self, url: &str) -> Result<(), String> {
            self.opened_urls.push(url.to_string());
            Ok(())
        }
    }

    #[test]
    fn kv_store_persists_across_reloads_and_dispatches_rpc() {
        let dir = test_scratch_dir("crabpad-kv-test");
        let identity = AppIdentity {
            identifier: "com.acme.test".into(),
            name: "Acme Test".into(),
            version: "2.0.0".into(),
        };
        let args = vec!["--file".to_string(), "notes.md".to_string()];
        let open_windows = vec!["main".to_string()];
        let caps = CapabilityPolicy::allow_all();
        let mut commands = CommandRegistry::new();
        commands
            .register("calc.double", |params| {
                let n = params["n"].as_i64().unwrap_or(0);
                Ok(json!(n * 2))
            })
            .unwrap();
        let mut store = KvStore::new(dir.clone());
        let mut platform = MockPlatform {
            clipboard: "initial".into(),
            opened_urls: Vec::new(),
        };

        let mut ctx = HostContext {
            identity: &identity,
            args: &args,
            owner: 0,
            window_label: "main",
            open_windows: &open_windows,
            capabilities: &caps,
            commands: &commands,
            store: &mut store,
        };

        let r1 = dispatch_host_request(
            &HostRequest {
                id: 1,
                method: "store.set".into(),
                params: json!({ "key": "theme", "value": "dark" }),
            },
            &mut ctx,
            &mut platform,
        )
        .response;
        assert!(r1.ok, "r1 failed: {:?}", r1.error);

        let r2 = dispatch_host_request(
            &HostRequest {
                id: 2,
                method: "clipboard.writeText".into(),
                params: json!({ "text": "hello desktop" }),
            },
            &mut ctx,
            &mut platform,
        )
        .response;
        assert!(r2.ok);
        assert_eq!(platform.clipboard, "hello desktop");

        // Fresh KvStore instance must read persisted JSON from disk.
        let mut reloaded = KvStore::new(dir.clone());
        let mut ctx2 = HostContext {
            identity: &identity,
            args: &args,
            owner: 0,
            window_label: "main",
            open_windows: &open_windows,
            capabilities: &caps,
            commands: &commands,
            store: &mut reloaded,
        };
        let r3 = dispatch_host_request(
            &HostRequest {
                id: 3,
                method: "store.get".into(),
                params: json!({ "key": "theme" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(r3.ok);
        assert_eq!(r3.result, Some(json!("dark")));

        let r4 = dispatch_host_request(
            &HostRequest {
                id: 4,
                method: "store.keys".into(),
                params: json!({}),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert_eq!(r4.result, Some(json!(["theme"])));

        let r5 = dispatch_host_request(
            &HostRequest {
                id: 5,
                method: "store.remove".into(),
                params: json!({ "key": "theme" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert_eq!(r5.result, Some(json!(true)));

        let r_info = dispatch_host_request(
            &HostRequest {
                id: 6,
                method: "app.info".into(),
                params: json!({}),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(r_info.ok);
        let info = r_info.result.unwrap();
        assert_eq!(info["identifier"], "com.acme.test");
        assert_eq!(info["args"], json!(["--file", "notes.md"]));
        assert_eq!(info["windowLabel"], "main");

        let r_save = dispatch_host_request(
            &HostRequest {
                id: 7,
                method: "dialog.saveFile".into(),
                params: json!({ "defaultName": "report.md", "extensions": ["md", "txt"] }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert_eq!(r_save.result, Some(json!("report.md")));

        let r_folder = dispatch_host_request(
            &HostRequest {
                id: 8,
                method: "dialog.openFolder".into(),
                params: json!({ "title": "Choose Project" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert_eq!(r_folder.result, Some(json!("/workspace/demo")));

        let r_msg = dispatch_host_request(
            &HostRequest {
                id: 9,
                method: "dialog.message".into(),
                params: json!({ "message": "Continue?", "kind": "warning", "buttons": "yesNo" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert_eq!(r_msg.result, Some(json!("yes")));

        let r_url = dispatch_host_request(
            &HostRequest {
                id: 10,
                method: "shell.openExternal".into(),
                params: json!({ "url": "https://crabpad.dev/docs" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(r_url.ok);
        assert_eq!(platform.opened_urls, vec!["https://crabpad.dev/docs"]);

        let r_bad_url = dispatch_host_request(
            &HostRequest {
                id: 11,
                method: "shell.openExternal".into(),
                params: json!({ "url": "file:///etc/passwd" }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(!r_bad_url.ok);

        let r_custom = dispatch_host_request(
            &HostRequest {
                id: 12,
                method: "calc.double".into(),
                params: json!({ "n": 21 }),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(r_custom.ok);
        assert_eq!(r_custom.result, Some(json!(42)));

        let r_event = dispatch_host_request(
            &HostRequest {
                id: 13,
                method: "events.emit".into(),
                params: json!({ "event": "doc:saved", "target": "settings", "payload": { "ok": true } }),
            },
            &mut ctx2,
            &mut platform,
        );
        assert!(r_event.response.ok);
        assert_eq!(
            r_event.action,
            Some(HostAction::EmitEvent {
                target: Some("settings".into()),
                source: "main".into(),
                event: "doc:saved".into(),
                payload: json!({ "ok": true }),
            })
        );

        let r_win = dispatch_host_request(
            &HostRequest {
                id: 14,
                method: "windows.open".into(),
                params: json!({ "label": "settings", "title": "Settings", "width": 640, "height": 480, "route": "/settings" }),
            },
            &mut ctx2,
            &mut platform,
        );
        assert!(r_win.response.ok);
        assert!(matches!(r_win.action, Some(HostAction::OpenWindow { ref label, ref route, .. }) if label == "settings" && route.as_deref() == Some("/settings")));

        let r_unknown = dispatch_host_request(
            &HostRequest {
                id: 16,
                method: "unknown.op".into(),
                params: json!({}),
            },
            &mut ctx2,
            &mut platform,
        )
        .response;
        assert!(!r_unknown.ok);

        let restricted = CapabilityPolicy::from_grants(["app"]).unwrap();
        let mut ctx_restricted = HostContext {
            identity: &identity,
            args: &args,
            owner: 0,
            window_label: "main",
            open_windows: &open_windows,
            capabilities: &restricted,
            commands: &commands,
            store: &mut reloaded,
        };
        let r_denied = dispatch_host_request(
            &HostRequest {
                id: 15,
                method: "store.get".into(),
                params: json!({ "key": "theme" }),
            },
            &mut ctx_restricted,
            &mut platform,
        )
        .response;
        assert!(!r_denied.ok);
        assert!(r_denied.error.unwrap().contains("permission denied"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
