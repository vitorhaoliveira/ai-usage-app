import { connectCodex, setLimitsEnabled, setPref, signInCodex } from "../api/client";

export interface Service {
  /** Said before connecting, so people know what it does. */
  explain: string;
  waiting: string;
  set: (on: boolean) => Promise<unknown>;
  /** Present when the app can open the service's own sign-in. */
  signIn?: () => Promise<unknown>;
}

/** Services that need a decision. */
export const SERVICES: Record<string, Service> = {
  claude: {
    explain: "Adds a status line to settings.json, after a backup",
    waiting: "Now send a message with Claude Code in the terminal",
    set: setLimitsEnabled,
  },
  codex: {
    explain: "Asks the Codex installed here, which signs in by itself",
    waiting: "Asking Codex",
    set: (on) => (on ? connectCodex() : setPref("codex", false)),
    signIn: signInCodex,
  },
  copilot: {
    explain: "Asks GitHub through your GitHub CLI",
    waiting: "Asking GitHub",
    set: (on) => setPref("copilot", on),
  },
  cursor: {
    explain: "Sends Cursor's local session to cursor.com",
    waiting: "Asking Cursor",
    set: (on) => setPref("cursor", on),
  },
};
