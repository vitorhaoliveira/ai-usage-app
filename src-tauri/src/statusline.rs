use crate::paths;
use ai_usage_core::claude::limits::{LimitsStore, Reading};
use std::io::{Read, Write};

/// Never fails: an error here must not disrupt the user's terminal.
pub fn run() {
    let mut input = Vec::new();
    if std::io::stdin()
        .take(4 << 20)
        .read_to_end(&mut input)
        .is_err()
    {
        return;
    }
    let Ok(path) = paths::limits_file() else {
        return;
    };
    let now = chrono::Utc::now().timestamp();
    let new = Reading::from_statusline(&input).unwrap_or_default();
    if let Ok(limits) = LimitsStore::new(path).record(&new, now) {
        let _ = writeln!(std::io::stdout(), "{}", limits.summary(now));
    }
}
