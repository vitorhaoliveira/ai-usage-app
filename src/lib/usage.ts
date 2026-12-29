import type { GroupView } from "../api/generated/GroupView";
import type { LimitWindow } from "../api/generated/LimitWindow";
import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import { formatDuration, formatMoment, formatRough } from "./format";
import { SERVICES } from "./services";

/** Whole percentage left. Only a limit that really ran out shows zero. */
export function leftPercent(used: number): number {
  return used >= 100 ? 0 : Math.min(100, Math.max(1, Math.round(100 - used)));
}

export type Tone = "normal" | "low" | "empty";

export function toneOf(limit: Pick<LimitWindow, "usedPercent" | "exhaustsAt">): Tone {
  const left = leftPercent(limit.usedPercent);
  if (left === 0) return "empty";
  return left <= 20 || limit.exhaustsAt !== null ? "low" : "normal";
}

/** The limit that stops you first. */
export function tightest(p: ProviderSnapshot): LimitWindow | undefined {
  return [...p.limits].sort((a, b) => b.usedPercent - a.usedPercent)[0];
}

export type Connection = "off" | "blocked" | "waiting" | "signIn" | "failing" | "connected";

/** Turned on is not the same as working: only an answer counts as connected. */
export function connectionOf(p: ProviderSnapshot): Connection {
  if (p.limitsSource === "conflict") return "blocked";
  if (p.limitsSource === "disabled") return "off";
  if (p.needsSignIn) return "signIn";
  if (p.issues.length > 0) return "failing";
  return p.limits.length > 0 || p.notes.length > 0 ? "connected" : "waiting";
}

/** Whether there is still something the user could connect. */
export const canConnect = (providers: ProviderSnapshot[]) =>
  providers.some((p) => p.id in SERVICES && ["off", "signIn", "failing"].includes(connectionOf(p)));

/** Short enough for a tile. */
export const shortLabel = (l: LimitWindow) => (l.durationSecs === 18_000 ? "5 h" : l.label);

const STALE_SECS = 600;

/** How old a reading is, only when old enough to differ from the service's own page. */
export function staleFor(p: ProviderSnapshot, now: number): number | null {
  if (p.limits.length === 0 || p.limitsObservedAt === null) return null;
  const age = now - p.limitsObservedAt;
  return age >= STALE_SECS ? age : null;
}

/** Usage only grows within a window, so an old reading is the most that can be left. */
export function leftText(used: number, stale: boolean): string {
  const left = leftPercent(used);
  return stale && left > 0 ? `≤${left}%` : `${left}%`;
}

/** Services in use, the emptiest first and those without data last. */
export function visible(providers: ProviderSnapshot[]): ProviderSnapshot[] {
  const used = (p: ProviderSnapshot) => tightest(p)?.usedPercent ?? -1;
  return providers
    .filter(
      (p) =>
        p.limitsSource !== "disabled" || p.limits.length > 0 || (p.usage?.week.tokens ?? 0) > 0,
    )
    .sort((a, b) => used(b) - used(a));
}

const list = new Intl.ListFormat("en-US");
const PLENTY = 50;

export interface Summary {
  headline: string;
  detail: string;
}

/** Answers "can I keep going, and with what?" in two short lines. */
export function summarize(providers: ProviderSnapshot[], now: number): Summary {
  const known = providers.flatMap((p) => {
    const limit = tightest(p);
    return limit
      ? [{ name: p.name, limit, left: leftPercent(limit.usedPercent), age: staleFor(p, now) }]
      : [];
  });
  if (known.length === 0) {
    const signIn = providers.find((p) => connectionOf(p) === "signIn");
    if (signIn)
      return { headline: `Sign in to ${signIn.name}`, detail: "Open it below to see how" };
    const waiting = providers.find((p) => connectionOf(p) === "waiting");
    const step = waiting && SERVICES[waiting.id]?.waiting;
    if (waiting && step) return { headline: `Waiting for ${waiting.name}`, detail: step };
    const connected = providers.some(
      (p) => p.limitsSource === "enabled" || p.limitsSource === "automatic",
    );
    return connected
      ? { headline: "No limits to show", detail: "Open a service to see why" }
      : { headline: "Nothing connected", detail: "Connect a service to see what is left" };
  }
  const roomy = (except: string[]) =>
    known
      .filter((k) => k.left >= PLENTY && k.age === null && !except.includes(k.name))
      .map((k) => k.name);
  const empty = known.filter((k) => k.left === 0);
  if (empty.length > 0) {
    const names = empty.map((k) => k.name);
    const next = Math.min(...empty.map((k) => k.limit.resetsAt));
    const back = `Back in ${formatDuration(next - now)}`;
    const other = roomy(names)[0];
    return {
      headline: `${list.format(names)} ${names.length > 1 ? "are" : "is"} empty`,
      detail: other ? `${back}. Use ${other} meanwhile` : back,
    };
  }
  const ending = known
    .filter((k) => k.limit.exhaustsAt !== null)
    .sort((a, b) => Number(a.limit.exhaustsAt) - Number(b.limit.exhaustsAt))[0];
  const low = known.filter((k) => k.left <= 20).sort((a, b) => a.left - b.left)[0];
  const focus = ending ?? low;
  const rest = roomy(focus ? [focus.name] : []);
  const others =
    rest.length > 0 ? `${list.format(rest)} ${rest.length > 1 ? "have" : "has"} plenty left` : "";
  if (ending) {
    const at = formatMoment(Number(ending.limit.exhaustsAt), now);
    return {
      headline: `${ending.name} runs out ${at}`,
      detail: others || "Slow down to make it last",
    };
  }
  if (low) {
    const left = formatDuration(low.limit.resetsAt - now);
    return { headline: `${low.name} is running low`, detail: others || `Resets in ${left}` };
  }
  const old = known.filter((k) => k.age !== null).sort((a, b) => Number(b.age) - Number(a.age));
  if (old[0]) {
    return {
      headline: `${list.format(old.map((k) => k.name))} may have less left`,
      detail: `Last reading ${formatRough(Number(old[0].age))} ago`,
    };
  }
  return { headline: "Plenty left", detail: "At this pace, everything lasts until the reset" };
}

const SERVICE: Record<string, string> = {
  claude: "Claude",
  codex: "Codex",
  copilot: "Copilot",
  cursor: "Cursor",
};

export const serviceName = (id: string | null) => SERVICE[id ?? ""] ?? "Limit";

export function summarizeGroup(group: GroupView, now: number): Summary {
  const known = group.members.filter((m) => m.peak !== null);
  if (group.members.length < 2) {
    return { headline: "Just you so far", detail: "Send the invite code to your friends" };
  }
  const best = known[known.length - 1];
  if (!best || best.peak === null) {
    return { headline: "Waiting for data", detail: "It arrives within ten minutes" };
  }
  const out = known.find((m) => Number(m.peak) >= 100);
  const name = (m: { isMe: boolean; nickname: string }) => (m.isMe ? "You" : m.nickname);
  if (best.peak >= 100) return { headline: "Everyone is out", detail: "Time for a break" };
  return {
    headline: `${name(best)} ${best.isMe ? "have" : "has"} the most left`,
    detail: out
      ? `${name(out)} ${out.isMe ? "are" : "is"} out for ${formatDuration(Number(out.resetsAt) - now)}`
      : "Nobody has run out",
  };
}
