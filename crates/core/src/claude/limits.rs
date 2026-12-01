//! Limits received from the Claude Code status line (`rate_limits`).

use crate::{
    domain::{FIVE_HOURS, LimitWindow, SEVEN_DAYS, left_percent},
    error::{Error, Result},
    fsutil,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub used_percentage: f64,
    pub resets_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    #[serde(default)]
    pub observed_at: Option<i64>,
}

impl Limits {
    /// Reads only the limits from the status line JSON; everything else is discarded.
    pub fn from_statusline(input: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Input {
            rate_limits: Option<Limits>,
        }
        serde_json::from_slice::<Input>(input).ok()?.rate_limits
    }

    /// Several sessions report at once and idle ones repeat stale values.
    /// Usage only grows within a window, so the highest value wins.
    fn merge(&mut self, new: &Self, now: i64) {
        let a = merge_window(&mut self.five_hour, new.five_hour);
        let b = merge_window(&mut self.seven_day, new.seven_day);
        if a || b {
            self.observed_at = Some(now);
        }
    }

    pub fn active(&self, now: i64) -> Vec<LimitWindow> {
        [
            (self.five_hour, "five-hour", "5-hour session", FIVE_HOURS),
            (self.seven_day, "seven-day", "Week", SEVEN_DAYS),
        ]
        .into_iter()
        .filter_map(|(w, id, label, secs)| {
            let w = w.filter(|w| w.resets_at > now)?;
            Some(LimitWindow::new(
                id,
                label,
                w.used_percentage,
                w.resets_at,
                secs,
            ))
        })
        .collect()
    }

    pub fn summary(&self, now: i64) -> String {
        self.active(now)
            .iter()
            .map(|l| {
                let label = if l.duration_secs == FIVE_HOURS {
                    "5h"
                } else {
                    "7d"
                };
                format!("{label} {}% left", left_percent(l.used_percent))
            })
            .collect::<Vec<_>>()
            .join("  ")
    }
}

fn merge_window(current: &mut Option<Window>, new: Option<Window>) -> bool {
    const JITTER: i64 = 60;
    let Some(new) = new else { return false };
    let accept = current.is_none_or(|old| {
        let diff = new.resets_at - old.resets_at;
        diff > JITTER || (diff.abs() <= JITTER && new.used_percentage >= old.used_percentage)
    });
    if accept {
        *current = Some(new);
    }
    accept
}

#[derive(Debug, Clone)]
pub struct LimitsStore {
    path: PathBuf,
}

impl LimitsStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Result<Limits> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| Error::Json {
                path: self.path.clone(),
                source,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Limits::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Reads, merges and writes under a lock, since each session is its own process.
    pub fn record(&self, new: &Limits, now: i64) -> Result<Limits> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let lock = File::create(self.path.with_extension("lock"))?;
        lock.lock()?;
        // A corrupt file is disposable: the next response rebuilds it.
        let mut limits = self.load().unwrap_or_default();
        limits.merge(new, now);
        let bytes = serde_json::to_vec(&limits).map_err(|source| Error::Json {
            path: self.path.clone(),
            source,
        })?;
        fsutil::write_atomic(&self.path, &bytes)?;
        Ok(limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(used: f64, resets_at: i64) -> Limits {
        Limits {
            five_hour: Some(Window {
                used_percentage: used,
                resets_at,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn parses_documented_input_and_absence() {
        let l = Limits::from_statusline(
            br#"{"cwd":"/x","rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600}}}"#,
        )
        .unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 23.5);
        assert!(l.seven_day.is_none());
        assert!(Limits::from_statusline(b"{}").is_none());
        assert!(Limits::from_statusline(b"garbage").is_none());
    }

    #[test]
    fn idle_session_does_not_regress_value() {
        let dir = tempfile::tempdir().unwrap();
        let store = LimitsStore::new(dir.path().join("x/limits.json"));
        store.record(&limits(50.0, 10_000), 1).unwrap();
        let l = store.record(&limits(20.0, 10_005), 2).unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 50.0);
        assert_eq!(l.observed_at, Some(1));
        assert_eq!(store.load().unwrap(), l);
    }

    #[test]
    fn new_window_replaces_old_and_not_the_reverse() {
        let mut l = limits(90.0, 10_000);
        l.merge(&limits(3.0, 28_000), 5);
        assert_eq!(
            l,
            Limits {
                observed_at: Some(5),
                ..limits(3.0, 28_000)
            }
        );
        l.merge(&limits(95.0, 10_000), 6);
        assert_eq!(l.five_hour.unwrap().used_percentage, 3.0);
    }

    #[test]
    fn expired_window_is_hidden() {
        assert!(limits(90.0, 100).active(100).is_empty());
        assert_eq!(limits(90.0, 101).summary(100), "5h 10% left");
    }

    #[test]
    fn concurrent_writers_keep_the_maximum() {
        let dir = tempfile::tempdir().unwrap();
        let store = LimitsStore::new(dir.path().join("limits.json"));
        std::thread::scope(|s| {
            for n in 0..16 {
                let store = &store;
                s.spawn(move || store.record(&limits(f64::from(n), 10_000), 1).unwrap());
            }
        });
        assert_eq!(
            store.load().unwrap().five_hour.unwrap().used_percentage,
            15.0
        );
    }
}
