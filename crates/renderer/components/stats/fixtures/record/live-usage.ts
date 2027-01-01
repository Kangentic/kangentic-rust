/** What the sessions that run now have used. */
import { createElement } from 'react';
import { drawn } from '../../../../../../scripts/port-record-page';
import { useLiveUsageAggregate } from '../../../../../../src/renderer/hooks/useLiveUsageAggregate';
import { useSessionStore } from '../../../../../../src/renderer/stores/session-store';

const usage = (cost: number, input: number, output: number) => ({
  contextWindow: { usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: input, totalOutputTokens: output, contextWindowSize: 0 },
  cost: { totalCostUsd: cost, totalDurationMs: 0 }, model: { id: 'm', displayName: 'M' },
});
const live = (sessionUsage: object, sessionIds: string[]) => {
  useSessionStore.setState({ sessionUsage } as never);
  let aggregate: ReturnType<typeof useLiveUsageAggregate> | undefined;
  const Reader = () => {
    aggregate = useLiveUsageAggregate(new Set(sessionIds));
    return null;
  };
  drawn(createElement(Reader));
  return aggregate;
};

export const liveUsage = {
  'live-usage': { call: live, inputs: [[{}, ['s1']], [{ s1: usage(0.1, 10, 1), s2: usage(0.2, 20, 2), s3: usage(5, 500, 50) }, ['s1', 's2', 'gone']], [{ s1: usage(0.1, 10, 1) }, []]] },
};
