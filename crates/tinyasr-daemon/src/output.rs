use crate::audio::has_binary;
use std::io::Write;
use std::process::{Command, Stdio};
use tinyasr_core::settings::OutputMode;

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    if !has_binary("wl-copy") {
        return Err("wl-copy not found in PATH".into());
    }
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn wl-copy: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("failed to write to wl-copy: {e}"))?;
    }
    let status = child
        .wait()
        .map_err(|e| format!("wl-copy wait failed: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wl-copy exited with {status}"))
    }
}

pub fn type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    if !has_binary("wtype") {
        return Err("wtype not found in PATH".into());
    }

    let lines: Vec<&str> = text.split('\n').collect();
    let mut cmd = Command::new("wtype");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            cmd.args(["-k", "Return"]);
        }
        if !line.is_empty() {
            cmd.args(["--", line]);
        }
    }

    let status = cmd
        .status()
        .map_err(|e| format!("failed to invoke wtype: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wtype exited with {status}"))
    }
}

pub fn paste_via_shortcut() -> Result<(), String> {
    if !has_binary("wtype") {
        return Err("wtype not found in PATH".into());
    }
    let status = Command::new("wtype")
        .args(["-M", "ctrl", "-k", "v", "-m", "ctrl"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("failed to invoke wtype paste: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("wtype paste exited with {status}"))
    }
}

pub fn deliver_transcript(text: &str, mode: &OutputMode) -> Result<(), String> {
    if text.trim().is_empty() {
        return Ok(());
    }
    match mode {
        OutputMode::TypeAndCopy => {
            let _ = copy_to_clipboard(text);
            type_text(text)
        }
        OutputMode::TypeOnly => type_text(text),
        OutputMode::CopyOnly => copy_to_clipboard(text),
        OutputMode::PasteShortcut => {
            copy_to_clipboard(text)?;
            std::thread::sleep(std::time::Duration::from_millis(40));
            paste_via_shortcut()
        }
    }
}

pub fn send_notification(title: &str, body: &str) {
    let clean_title: String = title.chars().take(80).collect();
    let clean_body: String = body.chars().take(240).collect();
    if has_binary("omarchy-notification-send") {
        let _ = Command::new("omarchy-notification-send")
            .args([clean_title.as_str(), clean_body.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else if has_binary("notify-send") {
        let _ = Command::new("notify-send")
            .args([clean_title.as_str(), clean_body.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Optional opt-in local LLM rewrite (only when user explicitly configures both endpoint URL and mode prompt).
pub fn optional_llm_rewrite(url: &str, model: &str, prompt: &str, text: &str) -> Option<String> {
    let url = url.trim();
    let prompt = prompt.trim();
    if url.is_empty() || prompt.is_empty() || text.trim().is_empty() {
        return None;
    }
    let allowed = url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
        || url.starts_with("http://[::1]")
        || url.starts_with("https://");
    if !allowed || !has_binary("curl") {
        return None;
    }

    let payload = serde_json::json!({
        "model": if model.trim().is_empty() { "default" } else { model.trim() },
        "temperature": 0.1,
        "messages": [
            { "role": "system", "content": prompt },
            { "role": "user", "content": text }
        ]
    });

    let mut child = Command::new("curl")
        .args([
            "-fsS",
            "--max-time",
            "15",
            "-H",
            "Content-Type: application/json",
            "-d",
            "@-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let rewritten = val
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if rewritten.is_empty() {
        None
    } else {
        Some(rewritten)
    }
}
