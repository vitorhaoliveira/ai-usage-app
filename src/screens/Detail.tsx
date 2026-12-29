import { useState } from "react";
import type { LimitWindow } from "../api/generated/LimitWindow";
import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import type { UsageTotals } from "../api/generated/UsageTotals";
import { ClaudeSteps } from "../components/ClaudeSteps";
import { Ring } from "../components/Ring";
import { useAction } from "../hooks/useAction";
import { formatDuration, formatMoment, formatTokens, formatUsd } from "../lib/format";
import { SERVICES } from "../lib/services";
import { leftPercent, leftText, staleFor, tightest, toneOf } from "../lib/usage";

const CONFLICT =
  "Your settings.json already has a status line or could not be read. Nothing was changed.";

export function Detail({ provider: p, now }: { provider: ProviderSnapshot; now: number }) {
  const { busy, error, run } = useAction();
  const main = tightest(p);
  const stale = staleFor(p, now) !== null;
  const arcs = p.limits
    .slice(0, 3)
    .map((l) => ({ left: leftPercent(l.usedPercent), tone: toneOf(l) }));
  const service = SERVICES[p.id];
  const waiting = p.limitsSource === "enabled" && !main && !p.notes.length && !p.issues.length;
  const steps = p.id === "claude" && (p.needsSignIn || waiting);
  return (
    <div className="screen push">
      {main && (
        <div className="hero" data-stale={stale}>
          <Ring
            size={148}
            stroke={11}
            arcs={arcs}
            label={p.limits
              .map((l) => `${l.label}: ${leftText(l.usedPercent, stale)} left`)
              .join(", ")}
          />
          <strong>{leftText(main.usedPercent, stale)}</strong>
          <small>left</small>
        </div>
      )}
      {p.limits.length > 0 && (
        <div className="group">
          {p.limits.map((l) => (
            <div className="row" key={l.id}>
              <span className="dot" data-tone={toneOf(l)} />
              <span className="row-text">
                {l.label}
                <small>{outlook(l, now)}</small>
              </span>
              <strong>{leftText(l.usedPercent, stale)}</strong>
            </div>
          ))}
        </div>
      )}
      {p.usage && (
        <div className="totals">
          <Total label="Today" totals={p.usage.today} />
          <Total label="7 days" totals={p.usage.week} />
        </div>
      )}
      {p.usage && p.usage.week.unpricedMessages > 0 && (
        <p className="note">
          {p.usage.week.unpricedMessages} responses from models without a known price are not
          valued.
        </p>
      )}
      {[...p.notes, ...(waiting && service && !steps ? [service.waiting] : [])].map((n) => (
        <p className="note" key={n}>
          {n}
        </p>
      ))}
      {p.limitsSource === "conflict" && <p className="note">{CONFLICT}</p>}
      {p.limitsSource === "disabled" && service && (
        <>
          <p className="note">{service.explain}.</p>
          <button
            type="button"
            className="pill primary"
            disabled={busy}
            onClick={() => void run(() => service.set(true))}
          >
            Show limits
          </button>
        </>
      )}
      {[...p.issues.slice(steps && p.needsSignIn ? 1 : 0), ...(error ? [error] : [])].map(
        (issue) => (
          <p className="note" role="alert" key={issue}>
            {issue}
          </p>
        ),
      )}
      {steps && <ClaudeSteps signedIn={!p.needsSignIn} />}
      {p.needsSignIn && service?.signIn && <SignIn name={p.name} signIn={service.signIn} />}
      {main && p.limitsObservedAt !== null && (
        <p className="note">
          Updated {formatDuration(now - p.limitsObservedAt)} ago
          {p.id === "claude" &&
            stale &&
            ". Use of Claude since then, outside the terminal, is not counted yet. Send a message with Claude Code in the terminal to update."}
        </p>
      )}
    </div>
  );
}

function outlook(l: LimitWindow, now: number): string {
  const reset = `resets in ${formatDuration(l.resetsAt - now)}`;
  if (leftPercent(l.usedPercent) === 0) return `Empty, ${reset}`;
  if (l.exhaustsAt !== null) return `Runs out ${formatMoment(l.exhaustsAt, now)}, ${reset}`;
  return `Resets in ${formatDuration(l.resetsAt - now)}`;
}

function Total({ label, totals }: { label: string; totals: UsageTotals }) {
  return (
    <div className="row-text">
      <small>{label}</small>
      <strong>{formatTokens(totals.tokens)} tokens</strong>
      {totals.estimatedUsd !== null && (
        <small>{formatUsd(totals.estimatedUsd)} at API prices</small>
      )}
    </div>
  );
}

function SignIn({ name, signIn }: { name: string; signIn: () => Promise<unknown> }) {
  const { error, run } = useAction();
  const [opened, setOpened] = useState(false);
  return (
    <>
      <button
        type="button"
        className="pill primary"
        onClick={() => {
          setOpened(true);
          void run(signIn);
        }}
      >
        {opened ? "Open the sign-in again" : `Sign in to ${name}`}
      </button>
      {opened && <p className="note center">Finish in your browser</p>}
      {error && (
        <p className="note" role="alert">
          {error}
        </p>
      )}
    </>
  );
}
