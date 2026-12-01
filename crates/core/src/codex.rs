//! Codex: token counts from local session logs, and limits from the logs or from Codex itself.

use crate::{
    Provider,
    domain::{LimitWindow, LimitsSource, ProviderSnapshot, UsageSummary, UsageTotals},
    jsonl::{JsonlTail, first_day},
    remote::{Quota, RemoteProvider},
};
use chrono::{DateTime, Local, NaiveDate, Utc};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct Line {
    timestamp: DateTime<Utc>,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    info: Option<Info>,
    rate_limits: Option<RateLimits>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Tokens,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct Tokens {
    total_tokens: u64,
    output_tokens: u64,
}

#[derive(Deserialize)]
struct RateLimits {
    limit_id: Option<String>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Clone, Deserialize)]
struct Window {
    used_percent: f64,
    window_minutes: Option<i64>,
    resets_at: Option<i64>,
}

#[derive(Default)]
struct State {
    /// Cumulative counters last seen in each session file.
    sessions: HashMap<PathBuf, Tokens>,
    days: HashMap<NaiveDate, Tokens>,
    limits: Vec<LimitWindow>,
    observed_at: Option<i64>,
}

pub struct CodexProvider {
    tail: JsonlTail,
    state: State,
    remote: RemoteProvider,
}

impl CodexProvider {
    pub fn new(codex_dir: &Path, remote: RemoteProvider) -> Self {
        Self {
            tail: JsonlTail::new(codex_dir.join("sessions")),
            state: State::default(),
            remote,
        }
    }
}

impl State {
    fn ingest(&mut self, path: &Path, raw: &[u8]) {
        let Ok(Line { timestamp, payload }) = serde_json::from_slice(raw) else {
            return;
        };
        if payload.kind != "token_count" {
            return;
        }
        if let Some(Info {
            total_token_usage: total,
        }) = payload.info
        {
            let last = self
                .sessions
                .insert(path.to_owned(), total)
                .unwrap_or_default();
            // Counters restart when a session is compacted or rewritten.
            let base = if total.total_tokens < last.total_tokens {
                Tokens::default()
            } else {
                last
            };
            let day = timestamp.with_timezone(&Local).date_naive();
            let sum = self.days.entry(day).or_default();
            sum.total_tokens += total.total_tokens - base.total_tokens;
            sum.output_tokens += total.output_tokens.saturating_sub(base.output_tokens);
        }
        let seconds = timestamp.timestamp();
        if let Some(r) = payload.rate_limits
            // Other ids are quotas for specific models.
            && r.limit_id.as_deref().is_none_or(|id| id == "codex")
            && self.observed_at.is_none_or(|old| seconds >= old)
        {
            let limits: Vec<_> = [r.primary, r.secondary]
                .into_iter()
                .flatten()
                .filter_map(to_limit)
                .collect();
            if !limits.is_empty() {
                self.limits = limits;
                self.observed_at = Some(seconds);
            }
        }
    }

    fn usage(&self, now: DateTime<Local>) -> UsageSummary {
        let mut summary = UsageSummary::default();
        let today = now.date_naive();
        for (day, t) in &self.days {
            if (first_day(now)..=today).contains(day) {
                add(&mut summary.week, t);
            }
            if *day == today {
                add(&mut summary.today, t);
            }
        }
        summary
    }
}

fn add(sum: &mut UsageTotals, t: &Tokens) {
    sum.tokens += t.total_tokens;
    sum.output_tokens += t.output_tokens;
}

fn to_limit(w: Window) -> Option<LimitWindow> {
    let minutes = w.window_minutes.filter(|m| *m > 0)?;
    let (id, label) = match minutes {
        300 => ("five-hour".to_string(), "5-hour session".to_string()),
        10_080 => ("seven-day".into(), "Week".into()),
        m if m % 1440 == 0 => (format!("{m}-min"), format!("{} days", m / 1440)),
        m => (format!("{m}-min"), format!("{} hours", (m + 30) / 60)),
    };
    Some(LimitWindow::new(
        &id,
        &label,
        w.used_percent,
        w.resets_at?,
        minutes * 60,
    ))
}

/// Shown as is, and recognized to offer the sign-in.
pub const SIGN_IN: &str = "Sign in to Codex to see its limits";

/// Parses the answer to `account/rateLimits/read` from `codex app-server`.
pub fn parse_rate_limits(message: &[u8]) -> Result<Quota, String> {
    #[derive(Deserialize)]
    struct Message {
        result: Option<Answer>,
        error: Option<Failure>,
    }
    #[derive(Deserialize)]
    struct Failure {
        message: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        rate_limits: Bucket,
        rate_limits_by_limit_id: Option<HashMap<String, Bucket>>,
    }
    #[derive(Deserialize)]
    struct Bucket {
        primary: Option<Remote>,
        secondary: Option<Remote>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Remote {
        used_percent: f64,
        window_duration_mins: Option<i64>,
        resets_at: Option<i64>,
    }
    let unexpected = || "Codex answered in an unexpected format".to_string();
    let message: Message = serde_json::from_slice(message).map_err(|_| unexpected())?;
    if let Some(e) = message.error {
        return Err(if e.message.contains("authentication required") {
            SIGN_IN.into()
        } else {
            "Codex could not read its limits. Try signing in again".into()
        });
    }
    let answer = message.result.ok_or_else(unexpected)?;
    // Other buckets are quotas for specific models.
    let bucket = answer
        .rate_limits_by_limit_id
        .and_then(|mut by_id| by_id.remove("codex"))
        .unwrap_or(answer.rate_limits);
    let limits: Vec<_> = [bucket.primary, bucket.secondary]
        .into_iter()
        .flatten()
        .filter_map(|w| {
            to_limit(Window {
                used_percent: w.used_percent,
                window_minutes: w.window_duration_mins,
                resets_at: w.resets_at,
            })
        })
        .collect();
    let notes = if limits.is_empty() {
        vec!["Codex reports no metered limit for this plan.".into()]
    } else {
        vec![]
    };
    Ok(Quota { limits, notes })
}

impl Provider for CodexProvider {
    fn snapshot(&mut self, now: DateTime<Local>) -> Option<ProviderSnapshot> {
        let state = &mut self.state;
        let result = self
            .tail
            .refresh(now, |path, line| state.ingest(path, line));
        let has_logs = !state.days.is_empty() || state.observed_at.is_some();
        let remote = self.remote.snapshot(now);
        if remote.is_none() && !has_logs && result.is_ok() {
            return None;
        }
        // Without Codex itself, its logs are all there is and nothing can be connected.
        let mut snapshot = remote.unwrap_or_else(|| ProviderSnapshot {
            id: "codex".into(),
            name: "Codex".into(),
            limits: vec![],
            limits_source: LimitsSource::Automatic,
            limits_observed_at: None,
            usage: None,
            needs_sign_in: false,
            notes: vec![],
            issues: vec![],
        });
        snapshot.needs_sign_in = snapshot.issues.iter().any(|i| i == SIGN_IN);
        if let Err(e) = result {
            snapshot
                .issues
                .push(format!("Could not read the Codex logs: {e}"));
        }
        if has_logs {
            snapshot.usage = Some(state.usage(now));
        }
        // Codex's own answer wins; the logs only know the last session on this computer.
        if snapshot.limits.is_empty() && snapshot.notes.is_empty() {
            snapshot.limits = state
                .limits
                .iter()
                .filter(|l| l.resets_at > now.timestamp())
                .cloned()
                .collect();
            snapshot.limits_observed_at = state.observed_at;
        }
        Some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::QuotaSource;
    use std::{
        fs,
        io::Write,
        sync::{Arc, atomic::AtomicBool},
    };

    struct Fake(bool);

    impl QuotaSource for Fake {
        fn fetch(&self) -> Result<Quota, String> {
            Err(SIGN_IN.into())
        }
        fn available(&self) -> bool {
            self.0
        }
    }

    fn remote(available: bool, enabled: bool) -> RemoteProvider {
        let enabled = Arc::new(AtomicBool::new(enabled));
        RemoteProvider::new(
            "codex",
            "Codex",
            Arc::new(Fake(available)),
            enabled,
            Arc::new(|| {}),
        )
    }

    #[test]
    fn can_be_connected_before_any_session_exists() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = CodexProvider::new(dir.path(), remote(true, false));
        let s = p.snapshot(Local::now()).unwrap();
        assert_eq!(s.limits_source, LimitsSource::Disabled);
        assert!(s.usage.is_none());
    }

    #[test]
    fn offers_the_sign_in_when_codex_asks_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = CodexProvider::new(dir.path(), remote(true, true));
        let asked = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            p.snapshot(Local::now()).unwrap().needs_sign_in
        });
        assert!(asked);
    }

    #[test]
    fn parses_limits_preferring_the_general_bucket() {
        let q = parse_rate_limits(
            br#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":99,"windowDurationMins":300,"resetsAt":9}},
            "rateLimitsByLimitId":{"codex":{
                "primary":{"usedPercent":19,"windowDurationMins":300,"resetsAt":1800000000},
                "secondary":{"usedPercent":40,"windowDurationMins":10080,"resetsAt":1800500000}}}}}"#,
        )
        .unwrap();
        let got: Vec<_> = q
            .limits
            .iter()
            .map(|l| (l.label.as_str(), l.used_percent))
            .collect();
        assert_eq!(got, [("5-hour session", 19.0), ("Week", 40.0)]);
    }

    #[test]
    fn explains_missing_sign_in_limits_and_garbage() {
        // The exact error from codex-cli 0.154.0 when signed out.
        let signed_out = br#"{"error":{"code":-32600,"message":"codex account authentication required to read rate limits"},"id":3}"#;
        assert_eq!(parse_rate_limits(signed_out).unwrap_err(), SIGN_IN);
        let other = br#"{"error":{"code":1,"message":"secret detail"},"id":3}"#;
        assert!(!parse_rate_limits(other).unwrap_err().contains("secret"));
        let empty = br#"{"result":{"rateLimits":{"primary":null,"secondary":null}}}"#;
        assert_eq!(parse_rate_limits(empty).unwrap().notes.len(), 1);
        assert!(parse_rate_limits(b"garbage").is_err());
    }

    fn event(when: DateTime<Local>, total: u64, used: f64, id: &str) -> String {
        serde_json::json!({"timestamp": when.to_rfc3339(), "type": "event_msg", "payload": {
            "type": "token_count",
            "info": {"total_token_usage": {"total_tokens": total, "output_tokens": total / 10}},
            "rate_limits": {"limit_id": id,
                "primary": {"used_percent": used, "window_minutes": 300, "resets_at": when.timestamp() + 600},
                "secondary": {"used_percent": 7.0, "window_minutes": 10080, "resets_at": null}}}})
        .to_string()
    }

    fn run(lines: &[String], now: DateTime<Local>) -> Option<ProviderSnapshot> {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("sessions/2026")).unwrap();
        let mut f = fs::File::create(dir.path().join("sessions/2026/a.jsonl")).unwrap();
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
        CodexProvider::new(dir.path(), remote(false, false)).snapshot(now)
    }

    #[test]
    fn counts_cumulative_totals_once_and_handles_restart() {
        let now = Local::now();
        let lines = [100, 100, 250, 50].map(|t| event(now, t, 1.0, "codex"));
        let usage = run(&lines, now).unwrap().usage.unwrap();
        assert_eq!(usage.today.tokens, 300);
        assert_eq!(usage.today.estimated_usd, None);
    }

    #[test]
    fn newest_general_limit_wins() {
        let now = Local::now();
        let lines = [
            event(now, 1, 40.0, "codex"),
            event(now - chrono::Duration::minutes(5), 1, 10.0, "codex"),
            event(now, 1, 99.0, "other_model"),
        ];
        let limits = run(&lines, now).unwrap().limits;
        assert_eq!(limits.len(), 1);
        assert_eq!(
            (limits[0].used_percent, limits[0].id.as_str()),
            (40.0, "five-hour")
        );
    }

    #[test]
    fn hidden_when_never_used() {
        assert!(run(&[], Local::now()).is_none());
        assert!(run(&["garbage".into()], Local::now()).is_none());
    }
}
