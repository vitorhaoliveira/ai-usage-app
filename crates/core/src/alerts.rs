//! Decides when a limit deserves a notification, once per threshold and window.

use crate::{
    domain::{Snapshot, duration, left_percent},
    error::{Error, Result},
    fsutil,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::PathBuf};

/// Percent used, so alerts come at 20% and 5% left.
const THRESHOLDS: [u8; 2] = [80, 95];
const RESET_JITTER: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Seen {
    resets_at: i64,
    threshold: u8,
}

pub struct Alerter {
    path: PathBuf,
    seen: BTreeMap<String, Seen>,
}

impl Alerter {
    /// A missing or corrupt file only costs one repeated notification.
    pub fn load(path: PathBuf) -> Self {
        let seen = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self { path, seen }
    }

    pub fn check(&mut self, snapshot: &Snapshot) -> Vec<Alert> {
        let now = snapshot.generated_at;
        self.seen.retain(|_, s| s.resets_at + RESET_JITTER > now);
        let mut alerts = Vec::new();
        for p in &snapshot.providers {
            for limit in &p.limits {
                let Some(threshold) = THRESHOLDS
                    .into_iter()
                    .rev()
                    .find(|t| limit.used_percent >= f64::from(*t))
                else {
                    continue;
                };
                let key = format!("{}/{}", p.id, limit.id);
                let already = self.seen.get(&key).is_some_and(|s| {
                    limit.resets_at - s.resets_at <= RESET_JITTER && s.threshold >= threshold
                });
                if already {
                    continue;
                }
                let seen = Seen {
                    resets_at: limit.resets_at,
                    threshold,
                };
                self.seen.insert(key, seen);
                alerts.push(Alert {
                    title: match left_percent(limit.used_percent) {
                        0 => format!("{} is empty", p.name),
                        left => format!("{}: {left}% left", p.name),
                    },
                    body: format!(
                        "{} resets in {}",
                        limit.label,
                        duration(limit.resets_at - now)
                    ),
                });
            }
        }
        alerts
    }

    pub fn save(&self) -> Result<()> {
        let bytes = serde_json::to_vec(&self.seen).map_err(|source| Error::Json {
            path: self.path.clone(),
            source,
        })?;
        Ok(fsutil::write_atomic(&self.path, &bytes)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{LimitWindow, LimitsSource, ProviderSnapshot};

    fn snapshot(used: f64, resets_at: i64) -> Snapshot {
        Snapshot {
            generated_at: 0,
            providers: vec![ProviderSnapshot {
                id: "claude".into(),
                name: "Claude".into(),
                limits: vec![LimitWindow::new("week", "Week", used, resets_at, 9000)],
                limits_source: LimitsSource::Enabled,
                limits_observed_at: None,
                usage: None,
                needs_sign_in: false,
                notes: vec![],
                issues: vec![],
            }],
        }
    }

    fn alerter() -> Alerter {
        Alerter::load("/nonexistent/alerts.json".into())
    }

    #[test]
    fn fires_once_per_threshold() {
        let mut a = alerter();
        let fired: Vec<_> = [79.9, 80.0, 85.0, 95.0, 99.0]
            .map(|u| a.check(&snapshot(u, 9000)).len())
            .into();
        assert_eq!(fired, [0, 1, 0, 1, 0]);
    }

    #[test]
    fn jumping_past_both_fires_only_the_highest() {
        let alerts = alerter().check(&snapshot(97.0, 9000));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].title, "Claude: 3% left");
        assert_eq!(alerts[0].body, "Week resets in 2 h 30 min");
    }

    #[test]
    fn new_window_fires_again_but_jitter_does_not() {
        let mut a = alerter();
        a.check(&snapshot(85.0, 9000));
        assert!(a.check(&snapshot(85.0, 9030)).is_empty());
        assert_eq!(a.check(&snapshot(85.0, 18_000)).len(), 1);
    }

    #[test]
    fn survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alerts.json");
        let mut a = Alerter::load(path.clone());
        a.check(&snapshot(85.0, 9000));
        a.save().unwrap();
        assert!(Alerter::load(path).check(&snapshot(86.0, 9000)).is_empty());
    }
}
