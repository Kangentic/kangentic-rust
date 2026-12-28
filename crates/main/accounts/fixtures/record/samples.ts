import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import type { RateLimitWindow } from '../../../../../src/shared/types';

export const NOW_SECONDS = 1_800_000_000;
export const WEEK_SECONDS = 604_800;
export const SESSION_SECONDS = 18_000;

/** A weekly window at `used` percent that resets `resetsIn` seconds from now. */
export function weekly(used: number, resetsIn: number, more: Partial<RateLimitWindow> = {}): RateLimitWindow {
  return { id: 'seven-day', label: '7d weekly', iconKind: 'period', usedPercentage: used, resetsAt: NOW_SECONDS + resetsIn, windowDurationSeconds: WEEK_SECONDS, ...more };
}

export function session(used: number, resetsIn: number, more: Partial<RateLimitWindow> = {}): RateLimitWindow {
  return { id: 'five-hour', label: '5h session', iconKind: 'session', usedPercentage: used, resetsAt: NOW_SECONDS + resetsIn, windowDurationSeconds: SESSION_SECONDS, ...more };
}

/** A full window that does not say when it resets. */
export const undated = (used: number): RateLimitWindow => ({ id: 'credits', label: 'Credits', iconKind: 'period', usedPercentage: used, resetsAt: 0 });

export function account(id: string, more: Partial<AgentAccount> = {}): AgentAccount {
  return {
    id,
    agent: 'claude',
    kind: 'folder',
    folderPath: `/accounts/${id}`,
    keyFilePath: null,
    keyNames: [],
    email: `${id}@example.com`,
    orgId: null,
    plan: null,
    status: 'ok',
    position: 1,
    historyPrivate: false,
    lastUsage: null,
    lastUsageAt: null,
    absentWindowIds: [],
    refusedAt: null,
    refusalText: null,
    createdAt: '2026-01-01T00:00:00.000Z',
    ...more,
  };
}
