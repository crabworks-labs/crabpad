//! Declarative capability security model and extensible custom command registry
//! for the CrabPad Native SDK runtime.
//!
//! Aligns with Tauri v2's capability philosophy:
//! - When `capabilities` is omitted in `crabpad.config.cjs`, all built-in desktop
//!   capabilities remain allowed for backwards compatibility.
//! - When `capabilities` is explicitly declared as an array, every host RPC method
//!   and window control batch is checked against the declared allowlist before execution.

use std::collections::{BTreeMap, BTreeSet};

pub const BUILTIN_CAPABILITIES: &[&str] = &[
    "window",
    "windows",
    "clipboard",
    "store",
    "dialog",
    "shell",
    "app",
    "events",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityPolicy {
    restricted: bool,
    grants: BTreeSet<String>,
}

impl Default for CapabilityPolicy {
    fn default() -> Self {
        Self::allow_all()
    }
}

pub fn validate_capability_entry(entry: &str) -> Result<String, String> {
    let trimmed = entry.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("invalid capability: length must be 1..=128".into());
    }
    if BUILTIN_CAPABILITIES.contains(&trimmed) || trimmed == "invoke:*" {
        return Ok(trimmed.to_string());
    }
    if let Some(target) = trimmed.strip_prefix("invoke:") {
        if target.is_empty()
            || target.starts_with('.')
            || target.ends_with('.')
            || target.contains("..")
            || !target
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(format!("invalid invoke capability scope: {trimmed:?}"));
        }
        return Ok(trimmed.to_string());
    }
    Err(format!(
        "unknown capability: {trimmed:?}; expected one of {:?} or 'invoke:<command|namespace|*>'",
        BUILTIN_CAPABILITIES
    ))
}

impl CapabilityPolicy {
    pub fn allow_all() -> Self {
        Self {
            restricted: false,
            grants: BTreeSet::new(),
        }
    }

    pub fn from_grants<I, S>(grants: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut parsed = BTreeSet::new();
        for item in grants {
            parsed.insert(validate_capability_entry(item.as_ref())?);
        }
        Ok(Self {
            restricted: true,
            grants: parsed,
        })
    }

    pub fn from_json_value(root: &serde_json::Value) -> Result<Self, String> {
        let Some(value) = root.get("capabilities") else {
            return Ok(Self::allow_all());
        };
        if value.is_null() {
            return Ok(Self::allow_all());
        }
        let arr = value
            .as_array()
            .ok_or_else(|| "invalid capabilities config: expected string array".to_string())?;
        let mut items = Vec::with_capacity(arr.len());
        for entry in arr {
            let text = entry
                .as_str()
                .ok_or_else(|| "invalid capability entry: expected string".to_string())?;
            items.push(text);
        }
        Self::from_grants(items)
    }

    pub fn is_restricted(&self) -> bool {
        self.restricted
    }

    pub fn allows_window_controls(&self) -> bool {
        !self.restricted || self.grants.contains("window")
    }

    /// Check whether a built-in host RPC method or custom `invoke` command is allowed.
    pub fn check_method(&self, method: &str) -> Result<(), String> {
        if !self.restricted {
            return Ok(());
        }
        if let Some(scope) = builtin_scope_for_method(method) {
            if self.grants.contains(scope) {
                return Ok(());
            }
            return Err(format!(
                "permission denied: capability '{scope}' is not granted for '{method}'"
            ));
        }
        if self.grants.contains("invoke:*") {
            return Ok(());
        }
        if self.grants.contains(&format!("invoke:{method}")) {
            return Ok(());
        }
        if let Some((ns, _)) = method.split_once('.') {
            if self.grants.contains(&format!("invoke:{ns}")) {
                return Ok(());
            }
        }
        Err(format!(
            "permission denied: capability 'invoke:{method}' is not granted"
        ))
    }
}

fn builtin_scope_for_method(method: &str) -> Option<&'static str> {
    let (prefix, _) = method.split_once('.')?;
    match prefix {
        "clipboard" => Some("clipboard"),
        "store" => Some("store"),
        "dialog" => Some("dialog"),
        "shell" => Some("shell"),
        "app" => Some("app"),
        "events" => Some("events"),
        "windows" => Some("windows"),
        _ => None,
    }
}

/// Extensible command handler signature for custom Rust host integrations.
pub type CommandHandler =
    Box<dyn Fn(&serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync>;

/// Registry for custom `crabpad.invoke(command, params)` backend handlers.
#[derive(Default)]
pub struct CommandRegistry {
    handlers: BTreeMap<String, CommandHandler>,
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F>(&mut self, name: impl Into<String>, handler: F) -> Result<(), String>
    where
        F: Fn(&serde_json::Value) -> Result<serde_json::Value, String> + Send + Sync + 'static,
    {
        let name = name.into();
        if name.is_empty()
            || name.len() > 64
            || name.starts_with('.')
            || name.ends_with('.')
            || name.contains("..")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(format!("invalid command name: {name:?}"));
        }
        if builtin_scope_for_method(&name).is_some() {
            return Err(format!(
                "cannot override reserved built-in namespace command: {name}"
            ));
        }
        self.handlers.insert(name, Box::new(handler));
        Ok(())
    }

    pub fn invoke(
        &self,
        name: &str,
        params: &serde_json::Value,
    ) -> Option<Result<serde_json::Value, String>> {
        self.handlers.get(name).map(|handler| handler(params))
    }

    pub fn names(&self) -> Vec<String> {
        self.handlers.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn default_policy_allows_all_and_explicit_policy_enforces_least_privilege() {
        let open = CapabilityPolicy::from_json_value(&json!({})).unwrap();
        assert!(!open.is_restricted());
        assert!(open.allows_window_controls());
        assert!(open.check_method("store.set").is_ok());
        assert!(open.check_method("custom.ping").is_ok());

        let strict = CapabilityPolicy::from_json_value(&json!({
            "capabilities": ["app", "events", "invoke:math", "invoke:plugin.echo"]
        }))
        .unwrap();
        assert!(strict.is_restricted());
        assert!(!strict.allows_window_controls());
        assert!(strict.check_method("app.info").is_ok());
        assert!(strict.check_method("events.emit").is_ok());
        assert!(strict.check_method("store.set").is_err());
        assert!(strict.check_method("shell.openExternal").is_err());
        assert!(strict.check_method("math.add").is_ok());
        assert!(strict.check_method("plugin.echo").is_ok());
        assert!(strict.check_method("plugin.secret").is_err());
    }

    #[test]
    fn rejects_invalid_capabilities_and_reserved_custom_commands() {
        assert!(CapabilityPolicy::from_json_value(&json!({
            "capabilities": ["unknown.cap"]
        }))
        .is_err());
        assert!(CapabilityPolicy::from_json_value(&json!({
            "capabilities": ["invoke:../bad"]
        }))
        .is_err());

        let mut reg = CommandRegistry::new();
        assert!(reg.register("store.get", |_| Ok(json!(null))).is_err());
        reg.register("math.add", |p| {
            let a = p["a"].as_i64().unwrap_or(0);
            let b = p["b"].as_i64().unwrap_or(0);
            Ok(json!(a + b))
        })
        .expect("register custom command");
        assert_eq!(
            reg.invoke("math.add", &json!({ "a": 2, "b": 3 })).unwrap().unwrap(),
            json!(5)
        );
    }
}
