use serde::Serialize;
use ts_rs::TS;

/// Instants are Unix seconds.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct Snapshot {
    #[ts(type = "number")]
    pub generated_at: i64,
    pub providers: Vec<ProviderSnapshot>,
}

impl Snapshot {
    /// The limit closest to running out across all providers, and whether its reading is old.
    pub fn tightest(&self) -> Option<(&LimitWindow, bool)> {
        self.providers
            .iter()
            .flat_map(|p| {
                let stale = p
                    .limits_observed_at
                    .is_some_and(|at| self.generated_at - at >= STALE_SECS);
                p.limits.iter().map(move |l| (l, stale))
            })
            .max_by(|(a, _), (b, _)| a.used_percent.total_cmp(&b.used_percent))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct ProviderSnapshot {
    pub id: String,
    pub name: String,
    pub limits: Vec<LimitWindow>,
    pub limits_source: LimitsSource,
    #[ts(type = "number | null")]
    pub limits_observed_at: Option<i64>,
    pub usage: Option<UsageSummary>,
    /// The service needs its own sign-in, which the app can start.
    pub needs_sign_in: bool,
    pub notes: Vec<String>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub enum LimitsSource {
    /// Read from local files, nothing to turn on.
    Automatic,
    Disabled,
    Enabled,
    /// The user already has another status line.
    Conflict,
}

pub const FIVE_HOURS: i64 = 5 * 3600;
pub const SEVEN_DAYS: i64 = 7 * 86_400;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct LimitWindow {
    /// Unique within a provider.
    pub id: String,
    pub label: String,
    pub used_percent: f64,
    #[ts(type = "number")]
    pub resets_at: i64,
    #[ts(type = "number")]
    pub duration_secs: i64,
    /// When the limit runs out at the average pace, if that is before the reset.
    #[ts(type = "number | null")]
    pub exhausts_at: Option<i64>,
}

/// From here on a reading may differ from the service's own page. Same as in `usage.ts`.
const STALE_SECS: i64 = 600;

/// What is left as text. Usage only grows within a window, so an old reading is an upper bound.
pub fn left_text(used: f64, stale: bool) -> String {
    match left_percent(used) {
        left if stale && left > 0 => format!("≤{left}%"),
        left => format!("{left}%"),
    }
}

/// Whole percentage left. Only a limit that really ran out shows zero.
pub fn left_percent(used: f64) -> u8 {
    if used >= 100.0 {
        return 0;
    }
    (100.0 - used).round().clamp(1.0, 100.0) as u8
}

/// "48 min", "2 h 5 min" or "3 d 4 h".
pub fn duration(secs: i64) -> String {
    let minutes = (secs.max(60) + 59) / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

impl LimitWindow {
    pub fn new(
        id: &str,
        label: &str,
        used_percent: f64,
        resets_at: i64,
        duration_secs: i64,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            used_percent,
            resets_at,
            duration_secs,
            exhausts_at: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct UsageTotals {
    #[ts(type = "number")]
    pub tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    pub estimated_usd: Option<f64>,
    /// Responses whose model is missing from the pricing table.
    #[ts(type = "number")]
    pub unpriced_messages: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../../src/api/generated/")]
pub struct UsageSummary {
    pub today: UsageTotals,
    pub week: UsageTotals,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exhausted_limit_shows_zero_left() {
        let left = [0.0, 38.4, 99.9, 100.0, 130.0].map(left_percent);
        assert_eq!(left, [100, 62, 1, 0, 0]);
    }

    #[test]
    fn an_old_reading_is_an_upper_bound() {
        assert_eq!(left_text(20.0, true), "≤80%");
        assert_eq!(left_text(20.0, false), "80%");
        assert_eq!(left_text(100.0, true), "0%");
    }

    #[test]
    fn tightest_tells_whether_its_reading_is_old() {
        let provider = |used, observed_at| ProviderSnapshot {
            id: "x".into(),
            name: "X".into(),
            limits: vec![LimitWindow::new("w", "Week", used, 9000, 9000)],
            limits_source: LimitsSource::Enabled,
            limits_observed_at: Some(observed_at),
            usage: None,
            needs_sign_in: false,
            notes: vec![],
            issues: vec![],
        };
        let snapshot = |old, fresh| Snapshot {
            generated_at: 1000,
            providers: vec![provider(old, 400), provider(fresh, 401)],
        };
        assert!(snapshot(50.0, 10.0).tightest().unwrap().1);
        assert!(!snapshot(10.0, 50.0).tightest().unwrap().1);
    }
}
