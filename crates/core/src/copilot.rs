//! Parser for GitHub's `copilot_internal/user`, an undocumented endpoint.

use crate::{domain::LimitWindow, remote::Quota};
use chrono::{DateTime, Months, NaiveDate, Utc};
use serde::Deserialize;

#[derive(Deserialize)]
struct Response {
    quota_reset_date_utc: Option<String>,
    quota_reset_date: Option<String>,
    #[serde(default)]
    quota_snapshots: Snapshots,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Snapshots {
    premium_interactions: Option<Meter>,
    chat: Option<Meter>,
    completions: Option<Meter>,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Meter {
    entitlement: f64,
    remaining: f64,
    percent_remaining: Option<f64>,
    unlimited: bool,
}

impl Meter {
    fn used_percent(&self) -> Option<f64> {
        // Plans without a quota report zero of zero, which is not "used up".
        if self.unlimited || self.entitlement <= 0.0 {
            return None;
        }
        let left = self
            .percent_remaining
            .unwrap_or(self.remaining / self.entitlement * 100.0);
        Some((100.0 - left).max(0.0))
    }
}

pub fn parse(json: &[u8]) -> Result<Quota, String> {
    let unexpected = || "GitHub returned usage in an unexpected format".to_string();
    let r: Response = serde_json::from_slice(json).map_err(|_| unexpected())?;
    let s = &r.quota_snapshots;
    let meters: Vec<_> = [
        ("premium", "Premium requests", &s.premium_interactions),
        ("chat", "Chat", &s.chat),
        ("completions", "Completions", &s.completions),
    ]
    .into_iter()
    .filter_map(|(id, label, m)| Some((id, label, m.as_ref()?.used_percent()?)))
    .collect();
    if meters.is_empty() {
        return Ok(Quota {
            limits: vec![],
            notes: vec!["GitHub reports no metered limit for this plan.".into()],
        });
    }
    let reset = [&r.quota_reset_date_utc, &r.quota_reset_date]
        .into_iter()
        .flatten()
        .find_map(|d| parse_date(d))
        .ok_or_else(unexpected)?;
    let start = reset
        .checked_sub_months(Months::new(1))
        .ok_or_else(unexpected)?;
    let limits = meters
        .into_iter()
        .map(|(id, label, used)| {
            LimitWindow::new(
                id,
                label,
                used,
                reset.timestamp(),
                (reset - start).num_seconds(),
            )
        })
        .collect();
    Ok(Quota {
        limits,
        notes: vec![],
    })
}

fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.to_utc())
        .ok()
        .or_else(|| Some(s.parse::<NaiveDate>().ok()?.and_hms_opt(0, 0, 0)?.and_utc()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shape returned by the real endpoint for a free plan on 2026-11-30.
    const FREE: &str = r#"{"quota_reset_date":"2026-12-01","quota_reset_date_utc":"2026-12-01T00:00:00.000Z",
        "quota_snapshots":{
        "chat":{"entitlement":200,"remaining":150,"percent_remaining":75.0,"unlimited":false},
        "completions":{"entitlement":2000,"remaining":2000,"percent_remaining":100.0,"unlimited":false},
        "premium_interactions":{"entitlement":0,"remaining":0,"percent_remaining":0.0,"unlimited":false}}}"#;

    #[test]
    fn free_plan_skips_missing_premium_quota() {
        let q = parse(FREE.as_bytes()).unwrap();
        let got: Vec<_> = q
            .limits
            .iter()
            .map(|l| (l.id.as_str(), l.used_percent))
            .collect();
        assert_eq!(got, [("chat", 25.0), ("completions", 0.0)]);
        assert_eq!(q.limits[0].duration_secs, 30 * 86_400);
    }

    #[test]
    fn paid_plan_shows_premium_only() {
        let q = parse(
            br#"{"quota_reset_date":"2026-12-01","quota_snapshots":{
            "chat":{"unlimited":true,"entitlement":0},
            "premium_interactions":{"entitlement":300,"remaining":60}}}"#,
        )
        .unwrap();
        assert_eq!(q.limits.len(), 1);
        assert_eq!(q.limits[0].used_percent, 80.0);
    }

    #[test]
    fn unmetered_plan_gets_a_note_and_garbage_an_error() {
        assert_eq!(parse(b"{}").unwrap().notes.len(), 1);
        assert!(parse(b"<html>").is_err());
    }
}
