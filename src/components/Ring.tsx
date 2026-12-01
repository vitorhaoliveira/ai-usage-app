import type { Tone } from "../lib/usage";

interface Arc {
  /** Percentage left, or null when unknown. */
  left: number | null;
  tone: Tone;
}

interface Props {
  size: number;
  stroke: number;
  /** Outermost first. */
  arcs: Arc[];
  label?: string;
}

/** Concentric rings that fill up when they appear. Decorative unless labelled. */
export function Ring({ size, stroke, arcs, label }: Props) {
  const c = size / 2;
  return (
    <svg
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className="ring"
      width={size}
      height={size}
      fill="none"
      strokeWidth={stroke}
    >
      {arcs.map(({ left, tone }, i) => {
        const r = c - stroke / 2 - i * (stroke + 4);
        const length = 2 * Math.PI * r;
        return (
          <g key={i}>
            <circle className={left === null ? "ring-unknown" : "ring-track"} cx={c} cy={c} r={r} />
            {left !== null && left > 0 && (
              <circle
                className="ring-fill"
                data-tone={tone}
                cx={c}
                cy={c}
                r={r}
                transform={`rotate(-90 ${c} ${c})`}
                strokeDasharray={length}
                style={{
                  strokeDashoffset: length * (1 - left / 100),
                  ["--ring-length" as string]: length,
                }}
              />
            )}
          </g>
        );
      })}
    </svg>
  );
}
