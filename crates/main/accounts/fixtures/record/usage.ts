import {
  needsReadBeforeRanking,
  READ_BEFORE_RANKING_TIMEOUT_MS,
  STARTUP_DELAY_MS,
  USAGE_FRESH_MS,
  USAGE_REFRESH_INTERVAL_MS,
  USAGE_STALE_FOR_RANKING_MS,
} from '../../../../../src/main/accounts/account-usage';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { account, NOW_SECONDS, undated, weekly } from './samples';

export const NOW_MS = NOW_SECONDS * 1000;
const iso = (agoSeconds: number): string => new Date(NOW_MS - agoSeconds * 1000).toISOString();
/** An account read `agoSeconds` ago, or never. */
export const read = (id: string, agoSeconds: number | null, more: Partial<AgentAccount> = {}): AgentAccount =>
  account(id, { lastUsageAt: agoSeconds === null ? null : iso(agoSeconds), ...more });

const ranked: AgentAccount[] = [
  read('fresh', 1199), read('edge', 1200), read('old', 1201), read('never', null), read('odd', 0, { lastUsageAt: '' }),
  read('passed', 5, { lastUsage: [weekly(10, 0)] }), read('undated', 5, { lastUsage: [undated(100)] }), read('later', 5, { lastUsage: [weekly(10, 1)] }),
  read('out', null, { status: 'signed-out' }), read('replaced', null, { status: 'replaced' }), read('keyed', null, { kind: 'key-file' }),
];

export default {
  'needs-read-before-ranking': { call: needsReadBeforeRanking, inputs: ranked.map((row): [AgentAccount, number] => [row, NOW_MS]) },
  'account-usage-times': {
    call: () => [USAGE_REFRESH_INTERVAL_MS, USAGE_FRESH_MS, USAGE_STALE_FOR_RANKING_MS, READ_BEFORE_RANKING_TIMEOUT_MS, STARTUP_DELAY_MS],
    inputs: [[]],
  },
};
