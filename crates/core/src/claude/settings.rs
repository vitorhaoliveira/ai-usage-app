//! Turns the status line on and off in `settings.json` without touching other keys.

use crate::{
    domain::LimitsSource,
    error::{Error, Result},
    fsutil,
};
use serde_json::{Map, Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const KEY: &str = "statusLine";

fn read(path: &Path) -> Result<Option<Map<String, Value>>> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(map)) => Ok(Some(map)),
        Ok(_) => Err(Error::NotAnObject(path.to_owned())),
        Err(source) => Err(Error::Json {
            path: path.to_owned(),
            source,
        }),
    }
}

fn write(path: &Path, map: Map<String, Value>) -> Result<()> {
    // settings.json may be a symlink into a dotfiles repository.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if target.exists() {
        fs::copy(&target, backup_path(&target))?;
    }
    let text = format!("{:#}\n", Value::Object(map));
    Ok(fsutil::write_atomic(&target, text.as_bytes())?)
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_extension("json.ai-usage.bak")
}

fn is_ours(v: &Value) -> bool {
    v.get("command").and_then(Value::as_str).is_some_and(|c| {
        c.ends_with("/ai-usage\" statusline") || c.ends_with("/ai-usage.exe\" statusline")
    })
}

fn target_exists(v: &Value) -> bool {
    let command = v.get("command").and_then(Value::as_str).unwrap_or_default();
    let quoted = command
        .strip_prefix('"')
        .and_then(|c| c.strip_suffix("\" statusline"));
    quoted.is_some_and(|p| Path::new(&unescape(p)).is_file())
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        out.extend(if c == '\\' { chars.next() } else { Some(c) });
    }
    out
}

/// A disk image or a Gatekeeper translocation path disappears after the app closes.
pub fn is_temporary(exe: &Path) -> bool {
    cfg!(target_os = "macos")
        && (exe.starts_with("/Volumes") || exe.to_string_lossy().contains("/AppTranslocation/"))
}

fn classify(map: &Map<String, Value>) -> LimitsSource {
    match map.get(KEY) {
        None | Some(Value::Null) => LimitsSource::Disabled,
        Some(v) if is_ours(v) => LimitsSource::Enabled,
        Some(_) => LimitsSource::Conflict,
    }
}

pub fn status(path: &Path) -> Result<LimitsSource> {
    let map = read(path)?.unwrap_or_default();
    Ok(match classify(&map) {
        // The app was moved or deleted: offer to enable it again from where it is now.
        LimitsSource::Enabled if !map.get(KEY).is_some_and(target_exists) => LimitsSource::Disabled,
        other => other,
    })
}

pub fn enable(path: &Path, exe: &Path) -> Result<()> {
    if is_temporary(exe) {
        return Err(Error::TemporaryLocation);
    }
    let mut map = read(path)?.unwrap_or_default();
    if classify(&map) == LimitsSource::Conflict {
        return Err(Error::StatusLineConflict);
    }
    // Claude Code runs it through a POSIX shell on Windows too (Git Bash).
    let exe = exe.to_string_lossy().replace('\\', "/");
    let exe = exe
        .replace('$', "\\$")
        .replace('`', "\\`")
        .replace('"', "\\\"");
    map.insert(
        KEY.into(),
        json!({"type": "command", "command": format!("\"{exe}\" statusline")}),
    );
    write(path, map)
}

pub fn disable(path: &Path) -> Result<()> {
    let Some(mut map) = read(path)? else {
        return Ok(());
    };
    match classify(&map) {
        LimitsSource::Enabled => {
            map.shift_remove(KEY);
            write(path, map)
        }
        LimitsSource::Disabled | LimitsSource::Automatic => Ok(()),
        LimitsSource::Conflict => Err(Error::StatusLineConflict),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(dir: &tempfile::TempDir) -> PathBuf {
        let apps = dir.path().join("A $pps");
        fs::create_dir_all(&apps).unwrap();
        let exe = apps.join("ai-usage");
        fs::write(&exe, "").unwrap();
        exe
    }

    #[test]
    fn moved_app_can_be_enabled_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let exe = installed(&dir);
        enable(&path, &exe).unwrap();
        fs::remove_file(&exe).unwrap();
        assert_eq!(status(&path).unwrap(), LimitsSource::Disabled);
        enable(&path, &installed(&dir)).unwrap();
        assert_eq!(status(&path).unwrap(), LimitsSource::Enabled);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn refuses_locations_that_disappear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for exe in [
            "/Volumes/AI Usage/AI Usage.app/Contents/MacOS/ai-usage",
            "/private/var/folders/x/AppTranslocation/y/d/AI Usage.app/Contents/MacOS/ai-usage",
        ] {
            let result = enable(&path, Path::new(exe));
            assert!(matches!(result, Err(Error::TemporaryLocation)));
        }
        assert!(!path.exists());
    }

    #[test]
    fn round_trip_preserves_other_keys_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = "{\n  \"z\": 1,\n  \"a\": {\n    \"b\": true\n  }\n}\n";
        fs::write(&path, original).unwrap();
        let exe = &installed(&dir);
        enable(&path, exe).unwrap();
        enable(&path, exe).unwrap();
        assert_eq!(status(&path).unwrap(), LimitsSource::Enabled);
        disable(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn never_overwrites_foreign_statusline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = r#"{"statusLine":{"type":"command","command":"mine.sh"}}"#;
        fs::write(&path, original).unwrap();
        assert!(matches!(
            enable(&path, Path::new("/x/ai-usage")),
            Err(Error::StatusLineConflict)
        ));
        assert!(matches!(disable(&path), Err(Error::StatusLineConflict)));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn refuses_invalid_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ // comment\n}").unwrap();
        assert!(enable(&path, Path::new("/x/ai-usage")).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ // comment\n}");
    }

    #[test]
    fn creates_missing_file_and_accepts_windows_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        enable(&path, Path::new(r"C:\Apps\ai-usage.exe")).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(r#""\"C:/Apps/ai-usage.exe\" statusline""#),
            "{text}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn keeps_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let (real, link) = (
            dir.path().join("real.json"),
            dir.path().join("settings.json"),
        );
        fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        enable(&link, &installed(&dir)).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(status(&real).unwrap(), LimitsSource::Enabled);
    }
}
