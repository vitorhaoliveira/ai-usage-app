# 1. Claude data sources

**Decision.** Percentages come from the status line's `rate_limits`, a documented field. Tokens come
from local JSONL files. We use neither the OAuth token nor internal endpoints.

**Consequences.**

- No network and no credentials, but percentages only update through terminal use.
- The status line also runs without a new answer, repeating stale values. A session's
  `cost.total_api_duration_ms` only grows when Claude answers, so a reading counts, even a lower one,
  when it grew since that session's last run, and is ignored when it did not. For a session seen for
  the first time, or without that field, the highest value within a window wins.
- The JSONL format is not a public contract: unknown lines are ignored.
- `settings.json` only changes on user action, after a backup, and never replaces another status line.

**Sign-in.** Anthropic does not let third-party apps offer claude.ai login or handle its credentials
([policy](https://code.claude.com/docs/en/legal-and-compliance.md), checked 2026-12-01). The app only
asks `claude auth status` whether Claude Code is signed in, and shows the command to run. Whether
showing limits from the status line needs approval for wide distribution is an open question.
