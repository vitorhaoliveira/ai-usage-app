import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { App } from "./App";
import * as api from "./api/client";
import type { GroupView } from "./api/generated/GroupView";
import type { Prefs } from "./api/generated/Prefs";
import type { ProviderSnapshot } from "./api/generated/ProviderSnapshot";
import type { Snapshot } from "./api/generated/Snapshot";

vi.mock("./api/client");
vi.stubGlobal(
  "ResizeObserver",
  class {
    observe() {}
    disconnect() {}
  },
);

const totals = { tokens: 1500, outputTokens: 100, estimatedUsd: 2.5, unpricedMessages: 0 };
const claude: ProviderSnapshot = {
  id: "claude",
  name: "Claude",
  limits: [
    {
      id: "five-hour",
      label: "5-hour session",
      usedPercent: 62,
      resetsAt: 9000,
      durationSecs: 18_000,
      exhaustsAt: 4000,
    },
  ],
  limitsSource: "enabled",
  limitsObservedAt: 900,
  usage: { today: totals, week: totals },
  needsSignIn: false,
  notes: [],
  issues: [],
};
const off: ProviderSnapshot = { ...claude, limits: [], limitsSource: "disabled" };
const copilotOff: ProviderSnapshot = { ...off, id: "copilot", name: "GitHub Copilot", usage: null };
const prefs: Prefs = {
  notifications: true,
  codex: false,
  copilot: false,
  cursor: false,
  onboarded: true,
};
const noGroup: GroupView = {
  available: false,
  joined: false,
  code: null,
  isOwner: false,
  members: [],
  issue: null,
};
const person = (id: string, nickname: string, peak: number | null, isMe = false) => ({
  id,
  nickname,
  isMe,
  peak,
  service: peak === null ? null : "claude",
  resetsAt: peak === null ? null : 9000,
});
const joined: GroupView = {
  ...noGroup,
  available: true,
  joined: true,
  code: "ABCD1234EFGH",
  isOwner: true,
  members: [person("b", "Bob", 91), person("a", "Ana", 40, true), person("c", "Cid", null)],
};

let push: (s: Snapshot) => void;
const show = (...providers: ProviderSnapshot[]) =>
  vi.mocked(api.getSnapshot).mockResolvedValue({ generatedAt: 1000, providers });
const click = async (name: string) => fireEvent.click(await screen.findByRole("button", { name }));

beforeEach(() => {
  vi.resetAllMocks();
  show(claude);
  vi.mocked(api.getPrefs).mockResolvedValue(prefs);
  vi.mocked(api.getOpenAtLogin).mockResolvedValue(false);
  vi.mocked(api.getGroup).mockResolvedValue(noGroup);
  vi.mocked(api.onGroup).mockResolvedValue(() => {});
  vi.mocked(api.onShown).mockResolvedValue(() => {});
  vi.mocked(api.setLimitsEnabled).mockResolvedValue();
  vi.mocked(api.setPref).mockResolvedValue(prefs);
  vi.mocked(api.onSnapshot).mockImplementation(async (handler) => {
    push = handler;
    return () => {};
  });
});
afterEach(cleanup);

it("shows what is left and ignores stale data", async () => {
  render(<App />);
  await screen.findByText("38%");
  const at = (generatedAt: number, usedPercent: number): Snapshot => ({
    generatedAt,
    providers: [
      {
        ...claude,
        limitsObservedAt: generatedAt,
        limits: claude.limits.map((l) => ({ ...l, usedPercent })),
      },
    ],
  });
  act(() => push(at(2000, 90)));
  act(() => push(at(1500, 5)));
  expect(screen.getByText("10%")).toBeTruthy();
});

it("opens a service and goes back", async () => {
  render(<App />);
  fireEvent.click(await screen.findByText("Claude"));
  expect(screen.getByRole("img", { name: "5-hour session: 38% left" })).toBeTruthy();
  expect(screen.getByText(/^Runs out/)).toBeTruthy();
  expect(screen.getAllByText("1.5K tokens")).toHaveLength(2);
  await click("Back");
  expect(await screen.findByRole("button", { name: "Settings" })).toBeTruthy();
});

it("shows problems on the tile and explains them inside", async () => {
  show({ ...claude, id: "cursor", name: "Cursor", limits: [], usage: null, issues: ["Expired"] });
  render(<App />);
  await screen.findByText("Needs attention");
  fireEvent.click(screen.getByText("Cursor"));
  expect(screen.getByRole("alert").textContent).toBe("Expired");
});

it("starts by asking what to connect, saying what each one does", async () => {
  vi.mocked(api.getPrefs).mockResolvedValue({ ...prefs, onboarded: false });
  show(off, copilotOff);
  render(<App />);
  await screen.findByText(/GitHub CLI/);
  expect(api.setPref).not.toHaveBeenCalled();
  await click("Connect GitHub Copilot");
  await vi.waitFor(() => expect(api.setPref).toHaveBeenCalledWith("copilot", true));
  await vi.waitFor(() =>
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Not now" }).disabled).toBe(false),
  );
  await click("Not now");
  await vi.waitFor(() => expect(api.setPref).toHaveBeenCalledWith("onboarded", true));
  expect(await screen.findByRole("button", { name: "Settings" })).toBeTruthy();
});

it("shows the error when connecting fails", async () => {
  vi.mocked(api.setLimitsEnabled).mockRejectedValue("conflict");
  show(off);
  render(<App />);
  fireEvent.click(await screen.findByText("Claude"));
  await click("Show limits");
  expect((await screen.findByRole("alert")).textContent).toBe("conflict");
});

it("never offers to replace another status line", async () => {
  show({ ...off, limitsSource: "conflict" });
  render(<App />);
  await click("Settings");
  expect(screen.getByText("Another status line is in use")).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("switch", { name: "Claude" }).disabled).toBe(true);
});

it("switches services and notifications in settings", async () => {
  vi.mocked(api.setPref).mockResolvedValue({ ...prefs, notifications: false });
  show(claude, copilotOff);
  render(<App />);
  await click("Settings");
  const notify = screen.getByRole("switch", { name: "Notify at 20% and 5% left" });
  fireEvent.click(notify);
  await vi.waitFor(() => expect(notify.getAttribute("aria-checked")).toBe("false"));
  fireEvent.click(screen.getByRole("switch", { name: "Claude" }));
  await vi.waitFor(() => expect(api.setLimitsEnabled).toHaveBeenCalledWith(false));
});

it("hides friends when there is no server", async () => {
  render(<App />);
  await screen.findByText("38%");
  expect(screen.queryByRole("button", { name: "Friends" })).toBeNull();
});

it("says what is shared before joining and shows join errors", async () => {
  vi.mocked(api.getGroup).mockResolvedValue({ ...noGroup, available: true });
  vi.mocked(api.joinGroup).mockRejectedValue("No group has this code");
  render(<App />);
  await click("Friends");
  await screen.findByText(/Never prompts or projects/);
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: " Ana " } });
  fireEvent.change(screen.getByLabelText("Invite code"), { target: { value: "ABCD-1234" } });
  await click("Join group");
  expect((await screen.findByRole("alert")).textContent).toBe("No group has this code");
  expect(api.joinGroup).toHaveBeenCalledWith("ABCD-1234", "Ana");
});

it("creates a group without a code", async () => {
  vi.mocked(api.getGroup).mockResolvedValue({ ...noGroup, available: true });
  vi.mocked(api.createGroup).mockResolvedValue(joined);
  render(<App />);
  await click("Friends");
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Ana" } });
  await click("Create a new group");
  await screen.findByText("ABCD-1234-EFGH");
});

it("ranks friends by what is left", async () => {
  vi.mocked(api.getGroup).mockResolvedValue(joined);
  render(<App />);
  await click("Friends");
  const rows = await screen.findAllByRole("listitem");
  expect(rows.map((r) => r.textContent)).toEqual([
    "BobClaude, resets in 2 h 14 min9%",
    "YouClaude, resets in 2 h 14 min60%",
    "CidNo recent data",
  ]);
});

it("asks before removing someone or leaving", async () => {
  vi.mocked(api.getGroup).mockResolvedValue(joined);
  vi.mocked(api.removeMember).mockResolvedValue(joined);
  vi.mocked(api.leaveGroup).mockResolvedValue({ ...noGroup, available: true });
  render(<App />);
  await screen.findByRole("button", { name: "Friends" });
  await click("Settings");
  await click("Remove Bob");
  expect(api.removeMember).not.toHaveBeenCalled();
  await click("Confirm: remove Bob");
  await vi.waitFor(() => expect(api.removeMember).toHaveBeenCalledWith("b"));
  await vi.waitFor(() =>
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Leave group" }).disabled).toBe(
      false,
    ),
  );
  await click("Leave group");
  expect(api.leaveGroup).not.toHaveBeenCalled();
  await click("Confirm: leave group");
  await vi.waitFor(() => expect(api.leaveGroup).toHaveBeenCalled());
});

it("still lets people connect after leaving the first screen", async () => {
  show(off, copilotOff);
  render(<App />);
  await screen.findByText("Nothing connected");
  await click("Connect services");
  await click("Connect GitHub Copilot");
  await vi.waitFor(() => expect(api.setPref).toHaveBeenCalledWith("copilot", true));
  await click("Back");
  expect(await screen.findByRole("button", { name: "Connect services" })).toBeTruthy();
});

it("offers to connect even when no service has data", async () => {
  show({ ...off, usage: null });
  render(<App />);
  expect(await screen.findByRole("button", { name: "Connect services" })).toBeTruthy();
});

it("stops offering once everything is connected", async () => {
  render(<App />);
  await screen.findByText("38%");
  expect(screen.queryByRole("button", { name: "Connect services" })).toBeNull();
});

it("connects Codex, shows the real state and lets the sign-in be reopened", async () => {
  const codex = { ...off, id: "codex", name: "Codex", usage: null };
  vi.mocked(api.connectCodex).mockResolvedValue();
  vi.mocked(api.signInCodex).mockResolvedValue();
  show(codex);
  render(<App />);
  await click("Connect services");
  await click("Connect Codex");
  await vi.waitFor(() => expect(api.connectCodex).toHaveBeenCalledOnce());
  const issues = ["Sign in to Codex to see its limits"];
  const on = { ...codex, limitsSource: "enabled" as const };
  act(() => push({ generatedAt: 2000, providers: [{ ...on, needsSignIn: true, issues }] }));
  expect(screen.queryByText("Connected")).toBeNull();
  expect(screen.getByText("Not now")).toBeTruthy();
  await click("Sign in Codex");
  await vi.waitFor(() => expect(api.signInCodex).toHaveBeenCalledOnce());
  act(() => push({ generatedAt: 3000, providers: [{ ...on, limits: claude.limits }] }));
  expect(screen.getByText("Connected")).toBeTruthy();
  expect(screen.getByText("Done")).toBeTruthy();
});

it("guides the Claude sign-in without offering it, and follows its progress", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  const issues = ["Claude Code is signed out in the terminal"];
  const signedOut = { ...claude, limits: [], needsSignIn: true, issues };
  show(signedOut);
  render(<App />);
  await screen.findByText("Sign in to Claude");
  fireEvent.click(screen.getByText("Claude"));
  await click("Copy command");
  expect(writeText).toHaveBeenCalledWith("claude auth login");
  expect(await screen.findByText("Copied")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /sign in/i })).toBeNull();
  const waiting = { ...signedOut, needsSignIn: false, issues: [] };
  act(() => push({ generatedAt: 2000, providers: [waiting] }));
  expect(screen.getByText("Claude Code is signed in")).toBeTruthy();
  act(() => push({ generatedAt: 3000, providers: [claude] }));
  expect(screen.queryByText("Send a message")).toBeNull();
  Reflect.deleteProperty(globalThis.navigator, "clipboard");
});

it("offers the command on the connect screen, and says when copying fails", async () => {
  const signedOut = { ...claude, limits: [], needsSignIn: true, issues: ["Signed out"] };
  show(signedOut);
  render(<App />);
  await click("Connect services");
  await click("Copy the Claude sign-in command");
  expect(await screen.findByText("Copy it by hand")).toBeTruthy();
  expect(screen.getByText("Paste claude auth login in the terminal")).toBeTruthy();
});

it("names each limit on the tile and tells when the reading is old", async () => {
  const limit = (id: string, label: string, usedPercent: number, durationSecs: number) => ({
    id,
    label,
    usedPercent,
    resetsAt: 9000,
    durationSecs,
    exhaustsAt: null,
  });
  const limits = [limit("a", "5-hour session", 1, 18_000), limit("b", "Week", 15, 604_800)];
  show({ ...claude, limits, limitsObservedAt: 100 });
  render(<App />);
  await screen.findByText("≤85%");
  expect(screen.getByText("Week resets in 2 h")).toBeTruthy();
  expect(screen.getByText("5 h: ≤99% left")).toBeTruthy();
  expect(screen.getByText("Updated 15 min ago")).toBeTruthy();
  fireEvent.click(screen.getByText("Claude"));
  expect(screen.getByText(/outside the terminal, is not counted yet/)).toBeTruthy();
});

it("does not mark a fresh reading as old", async () => {
  render(<App />);
  await screen.findByText("38%");
  expect(screen.queryByText(/ago$/)).toBeNull();
});

it("opens at login only when asked, and shows what the system says", async () => {
  vi.mocked(api.setOpenAtLogin).mockResolvedValue(true);
  render(<App />);
  await click("Settings");
  const login = await screen.findByRole("switch", { name: "Open at login" });
  expect(login.getAttribute("aria-checked")).toBe("false");
  expect(api.setOpenAtLogin).not.toHaveBeenCalled();
  fireEvent.click(login);
  await vi.waitFor(() => expect(login.getAttribute("aria-checked")).toBe("true"));
  vi.mocked(api.setOpenAtLogin).mockRejectedValue("move AI Usage first");
  fireEvent.click(login);
  expect((await screen.findByRole("alert")).textContent).toBe("move AI Usage first");
  expect(login.getAttribute("aria-checked")).toBe("true");
});

it("hides the login switch where the system cannot tell", async () => {
  vi.mocked(api.getOpenAtLogin).mockRejectedValue("unsupported");
  render(<App />);
  await click("Settings");
  expect(screen.queryByRole("switch", { name: "Open at login" })).toBeNull();
});
