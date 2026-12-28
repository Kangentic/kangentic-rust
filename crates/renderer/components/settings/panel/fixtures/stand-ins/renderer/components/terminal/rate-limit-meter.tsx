// What the terminals' crate has. `examples/pages/accounts.rs` draws the same.
import { Calendar, Clock } from 'lucide-react';
import type { RateLimitWindow } from '../../../../../../../../../../src/shared/types';

export const RATE_LIMIT_ICON = { session: Clock, period: Calendar };

export const formatResetTime = (epochSeconds: number): string => (epochSeconds > 0 ? `Resets at ${epochSeconds}` : '');

export const formatResetMoment = (epochSeconds: number, nowMs: number): string => {
  const minutes = Math.floor((epochSeconds * 1000 - nowMs) / 60_000);
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
};

export function RateLimitTrack({ limitWindow, className }: { limitWindow: RateLimitWindow | null; now: number; className?: string }) {
  return <span className={`relative h-1.5 bg-surface-hover rounded-full ${className}`} data-meter-track="">{limitWindow?.id}</span>;
}
