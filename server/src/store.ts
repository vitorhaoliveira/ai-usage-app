/** Runs a Lua script atomically. Implemented by Upstash in production and ioredis elsewhere. */
export type Eval = (script: string, keys: string[], args: string[]) => Promise<unknown>;

export interface Member {
  id: string;
  nickname: string;
  joinedAt: number;
}

export interface Session {
  groupId: string;
  memberId: string;
}

export interface Group {
  ownerId: string;
  code: string;
  members: Member[];
  /** Raw JSON by member id. */
  usage: Map<string, string>;
}

export const MAX_MEMBERS = 20;
/** Everything about a group is deleted after this long without any activity. */
const TTL_SECONDS = 60 * 24 * 3600;
const TTL = String(TTL_SECONDS);

// Group hash fields: owner, code, m:<id> = member JSON, n:<name> = id, t:<id> = token hash, j:<id> = join time.
const groupKey = (id: string) => `g:${id}`;
const usageKey = (id: string) => `u:${id}`;
const codeKey = (code: string) => `c:${code}`;
const tokenKey = (hash: string) => `t:${hash}`;

const ADD = `
if ARGV[1] == 'create' then
  if redis.call('EXISTS', KEYS[2]) == 1 then return 'collision' end
  redis.call('HSET', KEYS[1], 'owner', ARGV[3], 'code', ARGV[8])
  redis.call('SET', KEYS[2], ARGV[2], 'EX', ARGV[7])
elseif redis.call('GET', KEYS[2]) ~= ARGV[2] then
  return 'bad_code'
end
local count = 0
for _, field in ipairs(redis.call('HKEYS', KEYS[1])) do
  if string.sub(field, 1, 2) == 'm:' then count = count + 1 end
end
if count >= tonumber(ARGV[9]) then return 'full' end
if redis.call('HSETNX', KEYS[1], 'n:' .. ARGV[5], ARGV[3]) == 0 then return 'name_taken' end
redis.call('HSET', KEYS[1], 'm:' .. ARGV[3], ARGV[4], 't:' .. ARGV[3], ARGV[6], 'j:' .. ARGV[3], ARGV[10])
redis.call('SET', KEYS[3], ARGV[2] .. ':' .. ARGV[3], 'EX', ARGV[7])
redis.call('EXPIRE', KEYS[1], ARGV[7])
redis.call('EXPIRE', KEYS[2], ARGV[7])
return 'ok'`;

// Also used to remove someone else, which replaces the code so they cannot rejoin.
const REMOVE = `
local owner = redis.call('HGET', KEYS[1], 'owner')
if ARGV[1] ~= ARGV[2] and owner ~= ARGV[1] then return 'forbidden' end
if not redis.call('HGET', KEYS[1], 'm:' .. ARGV[2]) then return 'not_found' end
local hash = redis.call('HGET', KEYS[1], 't:' .. ARGV[2])
redis.call('DEL', 't:' .. hash)
redis.call('HDEL', KEYS[1], 'm:' .. ARGV[2], 't:' .. ARGV[2], 'j:' .. ARGV[2], 'n:' .. ARGV[3])
redis.call('HDEL', KEYS[2], ARGV[2])
local code = redis.call('HGET', KEYS[1], 'code')
local next_id, next_at = nil, nil
for _, field in ipairs(redis.call('HKEYS', KEYS[1])) do
  if string.sub(field, 1, 2) == 'm:' then
    local at = tonumber(redis.call('HGET', KEYS[1], 'j:' .. string.sub(field, 3)))
    if next_at == nil or at < next_at then next_id, next_at = string.sub(field, 3), at end
  end
end
if next_id == nil then
  redis.call('DEL', KEYS[1], KEYS[2], 'c:' .. code)
  return 'ok'
end
if owner == ARGV[2] then redis.call('HSET', KEYS[1], 'owner', next_id) end
if ARGV[1] ~= ARGV[2] then
  redis.call('DEL', 'c:' .. code)
  redis.call('HSET', KEYS[1], 'code', ARGV[4])
  redis.call('SET', 'c:' .. ARGV[4], ARGV[5], 'EX', ARGV[6])
end
return 'ok'`;

const SYNC = `
if redis.call('HEXISTS', KEYS[1], 'm:' .. ARGV[1]) == 0 then return {} end
redis.call('HSET', KEYS[2], ARGV[1], ARGV[2])
redis.call('EXPIRE', KEYS[1], ARGV[3])
redis.call('EXPIRE', KEYS[2], ARGV[3])
redis.call('EXPIRE', KEYS[3], ARGV[3])
redis.call('EXPIRE', 'c:' .. redis.call('HGET', KEYS[1], 'code'), ARGV[3])
return {redis.call('HGETALL', KEYS[1]), redis.call('HGETALL', KEYS[2])}`;

const LIMIT = `
local n = redis.call('INCR', KEYS[1])
if n == 1 then redis.call('EXPIRE', KEYS[1], ARGV[1]) end
return n`;

const GET = `return redis.call('GET', KEYS[1])`;

/** Lowercase and accent-free, so look-alike names cannot coexist. */
export const nameKey = (nickname: string) =>
  nickname.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();

export interface NewMember {
  member: Member;
  tokenHash: string;
}

export class Store {
  constructor(private readonly run: Eval) {}

  create(groupId: string, code: string, who: NewMember) {
    return this.add("create", groupId, code, who);
  }

  async join(code: string, who: NewMember) {
    const groupId = await this.run(GET, [codeKey(code)], []);
    return typeof groupId === "string" ? this.add("join", groupId, code, who) : "bad_code";
  }

  private async add(mode: string, groupId: string, code: string, { member, tokenHash }: NewMember) {
    const keys = [groupKey(groupId), codeKey(code), tokenKey(tokenHash)];
    const args = [
      mode,
      groupId,
      member.id,
      JSON.stringify(member),
      nameKey(member.nickname),
      tokenHash,
      TTL,
      code,
      String(MAX_MEMBERS),
      String(member.joinedAt),
    ];
    return String(await this.run(ADD, keys, args));
  }

  async session(tokenHash: string): Promise<Session | null> {
    const found = await this.run(GET, [tokenKey(tokenHash)], []);
    const [groupId, memberId] = typeof found === "string" ? found.split(":") : [];
    return groupId && memberId ? { groupId, memberId } : null;
  }

  async sync(s: Session, tokenHash: string, usage: string): Promise<Group | null> {
    const keys = [groupKey(s.groupId), usageKey(s.groupId), tokenKey(tokenHash)];
    const result = (await this.run(SYNC, keys, [s.memberId, usage, TTL])) as string[][];
    const [fields, usages] = result;
    if (!fields || !usages) return null;
    const group = pairs(fields);
    const members = [...group]
      .filter(([field]) => field.startsWith("m:"))
      .map(([, json]) => JSON.parse(json) as Member)
      .sort((a, b) => a.joinedAt - b.joinedAt);
    return {
      ownerId: group.get("owner") ?? "",
      code: group.get("code") ?? "",
      members,
      usage: pairs(usages),
    };
  }

  async remove(s: Session, targetId: string, newCode: string): Promise<string> {
    const read = `return redis.call('HGET', KEYS[1], 'm:' .. ARGV[1])`;
    const json = await this.run(read, [groupKey(s.groupId)], [targetId]);
    if (typeof json !== "string") return "not_found";
    const { nickname } = JSON.parse(json) as Member;
    const keys = [groupKey(s.groupId), usageKey(s.groupId)];
    const args = [s.memberId, targetId, nameKey(nickname), newCode, s.groupId, TTL];
    return String(await this.run(REMOVE, keys, args));
  }

  /** Counts a hit and tells whether it is still within the limit. */
  async allow(key: string, limit: number, seconds: number): Promise<boolean> {
    return Number(await this.run(LIMIT, [`r:${key}`], [String(seconds)])) <= limit;
  }
}

function pairs(flat: string[]): Map<string, string> {
  const map = new Map<string, string>();
  for (let i = 0; i + 1 < flat.length; i += 2) map.set(flat[i] as string, flat[i + 1] as string);
  return map;
}
