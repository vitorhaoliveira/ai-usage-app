import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { afterAll, beforeAll, expect, it } from "vitest";
import { createApp } from "../src/api.js";
import { connect } from "../src/redis.js";
import { Store } from "../src/store.js";
import { upstash } from "../src/upstash.js";

const { redis, run } = connect();
let server: Server;
let url = "";
const requests: string[] = [];

/** Imitates Upstash's REST API: a JSON array in, `{ result }` out. */
beforeAll(async () => {
  server = createServer(async (req, res) => {
    let text = "";
    for await (const chunk of req) text += chunk;
    const [name, script, count, ...rest] = JSON.parse(text) as string[];
    const valid = name === "eval" && req.headers.authorization === "Bearer secret";
    requests.push(`${req.method} ${req.url}`);
    const n = Number(count);
    const result = valid
      ? await run(String(script), rest.slice(0, n), rest.slice(n).map(String))
      : null;
    res.statusCode = valid ? 200 : 400;
    res.setHeader("Content-Type", "application/json");
    res.end(JSON.stringify(valid ? { result: result ?? null } : { error: "unexpected request" }));
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
});
afterAll(() => {
  server.close();
  redis.disconnect();
});

it("works end to end through the Upstash client", async () => {
  const app = createApp(new Store(upstash({ url, token: "secret" })), { clientIp: () => "ip" });
  const call = (method: string, path: string, data?: unknown, token = "") =>
    app.request(path, {
      method,
      headers: { Authorization: `Bearer ${token}` },
      ...(data !== undefined && { body: JSON.stringify(data) }),
    });
  // A numeric name would come back as a number if deserialization were on.
  const created = await call("POST", "/v1/groups", { nickname: "123" });
  const ana = (await created.json()) as { token: string };
  const services = [{ service: "codex", windows: [{ id: "a", usedPercent: 1.5, resetsAt: 9 }] }];
  const res = await call("PUT", "/v1/usage", { services }, ana.token);
  expect(res.status).toBe(200);
  const board = (await res.json()) as { members: unknown[] };
  expect(board.members[0]).toMatchObject({ nickname: "123", services });
  expect((await call("DELETE", "/v1/members/me", undefined, ana.token)).status).toBe(204);
  expect((await call("PUT", "/v1/usage", { services }, ana.token)).status).toBe(401);
  expect(new Set(requests)).toEqual(new Set(["POST /"]));
});

it("does not repeat a request that failed", async () => {
  requests.length = 0;
  await expect(upstash({ url, token: "wrong" })("return 1", [], [])).rejects.toThrow();
  expect(requests).toHaveLength(1);
});
