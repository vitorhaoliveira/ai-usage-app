import { useEffect, useState } from "react";
import { copyText } from "../lib/clipboard";

interface Props {
  text: string;
  label: string;
  className: string;
  ariaLabel?: string;
}

export function CopyButton({ text, label, className, ariaLabel }: Props) {
  const [result, setResult] = useState<"copied" | "failed" | null>(null);
  useEffect(() => {
    if (!result) return;
    const timer = setTimeout(() => setResult(null), 2000);
    return () => clearTimeout(timer);
  }, [result]);
  return (
    <button
      type="button"
      className={className}
      aria-label={result ? undefined : ariaLabel}
      onClick={() => void copyText(text).then((ok) => setResult(ok ? "copied" : "failed"))}
    >
      {result === "copied" ? "Copied" : result === "failed" ? "Copy it by hand" : label}
    </button>
  );
}
