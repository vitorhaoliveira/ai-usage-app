import { describe, expect, it } from "vitest";
import { formatDuration, formatMoment, formatRough } from "./format";

describe("format", () => {
  it.each([
    [0, "1 min"],
    [59 * 60, "59 min"],
    [4800, "1 h 20 min"],
    [90_000, "1 d 1 h"],
  ])("formats %d s", (s, text) => expect(formatDuration(s)).toBe(text));

  it("shortens a moment by how far away it is", () => {
    const now = new Date(2026, 10, 30, 10, 0).getTime() / 1000;
    const at = (day: number, hour: number) => new Date(2026, 10, day, hour, 5).getTime() / 1000;
    expect(formatMoment(at(30, 16), now)).toMatch(/^at 4:05\sPM$/);
    expect(formatMoment(at(33, 16), now)).toMatch(/^Thu 4:05\sPM$/);
    expect(formatMoment(at(54, 16), now)).toBe("Dec 24");
  });
});

it("rough durations use a single unit", () => {
  expect([5, 3_540, 19_200, 86_400, 500_400].map(formatRough)).toEqual([
    "1 min",
    "59 min",
    "5 h",
    "24 h",
    "6 d",
  ]);
});
