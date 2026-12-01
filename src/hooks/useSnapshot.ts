import { useEffect, useState } from "react";
import { getSnapshot, onSnapshot } from "../api/client";
import type { Snapshot } from "../api/generated/Snapshot";

export function useSnapshot() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const accept = (next: Snapshot | null) => {
      if (!active || !next) return;
      // The initial read may arrive after a newer event.
      setSnapshot((old) => (old && old.generatedAt > next.generatedAt ? old : next));
    };
    const subscription = onSnapshot(accept);
    subscription
      .then(getSnapshot)
      .then(accept)
      .catch((e) => active && setError(String(e)));
    return () => {
      active = false;
      subscription.then((off) => off()).catch(() => {});
    };
  }, []);

  return { snapshot, error };
}
