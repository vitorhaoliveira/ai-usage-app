import { type FormEvent, useState } from "react";
import { createGroup, joinGroup } from "../api/client";
import type { GroupView } from "../api/generated/GroupView";
import type { RankedMember } from "../api/generated/RankedMember";
import { Heading } from "../components/Chrome";
import { CopyButton } from "../components/CopyButton";
import { Ring } from "../components/Ring";
import { useAction } from "../hooks/useAction";
import { formatDuration } from "../lib/format";
import { leftPercent, serviceName, summarizeGroup, toneOf } from "../lib/usage";

interface Props {
  group: GroupView;
  now: number;
  onChange: (g: GroupView) => void;
}

export function Friends({ group, now, onChange }: Props) {
  return group.joined ? (
    <Board group={group} now={now} />
  ) : (
    <Join group={group} onChange={onChange} />
  );
}

const formatCode = (code: string) => code.replace(/(.{4})(?=.)/g, "$1-");

function Board({ group, now }: { group: GroupView; now: number }) {
  return (
    <div className="screen">
      <Heading {...summarizeGroup(group, now)} />
      {group.members.length > 0 && (
        <ol className="group">
          {group.members.map((m) => {
            const left = m.peak === null ? null : leftPercent(m.peak);
            const tone =
              m.peak === null ? "normal" : toneOf({ usedPercent: m.peak, exhaustsAt: null });
            return (
              <li className="row" key={m.id}>
                <Ring size={34} stroke={5} arcs={[{ left, tone }]} />
                <span className="row-text">
                  {m.isMe ? "You" : m.nickname}
                  <small>{status(m, now)}</small>
                </span>
                {left !== null && <strong>{left === 0 ? "Empty" : `${left}%`}</strong>}
              </li>
            );
          })}
        </ol>
      )}
      {group.code && <CopyCode key={group.code} code={group.code} />}
      {group.issue && (
        <p className="note" role="alert">
          {group.issue}
        </p>
      )}
    </div>
  );
}

function CopyCode({ code }: { code: string }) {
  const text = formatCode(code);
  return (
    <>
      <CopyButton className="pill" text={text} label="Copy invite code" />
      <p className="note center">
        <code>{text}</code>
      </p>
    </>
  );
}

function status(m: RankedMember, now: number): string {
  if (m.resetsAt === null) return "No recent data";
  return `${serviceName(m.service)}, resets in ${formatDuration(m.resetsAt - now)}`;
}

function Join({ group, onChange }: { group: GroupView; onChange: (g: GroupView) => void }) {
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const { busy, error, run } = useAction();
  const nickname = name.trim();
  const issue = error ?? group.issue;

  function submit(e: FormEvent) {
    e.preventDefault();
    void run(async () => onChange(await joinGroup(code.trim(), nickname)));
  }

  return (
    <form className="screen" onSubmit={submit}>
      <Heading headline="See who still has room" />
      <div className="group">
        <label className="row">
          Name
          <input
            value={name}
            maxLength={24}
            placeholder="Your name"
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label className="row">
          Invite code
          <input
            value={code}
            maxLength={40}
            placeholder="If you have one"
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => setCode(e.target.value)}
          />
        </label>
      </div>
      <p className="note">
        Friends see your name, your services, what is left and when it resets. Never prompts or
        projects.
      </p>
      <button
        type="submit"
        className="pill primary"
        disabled={busy || nickname === "" || code.trim() === ""}
      >
        Join group
      </button>
      <button
        type="button"
        className="plain"
        disabled={busy || nickname === ""}
        onClick={() => void run(async () => onChange(await createGroup(nickname)))}
      >
        Create a new group
      </button>
      {issue && (
        <p className="note" role="alert">
          {issue}
        </p>
      )}
    </form>
  );
}
