import { Redis, type RedisConfigNodejs } from "@upstash/redis";
import type { Eval } from "./store.js";

/** Every value comes back as the string that was stored, without JSON or base64 guessing. */
export function upstash(config: Pick<RedisConfigNodejs, "url" | "token">): Eval {
  const redis = new Redis({
    ...config,
    automaticDeserialization: false,
    responseEncoding: false,
    enableTelemetry: false,
    enableAutoPipelining: false,
    // Scripts are not idempotent: repeating a join that went through would fail as a taken name.
    retry: false,
  });
  return (script, keys, args) => redis.eval(script, keys, args);
}
