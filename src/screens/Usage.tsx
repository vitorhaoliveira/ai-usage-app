import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import type { Snapshot } from "../api/generated/Snapshot";
import { Heading } from "../components/Chrome";
import { Ring } from "../components/Ring";
import { formatRough } from "../lib/format";
import {
  canConnect,
  leftPercent,
  leftText,
  shortLabel,
  staleFor,
  summarize,
  tightest,
  toneOf,
  visible,
} from "../lib/usage";

interface Props {
  snapshot: Snapshot;
  onOpen: (id: string) => void;
  onConnect: () => void;
}

export function Usage({ snapshot, onOpen, onConnect }: Props) {
  const now = snapshot.generatedAt;
  const providers = visible(snapshot.providers);
  return (
    <div className="screen">
      <Heading {...summarize(providers, now)} />
      {providers.length > 0 && (
        <div className="tiles">
          {providers.map((p) => (
            <Tile key={p.id} provider={p} now={now} onOpen={onOpen} />
          ))}
        </div>
      )}
      {canConnect(snapshot.providers) && (
        <button type="button" className="pill" onClick={onConnect}>
          Connect services
        </button>
      )}
    </div>
  );
}

function Tile({
  provider: p,
  now,
  onOpen,
}: {
  provider: ProviderSnapshot;
  now: number;
  onOpen: (id: string) => void;
}) {
  const limit = tightest(p);
  const left = limit ? leftPercent(limit.usedPercent) : null;
  const age = staleFor(p, now);
  return (
    <button type="button" className="tile" onClick={() => onOpen(p.id)}>
      <span className="tile-ring" data-stale={age !== null}>
        <Ring size={64} stroke={6} arcs={[{ left, tone: limit ? toneOf(limit) : "normal" }]} />
        <span>
          {limit ? leftText(limit.usedPercent, age !== null) : p.issues.length > 0 ? "!" : ""}
        </span>
      </span>
      <span className="row-text">
        {p.name}
        {limit ? (
          [limit, ...p.limits.filter((l) => l !== limit)]
            .slice(0, 2)
            .map((l) => (
              <small key={l.id}>
                {l === limit
                  ? `${shortLabel(l)} resets in ${formatRough(l.resetsAt - now)}`
                  : `${shortLabel(l)}: ${leftText(l.usedPercent, age !== null)} left`}
              </small>
            ))
        ) : (
          <small>{note(p)}</small>
        )}
        {age !== null && <small>Updated {formatRough(age)} ago</small>}
      </span>
    </button>
  );
}

function note(p: ProviderSnapshot): string {
  if (p.needsSignIn) return "Sign in needed";
  if (p.issues.length > 0) return "Needs attention";
  if (p.limitsSource === "conflict") return "Limits unavailable";
  if (p.limitsSource === "disabled") return "Limits are off";
  return p.notes.length > 0 ? "No metered limit" : "Waiting for data";
}
