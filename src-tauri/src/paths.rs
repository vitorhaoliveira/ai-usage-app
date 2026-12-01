use std::{io, path::PathBuf};

fn required(path: Option<PathBuf>) -> io::Result<PathBuf> {
    path.ok_or_else(|| io::Error::other("user directory not found"))
}

pub fn claude_dir() -> io::Result<PathBuf> {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => Ok(dir.into()),
        None => Ok(required(dirs::home_dir())?.join(".claude")),
    }
}

pub fn codex_dir() -> io::Result<PathBuf> {
    match std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => Ok(dir.into()),
        None => Ok(required(dirs::home_dir())?.join(".codex")),
    }
}

pub fn cursor_db() -> io::Result<PathBuf> {
    Ok(required(dirs::config_dir())?.join("Cursor/User/globalStorage/state.vscdb"))
}

/// A file in the app's own data directory.
pub fn data_file(name: &str) -> io::Result<PathBuf> {
    let base = match std::env::var_os("AI_USAGE_DATA_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => dir.into(),
        None => required(dirs::data_local_dir())?.join("dev.aiusage.app"),
    };
    Ok(base.join(name))
}

pub fn limits_file() -> io::Result<PathBuf> {
    data_file("claude-limits.json")
}
