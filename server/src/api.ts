import { createHash, randomBytes, randomUUID } from "node:crypto";
import { type Context, Hono } from "hono";
import { bodyLimit } from "hono/body-limit";
import { HTTPException } from "hono/http-exception";
import { z } from "zod";
import type { NewMember, Session, Store } from "./store.js";

const CODE_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_LENGTH = 12;
const HOUR = 3600;

const nickname = z
  .string()
  .transform((s) => s.normalize("NFC").trim().replace(/ +/g, " "))
  .pipe(
    z
      .string()
      .regex(/^[\p{L}\p{M}\p{N} ._'-]{1,24}$/u)
      .regex(/[\p{L}\p{N}]/u),
  );

const code = z
  .string()
  .max(40)
  .transform((s) => s.toUpperCase().replace(/[\s-]/g, "").replace(/O/g, "0").replace(/[IL]/g, "1"))
  .pipe(z.string().regex(/^[0-9A-HJKMNP-TV-Z]{12}$/));

// Unknown keys are dropped, so nothing beyond this can ever be stored.
const usage = z.object({
  services: z
    .array(
      z.object({
        service: z.enum(["claude", "codex", "copilot", "cursor"]),
        windows: z
          .array(
            z.object({
              id: z.string().regex(/^[a-z0-9-]{1,24}$/),
              usedPercent: z.number().min(0).max(1000),
              resetsAt: z.number().int().positive().max(4102444800),
            }),
          )
          .max(6),
      }),
    )
    .max(4),
});

const storedUsage = usage.extend({ updatedAt: z.number() });

const sha256 = (s: string) => createHash("sha256").update(s).digest("hex");

export function newCode(): string {
  // 32 symbols, so taking five bits of each byte is unbiased: 60 bits in total.
  return Array.from(randomBytes(CODE_LENGTH), (b) => CODE_ALPHABET[b & 31]).join("");
}

function newMember(name: string, now: number): NewMember & { token: string } {
  const token = randomBytes(32).toString("base64url");
  return {
    member: { id: randomUUID(), nickname: name, joinedAt: now },
    token,
    tokenHash: sha256(token),
  };
}

const fail = (c: Context, status: 400 | 401 | 403 | 404 | 409 | 413 | 429 | 500, error: string) =>
  c.json({ error }, status);

async function body<T>(c: Context, schema: z.ZodType<T>): Promise<T> {
  const parsed = schema.safeParse(await c.req.json().catch(() => null));
  if (!parsed.success) throw new HTTPException(400);
  return parsed.data;
}

export interface Options {
  now?: () => number;
  /** Must return an address the client cannot choose. */
  clientIp: (c: Context) => string;
}

export function createApp(store: Store, { now = Date.now, clientIp }: Options) {
  const app = new Hono();
  app.use(bodyLimit({ maxSize: 8 * 1024, onError: (c) => fail(c, 413, "too_large") }));
  app.use(async (c, next) => {
    await next();
    c.header("Cache-Control", "no-store");
    c.header("X-Content-Type-Options", "nosniff");
  });
  app.notFound((c) => fail(c, 404, "not_found"));
  app.onError((e, c) => {
    if (e instanceof HTTPException) return fail(c, 400, "invalid");
    console.error("unhandled", e instanceof Error ? e.name : "error");
    return fail(c, 500, "internal");
  });

  /** Limits guessing of codes and mass creation. Only a hash is kept, for an hour. */
  const ipAllowed = (c: Context) => store.allow(`ip:${sha256(clientIp(c))}`, 20, HOUR);

  const authenticate = async (c: Context): Promise<{ s: Session; hash: string } | null> => {
    const token = /^Bearer ([\w-]{43})$/.exec(c.req.header("Authorization") ?? "")?.[1];
    if (!token) return null;
    const hash = sha256(token);
    const s = await store.session(hash);
    return s && { s, hash };
  };

  app.post("/v1/groups", async (c) => {
    if (!(await ipAllowed(c))) return fail(c, 429, "rate_limited");
    const input = await body(c, z.object({ nickname }));
    const who = newMember(input.nickname, now());
    const invite = newCode();
    const result = await store.create(randomUUID(), invite, who);
    if (result !== "ok") return fail(c, 500, "internal");
    return c.json({ memberId: who.member.id, token: who.token, code: invite }, 201);
  });

  app.post("/v1/members", async (c) => {
    if (!(await ipAllowed(c))) return fail(c, 429, "rate_limited");
    const input = await body(c, z.object({ nickname, code }));
    const who = newMember(input.nickname, now());
    const result = await store.join(input.code, who);
    if (result === "bad_code") return fail(c, 404, "bad_code");
    if (result !== "ok") return fail(c, 409, result);
    return c.json({ memberId: who.member.id, token: who.token, code: input.code }, 201);
  });

  app.put("/v1/usage", async (c) => {
    const auth = await authenticate(c);
    if (!auth) return fail(c, 401, "not_member");
    if (!(await store.allow(`m:${auth.s.memberId}`, 120, HOUR)))
      return fail(c, 429, "rate_limited");
    const input = await body(c, usage);
    const updatedAt = Math.floor(now() / 1000);
    const group = await store.sync(auth.s, auth.hash, JSON.stringify({ ...input, updatedAt }));
    if (!group) return fail(c, 401, "not_member");
    const members = group.members.map((m) => {
      const saved = storedUsage.safeParse(JSON.parse(group.usage.get(m.id) ?? "null"));
      return {
        id: m.id,
        nickname: m.nickname,
        updatedAt: saved.success ? saved.data.updatedAt : null,
        services: saved.success ? saved.data.services : [],
      };
    });
    return c.json({ code: group.code, ownerId: group.ownerId, members });
  });

  app.delete("/v1/members/:id", async (c) => {
    const auth = await authenticate(c);
    if (!auth) return fail(c, 401, "not_member");
    const id = c.req.param("id");
    const target = id === "me" ? auth.s.memberId : id;
    const result = await store.remove(auth.s, target, newCode());
    if (result === "forbidden") return fail(c, 403, "forbidden");
    if (result !== "ok") return fail(c, 404, "not_found");
    return c.body(null, 204);
  });

  return app;
}
