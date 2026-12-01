# 3. Groups of friends

**Decision.** A small API on Vercel with Upstash Redis. There are no accounts: an invite code (60 random
bits) lets someone in, and each member gets a 256-bit token, stored on the server only as a hash.

**Why not Postgres.** Every app polls every ten minutes, which would keep a serverless Postgres awake
all day. Redis is billed per command and fits the free tier for a handful of friends.

**Consequences.**

- Each change is one Lua script, so joins, removals and the member limit cannot race.
- `shared()` in the core is the only place that decides what is sent, and the server drops any other
  field. Both are covered by tests.
- Everything expires after 60 days without activity. The last member to leave deletes the group.
- Removing a member replaces the invite code. If the owner leaves, the oldest member takes over.
- Whoever runs the server can read the shared data. Percentages are self-reported, so a member could
  fake them: fine among friends, not for anything that matters.
- The server address is fixed at build time, and a token is never sent to a different server.
