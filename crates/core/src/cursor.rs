//! Parsers for Cursor's local session and its undocumented `api/usage-summary`.

use crate::{domain::LimitWindow, remote::Quota};
use chrono::DateTime;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Response {
    billing_cycle_start: Option<String>,
    billing_cycle_end: Option<String>,
    #[serde(default)]
    is_unlimited: Option<bool>,
    individual_usage: Option<Individual>,
}

#[derive(Deserialize)]
struct Individual {
    plan: Option<Meter>,
    overall: Option<Meter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meter {
    used: Option<f64>,
    limit: Option<f64>,
    total_percent_used: Option<f64>,
}

impl Meter {
    fn used_percent(&self) -> Option<f64> {
        self.total_percent_used.or_else(|| {
            let limit = self.limit.filter(|l| *l > 0.0)?;
            Some(self.used? / limit * 100.0)
        })
    }
}

pub fn parse(json: &[u8]) -> Result<Quota, String> {
    let unexpected = || "Cursor returned usage in an unexpected format".to_string();
    let r: Response = serde_json::from_slice(json).map_err(|_| unexpected())?;
    let used = r.individual_usage.as_ref().and_then(|u| {
        [&u.plan, &u.overall]
            .into_iter()
            .flatten()
            .find_map(Meter::used_percent)
    });
    let Some(used) = used.filter(|_| r.is_unlimited != Some(true)) else {
        return Ok(Quota {
            limits: vec![],
            notes: vec!["Cursor reports no metered limit for this plan.".into()],
        });
    };
    let date = |s: &Option<String>| DateTime::parse_from_rfc3339(s.as_deref()?).ok();
    let start = date(&r.billing_cycle_start)
        .ok_or_else(unexpected)?
        .timestamp();
    let end = date(&r.billing_cycle_end)
        .ok_or_else(unexpected)?
        .timestamp();
    if end <= start {
        return Err(unexpected());
    }
    Ok(Quota {
        limits: vec![LimitWindow::new("plan", "Plan", used, end, end - start)],
        notes: vec![],
    })
}

/// Builds the web session cookie from the token Cursor keeps locally.
pub fn session_cookie(stored: &str, now: i64) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Claims {
        sub: String,
        exp: Option<i64>,
    }
    const PREFIX: &str = "cursor-safe-storage:";
    let token = stored.trim().trim_matches('"');
    if token.starts_with(PREFIX) {
        return Err("This Cursor version encrypts its session, which is not supported yet".into());
    }
    let invalid = || "Cursor's local session could not be read".to_string();
    // The token becomes a header value, so only JWT characters are allowed.
    let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    if !token.bytes().all(safe) {
        return Err(invalid());
    }
    let payload = token.split('.').nth(1).ok_or_else(invalid)?;
    let claims: Claims = base64url(payload)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(invalid)?;
    if claims.exp.is_some_and(|exp| exp <= now + 60) {
        return Err("Cursor's session expired. Open Cursor to renew it".into());
    }
    let user = claims.sub.rsplit('|').next().unwrap_or_default();
    if user.is_empty() || !user.bytes().all(safe) {
        return Err(invalid());
    }
    Ok(format!("WorkosCursorSessionToken={user}%3A%3A{token}"))
}

fn base64url(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6 | u32::from(v)) & 0x3fff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CYCLE: &str = r#""billingCycleStart":"2026-11-01T00:00:00.000Z","billingCycleEnd":"2026-12-01T00:00:00.000Z""#;

    #[test]
    fn prefers_reported_percentage_then_derives() {
        let q = |plan: &str| {
            let json = format!(r#"{{{CYCLE},"individualUsage":{{"plan":{plan}}}}}"#);
            parse(json.as_bytes()).unwrap().limits[0].clone()
        };
        assert_eq!(
            q(r#"{"used":1,"limit":2,"totalPercentUsed":12.5}"#).used_percent,
            12.5
        );
        let derived = q(r#"{"used":500,"limit":2000}"#);
        assert_eq!(
            (derived.used_percent, derived.duration_secs),
            (25.0, 30 * 86_400)
        );
    }

    #[test]
    fn unlimited_and_invalid() {
        assert_eq!(parse(br#"{"isUnlimited":true}"#).unwrap().notes.len(), 1);
        assert!(parse(b"nope").is_err());
        assert!(parse(br#"{"individualUsage":{"plan":{"totalPercentUsed":1}}}"#).is_err());
    }

    // Payload {"sub":"auth0|user_1","exp":1000}, made up for the test.
    const JWT: &str = "h.eyJzdWIiOiJhdXRoMHx1c2VyXzEiLCJleHAiOjEwMDB9.s";

    #[test]
    fn builds_cookie_and_checks_expiry() {
        let cookie = session_cookie(JWT, 0).unwrap();
        assert_eq!(
            cookie,
            format!("WorkosCursorSessionToken=user_1%3A%3A{JWT}")
        );
        assert!(session_cookie(JWT, 990).unwrap_err().contains("expired"));
    }

    #[test]
    fn rejects_encrypted_and_unsafe_tokens() {
        assert!(
            session_cookie("cursor-safe-storage:v1:abc", 0)
                .unwrap_err()
                .contains("encrypts")
        );
        assert!(session_cookie("a.b\r\nX: y.c", 0).is_err());
        assert!(session_cookie("", 0).is_err());
    }
}
