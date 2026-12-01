import { Redis } from "ioredis";
import RedisMock from "ioredis-mock";
import type { Eval } from "./store.js";

/** Development and tests only. Without a URL, an in-memory imitation is used. */
export function connect(url?: string) {
  const redis: Redis = url ? new Redis(url) : new RedisMock();
  const run: Eval = (script, keys, args) => redis.eval(script, keys.length, ...keys, ...args);
  return { redis, run };
}
