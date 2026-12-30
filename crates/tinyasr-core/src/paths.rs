use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

pub const APP_DIR_NAME: &str = "omarchy-tinyasr";
pub const SOCKET_NAME: &str = "omarchy-tinyasr.sock";

pub fn config_dir() -> PathBuf {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"));
    base.join(APP_DIR_NAME)
}

pub fn data_dir() -> PathBuf {
    let base = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"));
    base.join(APP_DIR_NAME)
}

pub fn models_dir() -> PathBuf {
    if let Some(override_dir) = env::var_os("TINYASR_MODELS_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(override_dir);
    }
    data_dir().join("models")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.jsonl")
}

pub fn runtime_dir() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
}

pub fn socket_path() -> PathBuf {
    if let Some(override_sock) = env::var_os("TINYASR_SOCKET").filter(|v| !v.is_empty()) {
        return PathBuf::from(override_sock);
    }
    runtime_dir().join(SOCKET_NAME)
}

pub fn ensure_parent_dir(path: &std::path::Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}
