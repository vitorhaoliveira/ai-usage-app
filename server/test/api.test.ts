import { afterAll, beforeEach, describe, expect, it } from "vitest";
import { createApp, newCode } from "../src/api.js";
import { connect } from "../src/redis.js";
import { MAX_MEMBERS, nameKey, Store } from "../src/store.js";

const { redis, run } = connect(process.env.REDIS_URL);
let ip = 0;
let clock = 1_800_000_000_000;
let sameIp = false;
const app = createApp(new Store(run), {
  now: () => clock++,
  clientIp: () => (sameIp ? "fixed" : String(ip++)),
});

beforeEach(async () => {
  await redis.flushall();
  sameIp = false;
});
afterAll(() => redis.disconnect());

async function call(method: string, path: string, data?: unknown, token?: string) {
  const res = await app.request(path, {
    method,
    headers: {
      "Content-Type": "application/json",
      ...(token && { Authorization: `Bearer ${token}` }),
    },
    ...(data !== undefined && { body: JSON.stringify(data) }),
  });
  const text = await res.text();
  return { status: res.status, body: text ? JSON.parse(text) : null };
}

const create = async (nickname = "Ana") => (await call("POST", "/v1/groups", { nickname })).body;
const join = (code: string, nickname: string) => call("POST", "/v1/members", { code, nickname });
const usage = (usedPercent = 40) => ({
  services: [
    { service: "claude", windows: [{ id: "five-hour", usedPercent, resetsAt: 1_800_010_000 }] },
  ],
});
const sync = (token: string, data: unknown = usage()) => call("PUT", "/v1/usage", data, token);

describe("joining", () => {
  it("creates, joins and shares usage", async () => {
    const ana = await create();
    const bob = (await join(ana.code, "Bob")).body;
    await sync(ana.token, usage(62));
    const { body } = await sync(bob.token, usage(10));
    expect(body.ownerId).toBe(ana.memberId);
    expect(body.members.map((m: { nickname: string }) => m.nickname)).toEqual(["Ana", "Bob"]);
    expect(body.members[0].services).toEqual(usage(62).services);
  });

  it("accepts codes typed loosely", async () => {
    const { code } = await create();
    const typed = `${code.slice(0, 4)}-${code.slice(4, 8)} ${code.slice(8)}`.toLowerCase();
    expect((await join(typed, "Bob")).status).toBe(201);
  });

  it("rejects wrong codes and repeated names", async () => {
    const { code } = await create("José");
    expect((await join(newCode(), "Bob")).body.error).toBe("bad_code");
    expect((await join(code, "jose")).body.error).toBe("name_taken");
  });

  it("stops at the member limit even when joins race", async () => {
    const { code } = await create();
    const all = await Promise.all(
      Array.from({ length: MAX_MEMBERS + 4 }, (_, i) => join(code, `p${i}`)),
    );
    expect(all.filter((r) => r.status === 201)).toHaveLength(MAX_MEMBERS - 1);
    expect(all.filter((r) => r.body.error === "full")).toHaveLength(5);
  });

  it.each(["", "   ", "a".repeat(25), "a‮b", "<b>", "a\nb", "...", 5])(
    "rejects the nickname %j",
    async (nickname) => {
      expect((await call("POST", "/v1/groups", { nickname })).status).toBe(400);
    },
  );

  it("limits attempts per address", async () => {
    sameIp = true;
    const statuses = [];
    for (let i = 0; i < 21; i++) statuses.push((await join(newCode(), "Bob")).status);
    expect(statuses.slice(0, 20).every((s) => s === 404)).toBe(true);
    expect(statuses[20]).toBe(429);
  });
});

describe("usage", () => {
  it("requires a valid token", async () => {
    expect((await call("PUT", "/v1/usage", usage())).status).toBe(401);
    expect((await sync("x".repeat(43))).body.error).toBe("not_member");
  });

  it("never stores fields outside the contract, nor the token", async () => {
    const ana = await create();
    await sync(ana.token, { ...usage(), project: "secret-project", prompt: "secret-prompt" });
    const keys = await redis.keys("*");
    const dump = JSON.stringify([
      keys,
      ...(await Promise.all(
        keys.map(async (k) => ((await redis.type(k)) === "hash" ? redis.hgetall(k) : redis.get(k))),
      )),
    ]);
    expect(dump).not.toContain("secret");
    expect(dump).not.toContain(ana.token);
    expect(dump).toContain("five-hour");
  });

  it("gives every key an expiry", async () => {
    const ana = await create();
    await sync(ana.token);
    for (const key of await redis.keys("*")) expect(await redis.ttl(key)).toBeGreaterThan(0);
  });

  it.each([
    { services: [{ service: "other", windows: [] }] },
    { services: [{ service: "claude", windows: [{ id: "A B", usedPercent: 1, resetsAt: 9 }] }] },
    { services: [{ service: "claude", windows: [{ id: "a", usedPercent: -1, resetsAt: 9 }] }] },
    { services: "x" },
    null,
  ])("rejects malformed usage %j", async (data) => {
    expect((await sync((await create()).token, data)).status).toBe(400);
  });

  it("rejects oversized bodies and throttles each member", async () => {
    const ana = await create();
    expect((await sync(ana.token, { x: "a".repeat(9000) })).status).toBe(413);
    let last = 0;
    for (let i = 0; i < 121; i++) last = (await sync(ana.token)).status;
    expect(last).toBe(429);
  });

  it("keeps groups apart", async () => {
    const ana = await create();
    const eve = await create("Eve");
    expect((await sync(eve.token)).body.members).toHaveLength(1);
    const res = await call("DELETE", `/v1/members/${ana.memberId}`, undefined, eve.token);
    expect(res.status).toBe(404);
  });
});

describe("leaving and removing", () => {
  it("lets only the owner remove, and replaces the code", async () => {
    const ana = await create();
    const bob = (await join(ana.code, "Bob")).body;
    const del = (id: string, token: string) =>
      call("DELETE", `/v1/members/${id}`, undefined, token);
    expect((await del(ana.memberId, bob.token)).status).toBe(403);
    expect((await del(bob.memberId, ana.token)).status).toBe(204);
    expect((await sync(bob.token)).body.error).toBe("not_member");
    expect((await join(ana.code, "Bob")).body.error).toBe("bad_code");
    const { code } = (await sync(ana.token)).body;
    expect((await join(code, "Bob")).status).toBe(201);
  });

  it("hands ownership to the oldest member and deletes empty groups", async () => {
    const ana = await create();
    const bob = (await join(ana.code, "Bob")).body;
    await join(ana.code, "Cid");
    await call("DELETE", "/v1/members/me", undefined, ana.token);
    const { body } = await sync(bob.token);
    expect(body.ownerId).toBe(bob.memberId);
    expect(body.members).toHaveLength(2);
  });

  it("leaves no data behind when the last member leaves", async () => {
    const ana = await create();
    await sync(ana.token);
    await call("DELETE", "/v1/members/me", undefined, ana.token);
    const left = (await redis.keys("*")).filter((k) => !k.startsWith("r:"));
    expect(left).toEqual([]);
  });
});

it("generates unambiguous codes", () => {
  for (let i = 0; i < 200; i++) expect(newCode()).toMatch(/^[0-9A-HJKMNP-TV-Z]{12}$/);
  expect(nameKey("JOSÉ")).toBe("jose");
});
