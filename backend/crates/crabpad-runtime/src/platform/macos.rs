//! macOS platform backend using native system tools (`pbcopy`/`pbpaste`,
//! `defaults`, `osascript`, `/usr/bin/open`).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::{
    MessageBoxButtons, MessageBoxKind, MessageBoxOptions, MessageBoxOutcome, OpenFolderOptions,
    SaveFileOptions, validate_external_url,
};

fn escape_applescript(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn clipboard_get() -> Result<String, String> {
    let output = Command::new("/usr/bin/pbpaste")
        .output()
        .map_err(|e| format!("pbpaste failed: {e}"))?;
    if !output.status.success() {
        return Err(format!("pbpaste exited with {}", output.status));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("clipboard is not valid UTF-8: {e}"))
}

pub fn clipboard_set(text: &str) -> Result<(), String> {
    let mut child = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("pbcopy failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("pbcopy write failed: {e}"))?;
    }
    let status = child.wait().map_err(|e| format!("pbcopy wait failed: {e}"))?;
    if !status.success() {
        return Err(format!("pbcopy exited with {status}"));
    }
    Ok(())
}

pub fn reduced_motion() -> Result<bool, String> {
    let output = Command::new("/usr/bin/defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .map_err(|e| format!("cannot read macOS reduceMotion preference: {e}"))?;
    if !output.status.success() {
        return Ok(false);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(matches!(stdout.trim(), "1" | "true" | "YES"))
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
    let multi = if options.multiple {
        " with multiple selections allowed"
    } else {
        ""
    };
    let script = format!(
        "set chosen to choose file{multi}\n\
         if class of chosen is list then\n\
           set out to \"\"\n\
           repeat with itemRef in chosen\n\
             set out to out & (POSIX path of itemRef) & linefeed\n\
           end repeat\n\
           return out\n\
         else\n\
           return POSIX path of chosen\n\
         end if"
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("macOS file dialog failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") {
            return Ok(None);
        }
        return Err(format!("macOS file dialog failed: {}", stderr.trim()));
    }
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        Ok(None)
    } else {
        Ok(Some(paths))
    }
}

pub fn save_file(options: &SaveFileOptions) -> Result<Option<PathBuf>, String> {
    let mut script = String::from("POSIX path of (choose file name");
    if let Some(title) = options.title.as_deref() {
        script.push_str(&format!(" with prompt \"{}\"", escape_applescript(title)));
    }
    if let Some(default_name) = options.default_name.as_deref() {
        script.push_str(&format!(
            " default name \"{}\"",
            escape_applescript(default_name)
        ));
    }
    script.push(')');
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("macOS save dialog failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") {
            return Ok(None);
        }
        return Err(format!("macOS save dialog failed: {}", stderr.trim()));
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

pub fn open_folder(options: &OpenFolderOptions) -> Result<Option<PathBuf>, String> {
    let mut script = String::from("POSIX path of (choose folder");
    if let Some(title) = options.title.as_deref() {
        script.push_str(&format!(" with prompt \"{}\"", escape_applescript(title)));
    }
    script.push(')');
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("macOS folder dialog failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") {
            return Ok(None);
        }
        return Err(format!("macOS folder dialog failed: {}", stderr.trim()));
    }
    let chosen = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
}

pub fn message_box(options: &MessageBoxOptions) -> Result<MessageBoxOutcome, String> {
    let icon = match options.kind {
        MessageBoxKind::Info => "note",
        MessageBoxKind::Warning => "caution",
        MessageBoxKind::Error => "stop",
    };
    let buttons = match options.buttons {
        MessageBoxButtons::Ok => r#"{"OK"} default button "OK""#,
        MessageBoxButtons::OkCancel => r#"{"Cancel", "OK"} default button "OK""#,
        MessageBoxButtons::YesNo => r#"{"No", "Yes"} default button "Yes""#,
    };
    let script = format!(
        "button returned of (display dialog \"{}\" with title \"{}\" with icon {icon} buttons {buttons})",
        escape_applescript(&options.message),
        escape_applescript(&options.title),
    );
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|e| format!("macOS alert dialog failed: {e}"))?;
    if !output.status.success() {
        return Ok(MessageBoxOutcome::Cancel);
    }
    match String::from_utf8_lossy(&output.stdout).trim() {
        "OK" => Ok(MessageBoxOutcome::Ok),
        "Yes" => Ok(MessageBoxOutcome::Yes),
        "No" => Ok(MessageBoxOutcome::No),
        _ => Ok(MessageBoxOutcome::Cancel),
    }
}

pub fn open_external(url: &str) -> Result<(), String> {
    let safe = validate_external_url(url)?;
    let status = Command::new("/usr/bin/open")
        .arg(safe)
        .status()
        .map_err(|e| format!("macOS open failed: {e}"))?;
    if !status.success() {
        return Err(format!("macOS open exited with {status}"));
    }
    Ok(())
}
