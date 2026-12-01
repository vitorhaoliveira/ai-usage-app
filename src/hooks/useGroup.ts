import { useEffect, useState } from "react";
import { getGroup, onGroup } from "../api/client";
import type { GroupView } from "../api/generated/GroupView";

export function useGroup() {
  const [group, setGroup] = useState<GroupView | null>(null);
  useEffect(() => {
    let active = true;
    const accept = (g: GroupView) => active && setGroup(g);
    const subscription = onGroup(accept);
    subscription
      .then(getGroup)
      .then(accept)
      .catch(() => {});
    return () => {
      active = false;
      subscription.then((off) => off()).catch(() => {});
    };
  }, []);
  return [group, setGroup] as const;
}
