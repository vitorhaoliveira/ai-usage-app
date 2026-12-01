import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { GroupView } from "./generated/GroupView";
import type { Prefs } from "./generated/Prefs";
import type { Snapshot } from "./generated/Snapshot";

export const getSnapshot = () => invoke<Snapshot | null>("get_snapshot");

export const setLimitsEnabled = (enabled: boolean) =>
  invoke<void>("set_limits_enabled", { enabled });

export const onShown = (handler: () => void) => listen("shown", handler);

export const connectCodex = () => invoke<void>("connect_codex");

export const signInCodex = () => invoke<void>("sign_in_codex");

export const getOpenAtLogin = () => invoke<boolean>("get_open_at_login");

export const setOpenAtLogin = (enabled: boolean) =>
  invoke<boolean>("set_open_at_login", { enabled });

export const getPrefs = () => invoke<Prefs>("get_prefs");

export const setPref = (key: keyof Prefs, value: boolean) =>
  invoke<Prefs>("set_pref", { key, value });

export const resizePanel = (height: number) => invoke<void>("resize_panel", { height });

export const onSnapshot = (handler: (s: Snapshot) => void) =>
  listen<Snapshot>("snapshot", (event) => handler(event.payload));

export const getGroup = () => invoke<GroupView>("get_group");

export const createGroup = (nickname: string) => invoke<GroupView>("create_group", { nickname });

export const joinGroup = (code: string, nickname: string) =>
  invoke<GroupView>("join_group", { code, nickname });

export const leaveGroup = () => invoke<GroupView>("leave_group");

export const removeMember = (id: string) => invoke<GroupView>("remove_member", { id });

export const onGroup = (handler: (g: GroupView) => void) =>
  listen<GroupView>("group", (event) => handler(event.payload));
