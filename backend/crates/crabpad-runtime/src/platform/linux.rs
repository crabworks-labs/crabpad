//! Linux / Unix desktop backend using standard freedesktop / desktop tools
//! (`wl-copy`/`wl-paste`, `xclip`/`xsel`, `gsettings`, `zenity`/`kdialog`, `xdg-open`).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::{
    MessageBoxButtons, MessageBoxKind, MessageBoxOptions, MessageBoxOutcome, OpenFolderOptions,
    SaveFileOptions, validate_external_url,
};

fn try_read_cmd(program: &str, args: &[&str]) -> Option<Result<String, String>> {
    match Command::new(program).args(args).output() {
        Ok(out) if out.status.success() => Some(
            String::from_utf8(out.stdout)
                .map_err(|e| format!("{program} output is not valid UTF-8: {e}")),
        ),
        Ok(_) => None,
        Err(_) => None,
    }
}

fn try_write_cmd(program: &str, args: &[&str], text: &str) -> Option<Result<(), String>> {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .spawn()
    else {
        return None;
    };
    if let Some(mut stdin) = child.stdin.take() {
        if let Err(e) = stdin.write_all(text.as_bytes()) {
            return Some(Err(format!("{program} write failed: {e}")));
        }
    }
    match child.wait() {
        Ok(status) if status.success() => Some(Ok(())),
        Ok(status) => Some(Err(format!("{program} exited with {status}"))),
        Err(e) => Some(Err(format!("{program} wait failed: {e}"))),
    }
}

pub fn clipboard_get() -> Result<String, String> {
    if let Some(res) = try_read_cmd("wl-paste", &["--no-newline"]) {
        return res;
    }
    if let Some(res) = try_read_cmd("xclip", &["-selection", "clipboard", "-o"]) {
        return res;
    }
    if let Some(res) = try_read_cmd("xsel", &["--clipboard", "--output"]) {
        return res;
    }
    Err("clipboard requires wl-paste, xclip, or xsel on Linux".into())
}

pub fn clipboard_set(text: &str) -> Result<(), String> {
    if let Some(res) = try_write_cmd("wl-copy", &[], text) {
        return res;
    }
    if let Some(res) = try_write_cmd("xclip", &["-selection", "clipboard"], text) {
        return res;
    }
    if let Some(res) = try_write_cmd("xsel", &["--clipboard", "--input"], text) {
        return res;
    }
    Err("clipboard requires wl-copy, xclip, or xsel on Linux".into())
}

pub fn reduced_motion() -> Result<bool, String> {
    if let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
    {
        if out.status.success() {
            let value = String::from_utf8_lossy(&out.stdout);
            if value.trim() == "false" {
                return Ok(true);
            }
            if value.trim() == "true" {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

pub fn cursor_in_client(_window: &winit::window::Window) -> Result<[f32; 2], String> {
    Ok([0.0, 0.0])
}

pub fn file_dialog_owner(_window: &winit::window::Window) -> Result<usize, String> {
    Ok(1)
}

pub fn pick_files(
    options: &crate::input::file_picker::PickerOptions,
) -> Result<Option<Vec<PathBuf>>, String> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--separator=\n"]);
    if options.multiple {
        cmd.arg("--multiple");
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Linux file picker requires zenity: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect();
    Ok((!paths.is_empty()).then_some(paths))
}

pub fn save_file(options: &SaveFileOptions) -> Result<Option<PathBuf>, String> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--save", "--confirm-overwrite"]);
    if let Some(title) = options.title.as_deref() {
        cmd.arg(format!("--title={title}"));
    }
    if let Some(default_name) = options.default_name.as_deref() {
        cmd.arg(format!("--filename={default_name}"));
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Linux save dialog requires zenity: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

pub fn open_folder(options: &OpenFolderOptions) -> Result<Option<PathBuf>, String> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--directory"]);
    if let Some(title) = options.title.as_deref() {
        cmd.arg(format!("--title={title}"));
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Linux folder dialog requires zenity: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

pub fn message_box(options: &MessageBoxOptions) -> Result<MessageBoxOutcome, String> {
    let mut cmd = Command::new("zenity");
    match options.buttons {
        MessageBoxButtons::Ok => {
            cmd.arg(match options.kind {
                MessageBoxKind::Info => "--info",
                MessageBoxKind::Warning => "--warning",
                MessageBoxKind::Error => "--error",
            });
        }
        MessageBoxButtons::OkCancel | MessageBoxButtons::YesNo => {
            cmd.arg("--question");
        }
    }
    cmd.arg(format!("--title={}", options.title));
    cmd.arg(format!("--text={}", options.message));
    let status = cmd
        .status()
        .map_err(|e| format!("Linux message dialog requires zenity: {e}"))?;
    Ok(match (options.buttons, status.success()) {
        (MessageBoxButtons::Ok, _) => MessageBoxOutcome::Ok,
        (MessageBoxButtons::OkCancel, true) => MessageBoxOutcome::Ok,
        (MessageBoxButtons::OkCancel, false) => MessageBoxOutcome::Cancel,
        (MessageBoxButtons::YesNo, true) => MessageBoxOutcome::Yes,
        (MessageBoxButtons::YesNo, false) => MessageBoxOutcome::No,
    })
}

pub fn open_external(url: &str) -> Result<(), String> {
    let safe = validate_external_url(url)?;
    let status = Command::new("xdg-open")
        .arg(safe)
        .status()
        .map_err(|e| format!("xdg-open failed: {e}"))?;
    if !status.success() {
        return Err(format!("xdg-open exited with {status}"));
    }
    Ok(())
}
