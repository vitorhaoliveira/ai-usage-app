//! Provider backed by a slow source, fetched off the refresh thread and cached.

use crate::{
    Provider,
    domain::{LimitWindow, LimitsSource, ProviderSnapshot},
};
use chrono::{DateTime, Local};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

const REFRESH_SECS: i64 = 300;
const MAX_BACKOFF_SECS: i64 = 3600;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quota {
    pub limits: Vec<LimitWindow>,
    pub notes: Vec<String>,
}

/// Fetches and parses one service. Errors are shown to the user, so they never carry secrets.
pub trait QuotaSource: Send + Sync + 'static {
    fn fetch(&self) -> Result<Quota, String>;
    /// Whether the service is worth offering on this computer.
    fn available(&self) -> bool;
}

pub struct RemoteProvider {
    id: &'static str,
    name: &'static str,
    source: Arc<dyn QuotaSource>,
    enabled: Arc<AtomicBool>,
    pending: Option<Receiver<Result<Quota, String>>>,
    quota: Option<(Quota, i64)>,
    error: Option<String>,
    failures: u32,
    next_at: i64,
    notify: Arc<dyn Fn() + Send + Sync>,
    retry: Arc<AtomicBool>,
}

impl RemoteProvider {
    /// `notify` is called from the fetch thread when a result is ready.
    pub fn new(
        id: &'static str,
        name: &'static str,
        source: Arc<dyn QuotaSource>,
        enabled: Arc<AtomicBool>,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self {
            id,
            name,
            source,
            enabled,
            pending: None,
            quota: None,
            error: None,
            failures: 0,
            next_at: 0,
            notify,
            retry: Arc::default(),
        }
    }

    pub fn enabled_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.enabled)
    }

    /// Set it to fetch again without waiting for the next refresh.
    pub fn retry_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.retry)
    }

    fn reset(&mut self) {
        self.pending = None;
        self.quota = None;
        self.error = None;
        self.failures = 0;
        self.next_at = 0;
    }

    fn collect_result(&mut self, now: i64) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The usage request stopped unexpectedly".into()),
        };
        self.pending = None;
        match result {
            Ok(quota) => {
                self.quota = Some((quota, now));
                self.error = None;
                self.failures = 0;
                self.next_at = now + REFRESH_SECS;
            }
            Err(e) => {
                let delay = REFRESH_SECS << self.failures.min(4);
                self.next_at = now + delay.min(MAX_BACKOFF_SECS);
                self.failures += 1;
                self.error = Some(e);
            }
        }
    }

    fn start_fetch(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (source, notify) = (Arc::clone(&self.source), Arc::clone(&self.notify));
        thread::spawn(move || {
            // The receiver is gone if the user disconnected meanwhile.
            if tx.send(source.fetch()).is_ok() {
                notify();
            }
        });
        self.pending = Some(rx);
    }
}

impl Provider for RemoteProvider {
    fn snapshot(&mut self, now: DateTime<Local>) -> Option<ProviderSnapshot> {
        let now = now.timestamp();
        let enabled = self.enabled.load(Ordering::Relaxed);
        if enabled {
            self.collect_result(now);
            if self.pending.is_none() && self.retry.swap(false, Ordering::Relaxed) {
                self.next_at = 0;
                self.failures = 0;
            }
            if self.pending.is_none() && now >= self.next_at {
                self.start_fetch();
            }
        } else {
            self.reset();
            if !self.source.available() {
                return None;
            }
        }
        let (quota, observed_at) = self.quota.clone().unzip();
        let mut quota = quota.unwrap_or_default();
        quota.limits.retain(|l| l.resets_at > now);
        Some(ProviderSnapshot {
            id: self.id.into(),
            name: self.name.into(),
            limits: quota.limits,
            limits_source: if enabled {
                LimitsSource::Enabled
            } else {
                LimitsSource::Disabled
            },
            limits_observed_at: observed_at,
            usage: None,
            needs_sign_in: false,
            notes: quota.notes,
            issues: self.error.clone().into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake(Mutex<Vec<Result<Quota, String>>>);

    impl QuotaSource for Fake {
        fn fetch(&self) -> Result<Quota, String> {
            self.0.lock().unwrap().remove(0)
        }
        fn available(&self) -> bool {
            true
        }
    }

    struct Rig {
        provider: RemoteProvider,
        enabled: Arc<AtomicBool>,
        done: Receiver<()>,
        source: Arc<Fake>,
    }

    fn rig(results: Vec<Result<Quota, String>>) -> Rig {
        let (tx, done) = mpsc::channel();
        let source = Arc::new(Fake(Mutex::new(results)));
        let enabled = Arc::new(AtomicBool::new(true));
        let notify = Arc::new(move || {
            let _ = tx.send(());
        });
        let provider = RemoteProvider::new("x", "X", source.clone(), Arc::clone(&enabled), notify);
        Rig {
            provider,
            enabled,
            done,
            source,
        }
    }

    fn at(secs: i64) -> DateTime<Local> {
        DateTime::from_timestamp(secs, 0).unwrap().into()
    }

    fn quota() -> Quota {
        Quota {
            limits: vec![LimitWindow::new("m", "Month", 40.0, 10_000, 9000)],
            notes: vec![],
        }
    }

    #[test]
    fn fetches_in_background_then_caches() {
        let mut r = rig(vec![Ok(quota())]);
        assert!(r.provider.snapshot(at(1000)).unwrap().limits.is_empty());
        r.done.recv().unwrap();
        assert_eq!(r.provider.snapshot(at(1001)).unwrap().limits.len(), 1);
        // A second fetch would panic on the empty queue.
        assert_eq!(
            r.provider.snapshot(at(1300)).unwrap().limits_observed_at,
            Some(1001)
        );
    }

    #[test]
    fn failure_keeps_last_value_and_backs_off() {
        let mut r = rig(vec![Ok(quota()), Err("offline".into())]);
        r.provider.snapshot(at(1000));
        r.done.recv().unwrap();
        r.provider.snapshot(at(1000));
        r.provider.snapshot(at(1300));
        r.done.recv().unwrap();
        let s = r.provider.snapshot(at(1300)).unwrap();
        assert_eq!((s.limits.len(), s.issues), (1, vec!["offline".to_string()]));
        assert_eq!(r.provider.next_at, 1600);
        r.provider.failures = 30;
        r.provider.pending = None;
    }

    #[test]
    fn disabled_never_fetches_and_forgets_data() {
        let mut r = rig(vec![Ok(quota())]);
        r.provider.snapshot(at(1000));
        r.done.recv().unwrap();
        r.provider.snapshot(at(1001));
        r.enabled.store(false, Ordering::Relaxed);
        let s = r.provider.snapshot(at(5000)).unwrap();
        assert!(s.limits.is_empty() && s.limits_source == LimitsSource::Disabled);
        assert!(r.source.0.lock().unwrap().is_empty());
    }

    #[test]
    fn retry_skips_the_wait() {
        let mut r = rig(vec![Err("sign in".into()), Ok(quota())]);
        r.provider.snapshot(at(1000));
        r.done.recv().unwrap();
        r.provider.snapshot(at(1001));
        r.provider.retry_flag().store(true, Ordering::Relaxed);
        r.provider.snapshot(at(1002));
        r.done.recv().unwrap();
        assert_eq!(r.provider.snapshot(at(1003)).unwrap().limits.len(), 1);
    }

    #[test]
    fn expired_window_is_hidden() {
        let mut r = rig(vec![Ok(quota()), Ok(quota())]);
        r.provider.snapshot(at(9990));
        r.done.recv().unwrap();
        r.provider.snapshot(at(9990));
        assert!(r.provider.snapshot(at(10_000)).unwrap().limits.is_empty());
    }
}
