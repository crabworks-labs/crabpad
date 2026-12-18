//! Cross-platform window configuration, runtime commands, and state snapshots
//! for the standalone native runtime (`crabpad-native`).
//!
//! All window primitives are built strictly on `winit`'s cross-platform
//! `Window` / `WindowAttributes` APIs so Windows, macOS, and Linux share a
//! single contract without OS-specific leaks into the rendering layer.

use serde::{Deserialize, Serialize};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Icon, Window, WindowAttributes, WindowLevel};

pub const DEFAULT_TITLE: &str = "Native Vue";
pub const DEFAULT_WIDTH: u32 = 960;
pub const DEFAULT_HEIGHT: u32 = 640;
pub const MIN_DIMENSION: u32 = 200;
pub const MAX_DIMENSION: u32 = 4096;
pub const MAX_TITLE_LEN: usize = 512;
pub const MAX_ICON_DIMENSION: u32 = 512;
pub const MAX_ICON_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_COMMANDS_PER_FLUSH: usize = 32;

/// Resolved cross-platform window configuration parsed from `native.config.json`.
///
/// Supports both the structured `window: { ... }` section and legacy flat
/// top-level keys (`title`, `width`, `height`) for full backwards compatibility.
/// When both are present, keys inside `window` take precedence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub min_width: Option<u32>,
    pub min_height: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub resizable: bool,
    pub decorations: bool,
    pub maximized: bool,
    pub always_on_top: bool,
    pub visible: bool,
    pub center: bool,
    pub icon: Option<String>,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: DEFAULT_TITLE.to_string(),
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            resizable: true,
            decorations: true,
            maximized: false,
            always_on_top: false,
            visible: true,
            center: false,
            icon: None,
        }
    }
}

fn parse_optional_dimension(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<u32>, String> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value
        .as_u64()
        .ok_or_else(|| format!("invalid window.{key}: expected positive integer"))?;
    if raw < MIN_DIMENSION as u64 || raw > MAX_DIMENSION as u64 {
        return Err(format!(
            "invalid window.{key}: {raw} out of range ({MIN_DIMENSION}..={MAX_DIMENSION})"
        ));
    }
    Ok(Some(raw as u32))
}

fn parse_optional_bool(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<bool>, String> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_bool()
        .map(Some)
        .ok_or_else(|| format!("invalid window.{key}: expected boolean"))
}

fn validate_title(title: &str) -> Result<String, String> {
    if title.len() > MAX_TITLE_LEN {
        return Err(format!(
            "invalid window.title: exceeds {MAX_TITLE_LEN} bytes"
        ));
    }
    if title.chars().any(|c| c == '\0' || (c.is_control() && c != '\t')) {
        return Err("invalid window.title: control characters are not allowed".into());
    }
    Ok(title.to_string())
}

impl WindowConfig {
    /// Parse `WindowConfig` from a decoded `native.config.json` value.
    pub fn from_json_value(root: &serde_json::Value) -> Result<Self, String> {
        let mut cfg = Self::default();
        if root.is_null() {
            return Ok(cfg);
        }
        let Some(root_obj) = root.as_object() else {
            return Err("invalid native.config.json: expected JSON object".into());
        };

        // 1. Legacy flat top-level fields (kept clamped for compatibility with existing tests).
        if let Some(title) = root_obj.get("title").and_then(|v| v.as_str()) {
            cfg.title = validate_title(title)?;
        }
        if let Some(width) = root_obj.get("width").and_then(|v| v.as_u64()) {
            cfg.width = width.clamp(MIN_DIMENSION as u64, MAX_DIMENSION as u64) as u32;
        }
        if let Some(height) = root_obj.get("height").and_then(|v| v.as_u64()) {
            cfg.height = height.clamp(MIN_DIMENSION as u64, MAX_DIMENSION as u64) as u32;
        }

        // 2. Structured `window` object overrides legacy top-level fields.
        if let Some(window_val) = root_obj.get("window") {
            if !window_val.is_null() {
                let win = window_val
                    .as_object()
                    .ok_or_else(|| "invalid window config: expected object".to_string())?;
                if let Some(title_val) = win.get("title") {
                    if !title_val.is_null() {
                        let title = title_val
                            .as_str()
                            .ok_or_else(|| "invalid window.title: expected string".to_string())?;
                        cfg.title = validate_title(title)?;
                    }
                }
                if let Some(width) = parse_optional_dimension(win, "width")? {
                    cfg.width = width;
                }
                if let Some(height) = parse_optional_dimension(win, "height")? {
                    cfg.height = height;
                }
                if let Some(min_w) = parse_optional_dimension(win, "minWidth")? {
                    cfg.min_width = Some(min_w);
                }
                if let Some(min_h) = parse_optional_dimension(win, "minHeight")? {
                    cfg.min_height = Some(min_h);
                }
                if let Some(max_w) = parse_optional_dimension(win, "maxWidth")? {
                    cfg.max_width = Some(max_w);
                }
                if let Some(max_h) = parse_optional_dimension(win, "maxHeight")? {
                    cfg.max_height = Some(max_h);
                }
                if let Some(resizable) = parse_optional_bool(win, "resizable")? {
                    cfg.resizable = resizable;
                }
                if let Some(decorations) = parse_optional_bool(win, "decorations")? {
                    cfg.decorations = decorations;
                }
                if let Some(maximized) = parse_optional_bool(win, "maximized")? {
                    cfg.maximized = maximized;
                }
                if let Some(always_on_top) = parse_optional_bool(win, "alwaysOnTop")? {
                    cfg.always_on_top = always_on_top;
                }
                if let Some(visible) = parse_optional_bool(win, "visible")? {
                    cfg.visible = visible;
                }
                if let Some(center) = parse_optional_bool(win, "center")? {
                    cfg.center = center;
                }
                if let Some(icon_val) = win.get("icon") {
                    if !icon_val.is_null() {
                        let icon = icon_val
                            .as_str()
                            .ok_or_else(|| "invalid window.icon: expected string".to_string())?;
                        if icon.is_empty()
                            || icon.contains('\\')
                            || icon.starts_with('/')
                            || icon.split('/').any(|p| p.is_empty() || p == "." || p == "..")
                            || !icon.to_ascii_lowercase().ends_with(".png")
                        {
                            return Err("invalid window.icon: expected safe relative .png asset path".into());
                        }
                        cfg.icon = Some(icon.to_string());
                    }
                }
            }
        }

        cfg.validate_constraints()?;
        Ok(cfg)
    }

    pub fn validate_constraints(&self) -> Result<(), String> {
        if let (Some(min_w), Some(max_w)) = (self.min_width, self.max_width) {
            if min_w > max_w {
                return Err(format!(
                    "invalid window size constraints: minWidth ({min_w}) > maxWidth ({max_w})"
                ));
            }
        }
        if let (Some(min_h), Some(max_h)) = (self.min_height, self.max_height) {
            if min_h > max_h {
                return Err(format!(
                    "invalid window size constraints: minHeight ({min_h}) > maxHeight ({max_h})"
                ));
            }
        }
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Build cross-platform `winit::window::WindowAttributes` from this config.
    pub fn to_window_attributes(&self, icon: Option<Icon>) -> WindowAttributes {
        let mut attrs = Window::default_attributes()
            .with_title(&self.title)
            .with_inner_size(LogicalSize::new(self.width, self.height))
            .with_resizable(self.resizable)
            .with_decorations(self.decorations)
            .with_maximized(self.maximized)
            .with_visible(self.visible)
            .with_window_icon(icon)
            .with_window_level(if self.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        if self.min_width.is_some() || self.min_height.is_some() {
            attrs = attrs.with_min_inner_size(LogicalSize::new(
                self.min_width.unwrap_or(MIN_DIMENSION),
                self.min_height.unwrap_or(MIN_DIMENSION),
            ));
        }
        if self.max_width.is_some() || self.max_height.is_some() {
            attrs = attrs.with_max_inner_size(LogicalSize::new(
                self.max_width.unwrap_or(MAX_DIMENSION),
                self.max_height.unwrap_or(MAX_DIMENSION),
            ));
        }
        attrs
    }

    /// Apply initial centering on the primary/current monitor when `center` is true.
    pub fn apply_post_create(&self, window: &Window) {
        if self.center && !self.maximized {
            center_window(window);
        }
    }

    /// Diff-apply updated config fields to a live window during dev hot-reload.
    pub fn apply_live_update(&self, previous: &Self, window: &Window, icon: Option<Icon>) {
        if self.title != previous.title {
            window.set_title(&self.title);
        }
        if self.icon != previous.icon || icon.is_some() {
            window.set_window_icon(icon);
        }
        if self.size() != previous.size() {
            let _ = window.request_inner_size(LogicalSize::new(self.width, self.height));
        }
        if self.min_width != previous.min_width || self.min_height != previous.min_height {
            let min = (self.min_width.is_some() || self.min_height.is_some()).then(|| {
                LogicalSize::new(
                    self.min_width.unwrap_or(MIN_DIMENSION),
                    self.min_height.unwrap_or(MIN_DIMENSION),
                )
            });
            window.set_min_inner_size(min);
        }
        if self.max_width != previous.max_width || self.max_height != previous.max_height {
            let max = (self.max_width.is_some() || self.max_height.is_some()).then(|| {
                LogicalSize::new(
                    self.max_width.unwrap_or(MAX_DIMENSION),
                    self.max_height.unwrap_or(MAX_DIMENSION),
                )
            });
            window.set_max_inner_size(max);
        }
        if self.resizable != previous.resizable {
            window.set_resizable(self.resizable);
        }
        if self.decorations != previous.decorations {
            window.set_decorations(self.decorations);
        }
        if self.always_on_top != previous.always_on_top {
            window.set_window_level(if self.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        }
        if self.maximized != previous.maximized {
            window.set_maximized(self.maximized);
        }
        if self.visible != previous.visible {
            window.set_visible(self.visible);
        }
    }
}

/// Center a window on its current (or primary) monitor using winit's monitor geometry.
pub fn center_window(window: &Window) {
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor());
    let Some(monitor) = monitor else { return };
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let win_size = window.outer_size();
    let x = mon_pos.x + ((mon_size.width as i32 - win_size.width as i32) / 2).max(0);
    let y = mon_pos.y + ((mon_size.height as i32 - win_size.height as i32) / 2).max(0);
    window.set_outer_position(PhysicalPosition::new(x, y));
}

/// Authoritative snapshot of window state pushed from Rust to JS.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowStateSnapshot {
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub scale_factor: f64,
    pub maximized: bool,
    pub minimized: bool,
    pub focused: bool,
    pub decorations: bool,
    pub resizable: bool,
    pub always_on_top: bool,
    pub visible: bool,
}

impl WindowStateSnapshot {
    pub fn capture(
        window: &Window,
        title: &str,
        always_on_top: bool,
        visible: bool,
        focused: bool,
    ) -> Self {
        let scale = window.scale_factor();
        let logical = window.inner_size().to_logical::<f64>(scale);
        Self {
            title: title.to_string(),
            width: logical.width,
            height: logical.height,
            scale_factor: scale,
            maximized: window.is_maximized(),
            minimized: window.is_minimized().unwrap_or(false),
            focused,
            decorations: window.is_decorated(),
            resizable: window.is_resizable(),
            always_on_top,
            visible,
        }
    }
}

/// Runtime window command sent from JS (`crabpad.window.*`) to the native host.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum WindowCommand {
    SetTitle { title: String },
    SetSize { width: u32, height: u32 },
    SetMinSize { width: Option<u32>, height: Option<u32> },
    SetMaxSize { width: Option<u32>, height: Option<u32> },
    SetResizable { resizable: bool },
    SetDecorations { decorations: bool },
    SetAlwaysOnTop {
        #[serde(rename = "alwaysOnTop")]
        always_on_top: bool,
    },
    Minimize,
    Maximize,
    Unmaximize,
    ToggleMaximize,
    Center,
    Show,
    Hide,
    Focus,
    StartDragging,
    Close,
    Destroy,
    CloseResponse {
        #[serde(rename = "requestId")]
        request_id: u64,
        allow: bool,
    },
}

/// Outcome returned by executing a validated `WindowCommand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommandOutcome {
    None,
    StateChanged,
    RequestClose,
    ForceExit,
    CloseResponse { request_id: u64, allow: bool },
}

/// Parse and strictly validate a JSON array of window commands emitted by JS.
pub fn parse_window_commands(raw: &str) -> Result<Vec<WindowCommand>, String> {
    let commands: Vec<WindowCommand> =
        serde_json::from_str(raw).map_err(|e| format!("invalid window commands: {e}"))?;
    if commands.len() > MAX_COMMANDS_PER_FLUSH {
        return Err(format!(
            "too many window commands in one flush: {} (max {MAX_COMMANDS_PER_FLUSH})",
            commands.len()
        ));
    }
    for cmd in &commands {
        validate_command(cmd)?;
    }
    Ok(commands)
}

fn validate_dim(name: &str, value: u32) -> Result<(), String> {
    if !(MIN_DIMENSION..=MAX_DIMENSION).contains(&value) {
        return Err(format!(
            "invalid {name}: {value} out of range ({MIN_DIMENSION}..={MAX_DIMENSION})"
        ));
    }
    Ok(())
}

fn validate_command(cmd: &WindowCommand) -> Result<(), String> {
    match cmd {
        WindowCommand::SetTitle { title } => {
            validate_title(title)?;
        }
        WindowCommand::SetSize { width, height } => {
            validate_dim("width", *width)?;
            validate_dim("height", *height)?;
        }
        WindowCommand::SetMinSize { width, height } => {
            if let Some(w) = width {
                validate_dim("minWidth", *w)?;
            }
            if let Some(h) = height {
                validate_dim("minHeight", *h)?;
            }
        }
        WindowCommand::SetMaxSize { width, height } => {
            if let Some(w) = width {
                validate_dim("maxWidth", *w)?;
            }
            if let Some(h) = height {
                validate_dim("maxHeight", *h)?;
            }
        }
        WindowCommand::CloseResponse { request_id, .. } => {
            if *request_id == 0 {
                return Err("invalid closeResponse: requestId must be > 0".into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// Execute a validated `WindowCommand` against a live `winit::window::Window`.
///
/// Updates tracked host-side state fields (`title`, `always_on_top`, `visible`)
/// that winit cannot always query back synchronously across all platforms.
pub fn execute_window_command(
    window: &Window,
    cmd: &WindowCommand,
    title: &mut String,
    always_on_top: &mut bool,
    visible: &mut bool,
) -> WindowCommandOutcome {
    match cmd {
        WindowCommand::SetTitle { title: next } => {
            if title != next {
                *title = next.clone();
                window.set_title(next);
                return WindowCommandOutcome::StateChanged;
            }
            WindowCommandOutcome::None
        }
        WindowCommand::SetSize { width, height } => {
            let _ = window.request_inner_size(LogicalSize::new(*width, *height));
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::SetMinSize { width, height } => {
            let min = (width.is_some() || height.is_some()).then(|| {
                LogicalSize::new(
                    width.unwrap_or(MIN_DIMENSION),
                    height.unwrap_or(MIN_DIMENSION),
                )
            });
            window.set_min_inner_size(min);
            WindowCommandOutcome::None
        }
        WindowCommand::SetMaxSize { width, height } => {
            let max = (width.is_some() || height.is_some()).then(|| {
                LogicalSize::new(
                    width.unwrap_or(MAX_DIMENSION),
                    height.unwrap_or(MAX_DIMENSION),
                )
            });
            window.set_max_inner_size(max);
            WindowCommandOutcome::None
        }
        WindowCommand::SetResizable { resizable } => {
            window.set_resizable(*resizable);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::SetDecorations { decorations } => {
            window.set_decorations(*decorations);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::SetAlwaysOnTop { always_on_top: top } => {
            *always_on_top = *top;
            window.set_window_level(if *top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Minimize => {
            window.set_minimized(true);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Maximize => {
            window.set_maximized(true);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Unmaximize => {
            window.set_maximized(false);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::ToggleMaximize => {
            window.set_maximized(!window.is_maximized());
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Center => {
            center_window(window);
            WindowCommandOutcome::None
        }
        WindowCommand::Show => {
            *visible = true;
            window.set_visible(true);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Hide => {
            *visible = false;
            window.set_visible(false);
            WindowCommandOutcome::StateChanged
        }
        WindowCommand::Focus => {
            window.focus_window();
            WindowCommandOutcome::None
        }
        WindowCommand::StartDragging => {
            let _ = window.drag_window();
            WindowCommandOutcome::None
        }
        WindowCommand::Close => WindowCommandOutcome::RequestClose,
        WindowCommand::Destroy => WindowCommandOutcome::ForceExit,
        WindowCommand::CloseResponse { request_id, allow } => {
            WindowCommandOutcome::CloseResponse {
                request_id: *request_id,
                allow: *allow,
            }
        }
    }
}

/// Decode a PNG icon asset into a cross-platform `winit::window::Icon`.
pub fn decode_window_icon_png(bytes: &[u8]) -> Result<Icon, String> {
    if bytes.is_empty() || bytes.len() > MAX_ICON_BYTES {
        return Err(format!(
            "invalid window icon: size must be 1..={MAX_ICON_BYTES} bytes"
        ));
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND
            | png::Transformations::STRIP_16
            | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("invalid window icon PNG: {e}"))?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > MAX_ICON_DIMENSION
        || info.height > MAX_ICON_DIMENSION
    {
        return Err(format!(
            "invalid window icon dimensions: {}x{} (max {MAX_ICON_DIMENSION}x{MAX_ICON_DIMENSION})",
            info.width, info.height
        ));
    }
    let out_len = reader
        .output_buffer_size()
        .ok_or_else(|| "window icon buffer size overflow".to_string())?;
    let mut buf = vec![0u8; out_len];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("failed to decode window icon PNG: {e}"))?;
    let raw = &buf[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((frame.width * frame.height * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((frame.width * frame.height * 4) as usize);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((frame.width * frame.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("unsupported window icon color type: {other:?}")),
    };
    Icon::from_rgba(rgba, frame.width, frame.height)
        .map_err(|e| format!("failed to construct window icon: {e}"))
}

/// Convenience helper for creating a window from `WindowConfig` on an `ActiveEventLoop`.
pub fn create_configured_window(
    event_loop: &ActiveEventLoop,
    config: &WindowConfig,
    icon: Option<Icon>,
) -> Result<Window, String> {
    let window = event_loop
        .create_window(config.to_window_attributes(icon))
        .map_err(|e| format!("failed to create native window: {e}"))?;
    config.apply_post_create(&window);
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_legacy_flat_window_config_with_defaults() {
        let cfg = WindowConfig::from_json_value(&json!({
            "title": "Legacy App",
            "width": 1200,
            "height": 800
        }))
        .expect("legacy flat config");
        assert_eq!(cfg.title, "Legacy App");
        assert_eq!(cfg.width, 1200);
        assert_eq!(cfg.height, 800);
        assert!(cfg.resizable);
        assert!(cfg.decorations);
        assert!(!cfg.maximized);
        assert!(!cfg.always_on_top);
        assert!(cfg.visible);
        assert!(!cfg.center);
        assert_eq!(cfg.min_width, None);
    }

    #[test]
    fn structured_window_config_overrides_legacy_keys() {
        let cfg = WindowConfig::from_json_value(&json!({
            "title": "Old",
            "width": 600,
            "height": 400,
            "window": {
                "title": "New Shell",
                "width": 1280,
                "height": 720,
                "minWidth": 640,
                "minHeight": 480,
                "maxWidth": 1920,
                "maxHeight": 1080,
                "resizable": true,
                "decorations": false,
                "maximized": false,
                "alwaysOnTop": true,
                "visible": false,
                "center": true
            }
        }))
        .expect("structured config");
        assert_eq!(cfg.title, "New Shell");
        assert_eq!(cfg.width, 1280);
        assert_eq!(cfg.height, 720);
        assert_eq!(cfg.min_width, Some(640));
        assert_eq!(cfg.min_height, Some(480));
        assert_eq!(cfg.max_width, Some(1920));
        assert_eq!(cfg.max_height, Some(1080));
        assert!(!cfg.decorations);
        assert!(cfg.always_on_top);
        assert!(!cfg.visible);
        assert!(cfg.center);
    }

    #[test]
    fn rejects_invalid_constraints_and_types() {
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "minWidth": 900, "maxWidth": 600 }
        }))
        .is_err());
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "width": 50 }
        }))
        .is_err());
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "decorations": "yes" }
        }))
        .is_err());
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "title": "bad\x00title" }
        }))
        .is_err());
    }

    #[test]
    fn parses_and_validates_window_commands() {
        let cmds = parse_window_commands(
            r#"[
                {"op":"setTitle","title":"Demo"},
                {"op":"setSize","width":1024,"height":768},
                {"op":"setDecorations","decorations":false},
                {"op":"setAlwaysOnTop","alwaysOnTop":true},
                {"op":"toggleMaximize"},
                {"op":"startDragging"},
                {"op":"closeResponse","requestId":1,"allow":false}
            ]"#,
        )
        .expect("valid commands");
        assert_eq!(cmds.len(), 7);
        assert_eq!(
            cmds[0],
            WindowCommand::SetTitle {
                title: "Demo".into()
            }
        );
        assert_eq!(
            cmds[3],
            WindowCommand::SetAlwaysOnTop {
                always_on_top: true
            }
        );
        assert_eq!(
            cmds[6],
            WindowCommand::CloseResponse {
                request_id: 1,
                allow: false
            }
        );
    }

    #[test]
    fn rejects_malformed_or_out_of_range_window_commands() {
        assert!(parse_window_commands(r#"[{"op":"setSize","width":10,"height":500}]"#).is_err());
        assert!(parse_window_commands(r#"[{"op":"closeResponse","requestId":0,"allow":true}]"#).is_err());
        assert!(parse_window_commands(r#"[{"op":"unknownOp"}]"#).is_err());
        let too_many = format!(
            "[{}]",
            vec![r#"{"op":"minimize"}"#; MAX_COMMANDS_PER_FLUSH + 1].join(",")
        );
        assert!(parse_window_commands(&too_many).is_err());
    }

    #[test]
    fn decodes_valid_png_window_icon_and_rejects_corrupt_data() {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("png header");
            writer
                .write_image_data(&[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
                ])
                .expect("png data");
        }
        decode_window_icon_png(&png_bytes).expect("valid 2x2 RGBA PNG icon");
        assert!(decode_window_icon_png(b"not a png").is_err());
        assert!(decode_window_icon_png(&[]).is_err());
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "icon": "window-icon.png" }
        }))
        .unwrap()
        .icon
        .as_deref() == Some("window-icon.png"));
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "icon": "../escape.png" }
        }))
        .is_err());
        assert!(WindowConfig::from_json_value(&json!({
            "window": { "icon": "icon.ico" }
        }))
        .is_err());
    }
}
