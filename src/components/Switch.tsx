interface Props {
  label: string;
  note?: string | undefined;
  on: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
}

export function Switch({ label, note, on, disabled, onChange }: Props) {
  return (
    <div className="row">
      <span className="row-text">
        {label}
        {note && <small>{note}</small>}
      </span>
      <button
        type="button"
        role="switch"
        aria-checked={on}
        aria-label={label}
        className="switch"
        disabled={disabled}
        onClick={() => onChange(!on)}
      >
        <span className="switch-track" />
        <span className="switch-knob" />
      </button>
    </div>
  );
}
