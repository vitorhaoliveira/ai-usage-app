//! Limits received from the Claude Code status line (`rate_limits`).

use crate::{
    domain::{FIVE_HOURS, LimitWindow, SEVEN_DAYS, left_percent},
    error::{Error, Result},
    fsutil,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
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
    /// Last API time seen in each session, to tell a new answer from a repeated one.
    #[serde(default)]
    sessions: BTreeMap<String, Seen>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Seen {
    api_ms: f64,
    at: i64,
}

/// What one run of the status line reports.
#[derive(Debug, Clone, Default)]
pub struct Reading {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
    /// Session and its total time waiting for the API, which only grows when Claude answers.
    session: Option<(String, f64)>,
}

impl Reading {
    /// Reads only the limits, the session and its API time; everything else is discarded.
    pub fn from_statusline(input: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Input {
            rate_limits: Option<Windows>,
            session_id: Option<String>,
            cost: Option<Cost>,
        }
        #[derive(Default, Deserialize)]
        struct Windows {
            five_hour: Option<Window>,
            seven_day: Option<Window>,
        }
        #[derive(Deserialize)]
        struct Cost {
            total_api_duration_ms: Option<f64>,
        }
        let input = serde_json::from_slice::<Input>(input).ok()?;
        let windows = input.rate_limits.unwrap_or_default();
        Some(Self {
            five_hour: windows.five_hour,
            seven_day: windows.seven_day,
            session: input
                .session_id
                .zip(input.cost.and_then(|c| c.total_api_duration_ms)),
        })
    }
}

impl Limits {
    /// The status line also runs without a new answer, repeating old values. A session that got an
    /// answer since its last run is right even if the usage dropped, and one that did not has
    /// nothing to add. When that is unknown, the highest value within a window wins.
    fn merge(&mut self, new: &Reading, now: i64) {
        self.sessions.retain(|_, s| now - s.at < SEVEN_DAYS);
        let mut answered = false;
        if let Some((id, api_ms)) = &new.session {
            let seen = Seen {
                api_ms: *api_ms,
                at: now,
            };
            if let Some(last) = self.sessions.insert(id.clone(), seen) {
                if *api_ms <= last.api_ms {
                    return;
                }
                answered = true;
            }
        }
        let a = merge_window(&mut self.five_hour, new.five_hour, answered);
        let b = merge_window(&mut self.seven_day, new.seven_day, answered);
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

fn merge_window(current: &mut Option<Window>, new: Option<Window>, answered: bool) -> bool {
    const JITTER: i64 = 60;
    let Some(new) = new else { return false };
    let accept = answered
        || current.is_none_or(|old| {
            let diff = new.resets_at - old.resets_at;
            // The same value again may be a repeated one, so it does not count as an update.
            diff > JITTER || (diff.abs() <= JITTER && new.used_percentage > old.used_percentage)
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
    pub fn record(&self, new: &Reading, now: i64) -> Result<Limits> {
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

    fn reading(used: f64, resets_at: i64) -> Reading {
        Reading {
            five_hour: Some(Window {
                used_percentage: used,
                resets_at,
            }),
            ..Default::default()
        }
    }

    fn from_session(id: &str, api_ms: f64, used: f64) -> Reading {
        Reading {
            session: Some((id.into(), api_ms)),
            ..reading(used, 10_000)
        }
    }

    fn limits(used: f64, resets_at: i64) -> Limits {
        Limits {
            five_hour: reading(used, resets_at).five_hour,
            ..Default::default()
        }
    }

    fn state(l: &Limits) -> (f64, Option<i64>) {
        (l.five_hour.unwrap().used_percentage, l.observed_at)
    }

    #[test]
    fn parses_documented_input_and_absence() {
        let r = Reading::from_statusline(
            br#"{"cwd":"/x","session_id":"abc","cost":{"total_cost_usd":0.01,"total_api_duration_ms":2300},
            "rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600}}}"#,
        )
        .unwrap();
        assert_eq!(r.five_hour.unwrap().used_percentage, 23.5);
        assert!(r.seven_day.is_none());
        assert_eq!(r.session, Some(("abc".into(), 2300.0)));
        assert!(Reading::from_statusline(b"{}").unwrap().five_hour.is_none());
        assert!(Reading::from_statusline(b"garbage").is_none());
    }

    #[test]
    fn a_repeated_value_does_not_look_updated() {
        let mut l = Limits::default();
        l.merge(&from_session("a", 100.0, 50.0), 1);
        l.merge(&from_session("a", 100.0, 50.0), 900);
        assert_eq!(state(&l), (50.0, Some(1)));
        // A new answer with the same percentage does confirm it.
        l.merge(&from_session("a", 200.0, 50.0), 901);
        assert_eq!(state(&l), (50.0, Some(901)));
        // Without a session there is no way to know.
        l.merge(&reading(50.0, 10_000), 950);
        assert_eq!(state(&l), (50.0, Some(901)));
    }

    #[test]
    fn a_new_answer_can_lower_the_value_and_idle_sessions_do_not_restore_it() {
        let mut l = Limits::default();
        l.merge(&from_session("idle", 100.0, 80.0), 1);
        l.merge(&from_session("busy", 100.0, 80.0), 2);
        l.merge(&from_session("busy", 200.0, 5.0), 3);
        l.merge(&from_session("idle", 100.0, 80.0), 4);
        assert_eq!(state(&l), (5.0, Some(3)));
    }

    #[test]
    fn reads_the_file_of_earlier_versions() {
        let old = r#"{"five_hour":{"used_percentage":9.0,"resets_at":10},"seven_day":null,"observed_at":3}"#;
        assert_eq!(state(&serde_json::from_str(old).unwrap()), (9.0, Some(3)));
    }

    #[test]
    fn idle_session_does_not_regress_value() {
        let dir = tempfile::tempdir().unwrap();
        let store = LimitsStore::new(dir.path().join("x/limits.json"));
        store.record(&reading(50.0, 10_000), 1).unwrap();
        let l = store.record(&reading(20.0, 10_005), 2).unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 50.0);
        assert_eq!(l.observed_at, Some(1));
        assert_eq!(store.load().unwrap(), l);
    }

    #[test]
    fn new_window_replaces_old_and_not_the_reverse() {
        let mut l = limits(90.0, 10_000);
        l.merge(&reading(3.0, 28_000), 5);
        assert_eq!(
            l,
            Limits {
                observed_at: Some(5),
                ..limits(3.0, 28_000)
            }
        );
        l.merge(&reading(95.0, 10_000), 6);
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
                s.spawn(move || store.record(&reading(f64::from(n), 10_000), 1).unwrap());
            }
        });
        assert_eq!(
            store.load().unwrap().five_hour.unwrap().used_percentage,
            15.0
        );
    }
}
