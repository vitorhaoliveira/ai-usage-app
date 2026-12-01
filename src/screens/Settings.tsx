import { useEffect, useState } from "react";
import { getOpenAtLogin, leaveGroup, removeMember, setOpenAtLogin, setPref } from "../api/client";
import type { GroupView } from "../api/generated/GroupView";
import type { Prefs } from "../api/generated/Prefs";
import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import { Switch } from "../components/Switch";
import { useAction } from "../hooks/useAction";
import { SERVICES } from "../lib/services";

interface Props {
  providers: ProviderSnapshot[];
  prefs: Prefs;
  group: GroupView | null;
  onPrefs: (p: Prefs) => void;
  onGroup: (g: GroupView) => void;
}

export function Settings({ providers, prefs, group, onPrefs, onGroup }: Props) {
  const { busy, error, run } = useAction();
  const [atLogin, setAtLogin] = useState<boolean | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const others = group?.isOwner ? group.members.filter((m) => !m.isMe) : [];

  useEffect(() => {
    // Where the system cannot tell, the switch stays hidden.
    getOpenAtLogin()
      .then(setAtLogin)
      .catch(() => {});
  }, []);

  function confirm(key: string, action: () => Promise<unknown>) {
    if (confirming !== key) return setConfirming(key);
    setConfirming(null);
    void run(action);
  }

  return (
    <div className="screen">
      <div className="group">
        {providers.map((p) => {
          const service = SERVICES[p.id];
          if (!service) return null;
          const on = p.limitsSource === "enabled";
          const conflict = p.limitsSource === "conflict";
          return (
            <Switch
              key={p.id}
              label={p.name}
              note={conflict ? "Another status line is in use" : on ? undefined : service.explain}
              on={on}
              disabled={busy || conflict}
              onChange={(next) => void run(() => service.set(next))}
            />
          );
        })}
        <Switch
          label="Notify at 20% and 5% left"
          on={prefs.notifications}
          disabled={busy}
          onChange={(on) => void run(async () => onPrefs(await setPref("notifications", on)))}
        />
      </div>
      {atLogin !== null && (
        <div className="group">
          <Switch
            label="Open at login"
            on={atLogin}
            disabled={busy}
            onChange={(on) => void run(async () => setAtLogin(await setOpenAtLogin(on)))}
          />
        </div>
      )}
      {others.length > 0 && (
        <div className="group">
          {others.map((m) => (
            <div className="row" key={m.id}>
              <span className="row-text">{m.nickname}</span>
              <button
                type="button"
                className="plain danger"
                disabled={busy}
                onClick={() => confirm(m.id, async () => onGroup(await removeMember(m.id)))}
              >
                {confirming === m.id ? `Confirm: remove ${m.nickname}` : `Remove ${m.nickname}`}
              </button>
            </div>
          ))}
        </div>
      )}
      {group?.joined && (
        <button
          type="button"
          className="pill danger"
          disabled={busy}
          onClick={() => confirm("leave", async () => onGroup(await leaveGroup()))}
        >
          {confirming === "leave" ? "Confirm: leave group" : "Leave group"}
        </button>
      )}
      {error && (
        <p className="note" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
