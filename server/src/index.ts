import type { Context } from "hono";
import { createApp } from "./api.js";
import { Store } from "./store.js";
import { upstash } from "./upstash.js";

// Vercel uses this file as the entry point because it imports hono and no src/app.ts exists.

// The Vercel integration may use either pair of names.
const url = process.env.UPSTASH_REDIS_REST_URL ?? process.env.KV_REST_API_URL;
const token = process.env.UPSTASH_REDIS_REST_TOKEN ?? process.env.KV_REST_API_TOKEN;
if (!url || !token) throw new Error("Upstash Redis is not configured");

export default createApp(new Store(upstash({ url, token })), {
  // Vercel overwrites this header, so clients cannot forge it.
  clientIp: (c: Context) => c.req.header("x-real-ip") ?? "unknown",
});
