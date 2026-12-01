use crate::domain::LimitWindow;

/// Early in a window the pace says little: one busy day would "run out" a whole week.
const MIN_ELAPSED: f64 = 0.1;
const MIN_USED: f64 = 20.0;

/// Projects the average pace since the window opened. `None` when it lasts until the reset.
pub fn exhausts_at(limit: &LimitWindow, observed_at: i64, now: i64) -> Option<i64> {
    let start = limit.resets_at - limit.duration_secs;
    let elapsed = (observed_at - start) as f64;
    if limit.used_percent >= 100.0
        || limit.used_percent < MIN_USED
        || elapsed < limit.duration_secs as f64 * MIN_ELAPSED
    {
        return None;
    }
    let at = start + (elapsed * 100.0 / limit.used_percent) as i64;
    // A projection already in the past means the reading is stale.
    (at > now && at < limit.resets_at).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(used: f64, observed: i64, now: i64) -> Option<i64> {
        exhausts_at(&LimitWindow::new("x", "x", used, 1000, 1000), observed, now)
    }

    #[test]
    fn projects_average_pace() {
        assert_eq!(at(50.0, 400, 400), Some(800));
    }

    #[test]
    fn uses_the_time_of_the_reading() {
        assert_eq!(at(50.0, 400, 700), Some(800));
        assert_eq!(at(50.0, 400, 801), None);
    }

    #[test]
    fn silent_when_it_lasts_or_data_is_thin() {
        assert_eq!(at(30.0, 400, 400), None);
        assert_eq!(at(19.9, 110, 110), None);
        assert_eq!(at(50.0, 90, 90), None);
        assert_eq!(at(100.0, 400, 400), None);
    }

    #[test]
    fn a_busy_first_day_does_not_alarm_about_the_week() {
        // Seen for real: 15% of the week used 21 hours in.
        let week = LimitWindow::new("week", "Week", 15.0, 604_800, 604_800);
        assert_eq!(exhausts_at(&week, 75_600, 75_600), None);
    }
}
