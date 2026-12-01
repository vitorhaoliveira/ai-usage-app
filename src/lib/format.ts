const compact = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });
const usd = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });

export const formatTokens = (n: number) => compact.format(n);
export const formatUsd = (n: number) => usd.format(n);

export function formatDuration(seconds: number): string {
  const minutes = Math.max(1, Math.ceil(seconds / 60));
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ${minutes % 60} min`;
  return `${Math.floor(hours / 24)} d ${hours % 24} h`;
}

/** Nearest single unit, short enough for a tile. */
export function formatRough(seconds: number): string {
  const minutes = Math.max(1, Math.round(seconds / 60));
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.round(minutes / 60);
  return hours < 48 ? `${hours} h` : `${Math.round(hours / 24)} d`;
}

/** "at 4:05 PM" today, "Thu 4:05 PM" within a week, "Dec 24" beyond. */
export function formatMoment(at: number, now: number): string {
  const date = new Date(at * 1000);
  const time = date.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
  if (date.toDateString() === new Date(now * 1000).toDateString()) return `at ${time}`;
  if (at - now < 6 * 86_400) {
    return `${date.toLocaleDateString("en-US", { weekday: "short" })} ${time}`;
  }
  return date.toLocaleDateString("en-US", { month: "short", day: "numeric" });
}
