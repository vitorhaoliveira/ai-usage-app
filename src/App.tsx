import { useEffect, useRef, useState } from "react";
import { getPrefs, onShown, resizePanel, setPref } from "./api/client";
import type { Prefs } from "./api/generated/Prefs";
import { BackBar, Tabs } from "./components/Chrome";
import { useGroup } from "./hooks/useGroup";
import { useSnapshot } from "./hooks/useSnapshot";
import { Detail } from "./screens/Detail";
import { Friends } from "./screens/Friends";
import { Settings } from "./screens/Settings";
import { Usage } from "./screens/Usage";
import { Welcome } from "./screens/Welcome";

type Screen =
  | { name: "usage" }
  | { name: "friends" }
  | { name: "settings" }
  | { name: "connect" }
  | { name: "detail"; id: string };

export function App() {
  const { snapshot, error } = useSnapshot();
  const [group, setGroup] = useGroup();
  const [prefs, setPrefs] = useState<Prefs | null>(null);
  const [prefsError, setPrefsError] = useState<string | null>(null);
  const [screen, setScreen] = useState<Screen>({ name: "usage" });
  const [opening, setOpening] = useState(0);
  const panel = useRef<HTMLElement>(null);

  useEffect(() => {
    getPrefs()
      .then(setPrefs)
      .catch((e) => setPrefsError(String(e)));
    const shown = onShown(() => setOpening((n) => n + 1));
    return () => {
      shown.then((off) => off()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    if (!panel.current) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) void resizePanel(Math.ceil((entry.target as HTMLElement).offsetHeight));
    });
    observer.observe(panel.current);
    return () => observer.disconnect();
  }, []);

  function body() {
    const failure = error ?? prefsError;
    if (failure) {
      return (
        <p className="note" role="alert">
          Could not load usage: {failure}
        </p>
      );
    }
    if (!snapshot || !prefs) return <p className="note">Reading your usage</p>;
    const home = () => setScreen({ name: "usage" });
    const now = snapshot.generatedAt;

    if (!prefs.onboarded) {
      const done = async () => setPrefs(await setPref("onboarded", true));
      return <Welcome providers={snapshot.providers} onDone={done} />;
    }
    if (screen.name === "connect") {
      return (
        <>
          <BackBar title="Connect" onBack={home} />
          <Welcome providers={snapshot.providers} onDone={async () => home()} />
        </>
      );
    }
    if (screen.name === "settings") {
      return (
        <>
          <BackBar title="Settings" onBack={home} />
          <Settings
            providers={snapshot.providers}
            prefs={prefs}
            group={group}
            onPrefs={setPrefs}
            onGroup={setGroup}
          />
        </>
      );
    }
    const provider =
      screen.name === "detail" ? snapshot.providers.find((p) => p.id === screen.id) : undefined;
    if (provider) {
      return (
        <>
          <BackBar title={provider.name} onBack={home} />
          <Detail provider={provider} now={now} />
        </>
      );
    }
    const friends = screen.name === "friends" && group?.available ? group : null;
    return (
      <>
        <Tabs
          active={friends ? "friends" : "usage"}
          showFriends={group?.available ?? false}
          onSelect={(tab) => setScreen(tab === "usage" ? { name: "usage" } : { name: "friends" })}
          onSettings={() => setScreen({ name: "settings" })}
        />
        {friends ? (
          <Friends group={friends} now={now} onChange={setGroup} />
        ) : (
          <Usage
            key={`usage-${opening}`}
            snapshot={snapshot}
            onConnect={() => setScreen({ name: "connect" })}
            onOpen={(id) => setScreen({ name: "detail", id })}
          />
        )}
      </>
    );
  }

  return <main ref={panel}>{body()}</main>;
}
