import { describe, expect, it } from "vitest";
import type { GroupView } from "../api/generated/GroupView";
import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import {
  canConnect,
  connectionOf,
  leftPercent,
  leftText,
  summarize,
  summarizeGroup,
  toneOf,
  visible,
} from "./usage";

const NOW = new Date(2026, 10, 30, 19, 0).getTime() / 1000;

function provider(name: string, used: number | null, exhaustsIn?: number): ProviderSnapshot {
  return {
    id: name.toLowerCase(),
    name,
    limits:
      used === null
        ? []
        : [
            {
              id: "a",
              label: "Week",
              usedPercent: used,
              resetsAt: NOW + 2880,
              durationSecs: 9000,
              exhaustsAt: exhaustsIn ? NOW + exhaustsIn : null,
            },
          ],
    limitsSource: "enabled",
    limitsObservedAt: NOW,
    usage: null,
    needsSignIn: false,
    notes: [],
    issues: [],
  };
}

describe("what is left", () => {
  it.each([
    [0, 100],
    [38.4, 62],
    [99.9, 1],
    [100, 0],
    [130, 0],
  ])("%d used is %d left", (used, left) => expect(leftPercent(used)).toBe(left));

  it("warns when low or about to run out", () => {
    expect(toneOf({ usedPercent: 50, exhaustsAt: null })).toBe("normal");
    expect(toneOf({ usedPercent: 50, exhaustsAt: 1 })).toBe("low");
    expect(toneOf({ usedPercent: 80, exhaustsAt: null })).toBe("low");
    expect(toneOf({ usedPercent: 100, exhaustsAt: null })).toBe("empty");
  });

  it("puts the emptiest first and hides what was never turned on", () => {
    const off = { ...provider("Cursor", null), limitsSource: "disabled" as const };
    const order = visible([provider("A", 10), off, provider("B", null), provider("C", 90)]);
    expect(order.map((p) => p.name)).toEqual(["C", "A", "B"]);
    const saved = { ...provider("Claude", 50), limitsSource: "disabled" as const };
    expect(visible([saved])).toHaveLength(1);
  });
});

describe("summary", () => {
  it("says what runs out and what to use instead", () => {
    const s = summarize([provider("Claude", 62, 5400), provider("Codex", 10)], NOW);
    expect(s.headline).toMatch(/^Claude runs out at 8:30\sPM$/);
    expect(s.detail).toBe("Codex has plenty left");
  });

  it("says when an empty service is back", () => {
    const s = summarize([provider("Claude", 100), provider("Codex", 10)], NOW);
    expect(s).toEqual({
      headline: "Claude is empty",
      detail: "Back in 48 min. Use Codex meanwhile",
    });
    expect(summarize([provider("A", 100), provider("B", 100)], NOW).headline).toBe(
      "A and B are empty",
    );
  });

  it("covers low, calm and unknown", () => {
    expect(summarize([provider("Claude", 85)], NOW).headline).toBe("Claude is running low");
    expect(summarize([provider("Claude", 20)], NOW).headline).toBe("Plenty left");
    expect(summarize([provider("Claude", null)], NOW).headline).toBe("Waiting for Claude");
  });

  it("does not promise what an old reading cannot know", () => {
    const old = (p: ProviderSnapshot) => ({ ...p, limitsObservedAt: NOW - 3 * 3600 });
    expect(summarize([old(provider("Claude", 20)), provider("Codex", 10)], NOW)).toEqual({
      headline: "Claude may have less left",
      detail: "Last reading 3 h ago",
    });
    expect(summarize([old(provider("Claude", 20)), provider("Codex", 85)], NOW).detail).toBe(
      "Resets in 48 min",
    );
    expect(summarize([old(provider("Claude", 100))], NOW).headline).toBe("Claude is empty");
    expect([leftText(20, true), leftText(20, false), leftText(100, true)]).toEqual([
      "≤80%",
      "80%",
      "0%",
    ]);
  });

  it("tells what to do next when there is no data", () => {
    const off = { ...provider("Claude", null), limitsSource: "disabled" as const };
    expect(summarize([provider("Claude", null), off], NOW).detail).toMatch(/send a message/);
    expect(summarize([off], NOW).headline).toBe("Nothing connected");
    const broken = { ...provider("Cursor", null), issues: ["Expired"] };
    expect(summarize([broken, off], NOW).headline).toBe("No limits to show");
    expect(summarize([], NOW).headline).toBe("Nothing connected");
  });

  it("counts as connected only what really answered", () => {
    const p = provider("Codex", null);
    expect(connectionOf(p)).toBe("waiting");
    expect(connectionOf({ ...p, needsSignIn: true, issues: ["x"] })).toBe("signIn");
    expect(connectionOf({ ...p, issues: ["x"] })).toBe("failing");
    expect(connectionOf({ ...p, limitsSource: "disabled" })).toBe("off");
    expect(connectionOf(provider("Codex", 10))).toBe("connected");
    const signIn = { ...p, needsSignIn: true, issues: ["x"] };
    expect(summarize([signIn], NOW).headline).toBe("Sign in to Codex");
    expect(canConnect([signIn])).toBe(true);
  });

  it("sums up the group", () => {
    const m = (nickname: string, peak: number | null, isMe = false) => ({
      id: nickname,
      nickname,
      isMe,
      peak,
      service: "claude",
      resetsAt: NOW + 2880,
    });
    const group = (...members: ReturnType<typeof m>[]): GroupView => ({
      available: true,
      joined: true,
      code: "X",
      isOwner: false,
      members,
      issue: null,
    });
    expect(summarizeGroup(group(m("Bob", 100), m("Ana", 10, true)), NOW)).toEqual({
      headline: "You have the most left",
      detail: "Bob is out for 48 min",
    });
    expect(summarizeGroup(group(m("Ana", 10, true)), NOW).headline).toBe("Just you so far");
    expect(summarizeGroup(group(m("A", null), m("B", null)), NOW).headline).toBe(
      "Waiting for data",
    );
    expect(summarizeGroup(group(m("A", 100), m("B", 100)), NOW).headline).toBe("Everyone is out");
  });
});
