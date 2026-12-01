use crate::{
    error::{Error, Result},
    fsutil,
};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use ts_rs::TS;

/// Services that use the network stay off until the user connects them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct Prefs {
    pub notifications: bool,
    pub copilot: bool,
    pub codex: bool,
    pub cursor: bool,
    /// The first-run screen was already seen.
    pub onboarded: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            notifications: true,
            copilot: false,
            codex: false,
            cursor: false,
            onboarded: false,
        }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| Error::Json {
                path: path.to_owned(),
                source,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|source| Error::Json {
            path: path.to_owned(),
            source,
        })?;
        Ok(fsutil::write_atomic(path, &bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_services_default_to_off() {
        let p = Prefs::load(Path::new("/nonexistent")).unwrap();
        assert!(!p.copilot && !p.cursor && p.notifications);
    }

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        fs::write(&path, r#"{"copilot":true}"#).unwrap();
        let p = Prefs::load(&path).unwrap();
        assert!(p.copilot && p.notifications);
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path).unwrap(), p);
    }
}
