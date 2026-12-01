export function Tabs({
  active,
  showFriends,
  onSelect,
  onSettings,
}: {
  active: "usage" | "friends";
  showFriends: boolean;
  onSelect: (tab: "usage" | "friends") => void;
  onSettings: () => void;
}) {
  return (
    <nav className="bar">
      {showFriends ? (
        <div className="tabs" data-active={active}>
          <span className="tabs-thumb" />
          {(["usage", "friends"] as const).map((tab) => (
            <button
              key={tab}
              type="button"
              aria-current={active === tab ? "page" : undefined}
              onClick={() => onSelect(tab)}
            >
              {tab === "usage" ? "Usage" : "Friends"}
            </button>
          ))}
        </div>
      ) : (
        <span className="bar-title">AI Usage</span>
      )}
      <button type="button" className="round" aria-label="Settings" onClick={onSettings}>
        <svg aria-hidden="true" width="18" height="18" viewBox="0 0 18 18" className="icon">
          <path d="M2 5h7M13 5h3M2 13h3M9 13h7" />
          <circle cx="11" cy="5" r="2" />
          <circle cx="7" cy="13" r="2" />
        </svg>
      </button>
    </nav>
  );
}

export function BackBar({ title, onBack }: { title: string; onBack: () => void }) {
  return (
    <nav className="bar">
      <button type="button" className="round" aria-label="Back" onClick={onBack}>
        <svg aria-hidden="true" width="18" height="18" viewBox="0 0 18 18" className="icon">
          <path d="M11 3 5 9l6 6" />
        </svg>
      </button>
      <h1 className="bar-center">{title}</h1>
      <span className="round-space" />
    </nav>
  );
}

export function Heading({ headline, detail }: { headline: string; detail?: string }) {
  return (
    <div className="heading">
      <h1>{headline}</h1>
      {detail && <p>{detail}</p>}
    </div>
  );
}
