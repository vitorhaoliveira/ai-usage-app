pub mod auth;
pub mod limits;
mod pricing;
pub mod settings;
pub mod transcripts;

use crate::{
    Provider,
    domain::{LimitsSource, ProviderSnapshot, UsageSummary},
    remote::RemoteProvider,
};
use chrono::{DateTime, Local};
use limits::LimitsStore;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use transcripts::TranscriptReader;

pub struct ClaudeProvider {
    reader: TranscriptReader,
    limits: LimitsStore,
    settings_path: PathBuf,
    auth: RemoteProvider,
    auth_wanted: Arc<AtomicBool>,
}

impl ClaudeProvider {
    /// `auth` is only asked while limits are on and none has arrived, to explain why.
    pub fn new(claude_dir: PathBuf, limits: LimitsStore, auth: RemoteProvider) -> Self {
        Self {
            auth_wanted: auth.enabled_flag(),
            auth,
            reader: TranscriptReader::new(claude_dir.join("projects")),
            settings_path: claude_dir.join("settings.json"),
            limits,
        }
    }
}

impl Provider for ClaudeProvider {
    fn snapshot(&mut self, now: DateTime<Local>) -> Option<ProviderSnapshot> {
        let mut issues = Vec::new();
        if let Err(e) = self.reader.refresh(now) {
            issues.push(format!("Could not read the Claude Code logs: {e}"));
        }
        let stored = self.limits.load().unwrap_or_else(|e| {
            issues.push(format!("Could not read the limits: {e}"));
            Default::default()
        });
        let source = settings::status(&self.settings_path).unwrap_or_else(|e| {
            issues.push(e.to_string());
            LimitsSource::Conflict
        });
        let active = stored.active(now.timestamp());
        let missing = source == LimitsSource::Enabled && active.is_empty();
        self.auth_wanted.store(missing, Ordering::Relaxed);
        let check = self.auth.snapshot(now);
        let mut notes = Vec::new();
        let mut needs_sign_in = false;
        if missing && let Some(check) = check {
            needs_sign_in = check.issues.iter().any(|i| i == auth::SIGN_IN);
            // Any other failure says nothing about Claude itself.
            if needs_sign_in {
                issues.push(auth::SIGN_IN.into());
            }
            notes = check.notes;
        }
        let (today, week) = self.reader.totals(now);
        Some(ProviderSnapshot {
            id: "claude".into(),
            name: "Claude".into(),
            limits: active,
            limits_source: source,
            limits_observed_at: stored.observed_at,
            usage: Some(UsageSummary { today, week }),
            needs_sign_in,
            notes,
            issues,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::{Quota, QuotaSource};
    use std::{fs, path::Path, thread, time::Duration};

    struct Fake(Result<Quota, String>);

    impl QuotaSource for Fake {
        fn fetch(&self) -> Result<Quota, String> {
            self.0.clone()
        }
        fn available(&self) -> bool {
            false
        }
    }

    fn run(dir: &Path, answer: Result<Quota, String>) -> ProviderSnapshot {
        let auth = RemoteProvider::new(
            "claude",
            "Claude",
            Arc::new(Fake(answer)),
            Arc::default(),
            Arc::new(|| {}),
        );
        let store = LimitsStore::new(dir.join("limits.json"));
        let mut p = ClaudeProvider::new(dir.to_owned(), store, auth);
        p.snapshot(Local::now());
        thread::sleep(Duration::from_millis(100));
        p.snapshot(Local::now()).unwrap()
    }

    fn enable(dir: &Path) {
        let exe = dir.join("ai-usage");
        fs::write(&exe, "").unwrap();
        settings::enable(&dir.join("settings.json"), &exe).unwrap();
    }

    #[test]
    fn explains_a_missing_sign_in_only_when_limits_are_on() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!run(dir.path(), Err(auth::SIGN_IN.into())).needs_sign_in);
        enable(dir.path());
        let s = run(dir.path(), Err(auth::SIGN_IN.into()));
        assert!(s.needs_sign_in && s.issues == [auth::SIGN_IN]);
    }

    #[test]
    fn a_failed_check_is_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        enable(dir.path());
        assert!(
            run(dir.path(), Err("claude not found".into()))
                .issues
                .is_empty()
        );
    }
}
