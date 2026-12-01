import type { ProviderSnapshot } from "../api/generated/ProviderSnapshot";
import { Heading } from "../components/Chrome";
import { CLAUDE_LOGIN } from "../components/ClaudeSteps";
import { CopyButton } from "../components/CopyButton";
import { useAction } from "../hooks/useAction";
import { SERVICES, type Service } from "../lib/services";
import { type Connection, connectionOf } from "../lib/usage";

interface Props {
  providers: ProviderSnapshot[];
  onDone: () => Promise<unknown>;
}

export function Welcome({ providers, onDone }: Props) {
  const { busy, error, run } = useAction();
  return (
    <div className="screen">
      <Heading headline="What do you use?" detail="Connect only what you want to see" />
      <div className="group">
        {providers.map((p) => {
          const service = SERVICES[p.id];
          if (!service) return null;
          return <Row key={p.id} provider={p} service={service} busy={busy} run={run} />;
        })}
      </div>
      <p className="note">Copilot and Cursor use unofficial sources that may stop working.</p>
      <button type="button" className="pill" disabled={busy} onClick={() => void run(onDone)}>
        {providers.some((p) => connectionOf(p) === "connected") ? "Done" : "Not now"}
      </button>
      {error && (
        <p className="note" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

const LABEL: Record<Connection, string> = {
  off: "Connect",
  blocked: "Connect",
  waiting: "Waiting",
  signIn: "Sign in",
  failing: "Turn off",
  connected: "Connected",
};

interface RowProps {
  provider: ProviderSnapshot;
  service: Service;
  busy: boolean;
  run: (action: () => Promise<unknown>) => Promise<void>;
}

function Row({ provider: p, service, busy, run }: RowProps) {
  const state = connectionOf(p);
  const copies = p.id === "claude" && state === "signIn";
  const signIn = state === "signIn" ? service.signIn : undefined;
  // Without a sign-in the app can open, the row says what to do and offers to turn it off.
  const label = state === "signIn" && !signIn ? "Turn off" : LABEL[state];
  const text = {
    off: service.explain,
    blocked: "Another status line is in use",
    waiting: service.waiting,
    signIn: copies
      ? `Paste ${CLAUDE_LOGIN} in the terminal`
      : signIn
        ? "Finish the sign-in in your browser"
        : p.issues[0],
    failing: p.issues[0],
    connected: service.explain,
  }[state];
  const action = signIn ?? (() => service.set(state === "off"));
  return (
    <div className="row">
      <span className="row-text">
        {p.name}
        <small>{text}</small>
      </span>
      {copies ? (
        <CopyButton
          className="chip primary"
          text={CLAUDE_LOGIN}
          label="Copy"
          ariaLabel="Copy the Claude sign-in command"
        />
      ) : (
        <button
          type="button"
          className={state === "off" || signIn ? "chip primary" : "chip"}
          aria-label={`${label} ${p.name}`}
          disabled={busy || state === "blocked"}
          onClick={() => void run(action)}
        >
          {label}
        </button>
      )}
    </div>
  );
}
