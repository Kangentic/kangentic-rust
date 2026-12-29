/**
 * A run's cost and a span of time as the completed task view writes them.
 * A copy of the app's own functions.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

const SECOND_MS = 1000;

/** "9d 9h", "1h 59m", "37m 37s", "5s": the two largest units, a zero second one dropped ("16d", "20m"). */
export function formatSpan(milliseconds: number): string {
  const totalSeconds = Math.max(0, Math.round(milliseconds / SECOND_MS));
  const days = Math.floor(totalSeconds / 86_400);
  const hours = Math.floor((totalSeconds % 86_400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const pair = (first: string, second: number, unit: string) => (second > 0 ? `${first} ${second}${unit}` : first);
  if (days > 0) return pair(`${days}d`, hours, 'h');
  if (hours > 0) return pair(`${hours}h`, minutes, 'm');
  if (minutes > 0) return pair(`${minutes}m`, seconds, 's');
  return `${seconds}s`;
}

export function formatCost(usd: number): string {
  if (!Number.isFinite(usd) || usd <= 0) return '$0.00';
  if (usd < 0.01) return '<$0.01';
  return `$${usd.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}
