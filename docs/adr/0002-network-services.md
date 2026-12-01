# 2. Services that need the network

**Decision.** Copilot and Cursor expose no local quota, so they use undocumented endpoints with the
user's existing sign-in. They are opt-in, read-only and isolated behind `QuotaSource`. Copilot goes
through the GitHub CLI. Cursor needs its local session, which is sent only to cursor.com.

**Consequences.**

- Fetches run off the refresh thread, with a timeout and exponential backoff up to one hour.
- A failure keeps the last value, shows the error, and never affects the other services.
- Encrypted Cursor sessions would need Keychain access. We report them instead of decrypting.
- ADR 1 still holds for Claude: no network and no credentials.

**Codex.** Session logs only hold limits after use on this computer. Once connected, the app asks
`codex app-server`, a documented local protocol, using the CLI or the copy inside editor extensions.
