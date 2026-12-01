// Local server with in-memory data: `pnpm --filter ai-usage-server dev`.
import { serve } from "@hono/node-server";
import { createApp } from "./api.js";
import { connect } from "./redis.js";
import { Store } from "./store.js";

const { run } = connect(process.env.REDIS_URL);
const app = createApp(new Store(run), { clientIp: () => "local" });
serve({ fetch: app.fetch, port: 8787, hostname: "127.0.0.1" }, ({ port }) =>
  console.log(`http://127.0.0.1:${port}`),
);
