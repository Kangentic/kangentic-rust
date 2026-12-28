/** The parts of the list of completed tasks that say how old a task is, and which tools it used. */
import { createElement } from 'react';
import { drawn } from '../../../../../../../scripts/port-record-page';
import { pieces } from '../../../forms/fixtures/record/pieces';
import { StaleTaskWarning } from '../../../../../../../src/renderer/components/dialogs/completed-tasks/StaleTaskWarning';
import { buildToolsTooltip } from '../../../../../../../src/renderer/components/dialogs/completed-tasks/tooltip';
import type { PerToolStat, SessionSummary } from '../../../../../../../src/shared/types';

const tool = (toolName: string, callCount: number, interruptedCount = 0): PerToolStat => ({ toolName, callCount, totalDurationMs: 0, interruptedCount });
const summary = (toolCallCount: number, ...toolBreakdown: PerToolStat[]): SessionSummary => ({
  sessionId: 'session-1', totalCostUsd: 0, designAgentCostUsd: 0, totalInputTokens: 0, totalOutputTokens: 0, modelDisplayName: '', durationMs: 0, toolCallCount, compactionCount: 0, linesAdded: 0,
  linesRemoved: 0, filesChanged: 0, taskCreatedAt: '2026-04-01T09:00:00Z', startedAt: '2026-04-01T10:00:00Z', exitedAt: null, exitCode: null, toolBreakdown,
});

export default {
  // The cases of `tests/unit/build-tools-tooltip.test.ts`, and one call.
  'tools-tooltip': {
    call: buildToolsTooltip,
    inputs: [
      summary(7), summary(3), summary(1), summary(0, tool('Read', 2), tool('Bash', 5, 1), tool('Edit', 3)), summary(0, tool('Write', 1), tool('Bash', 1, 3)),
      summary(0, ...[10, 9, 8, 7, 6, 5, 4].map((calls, index) => tool(`Tool${index + 1}`, calls))), summary(0, tool('Bash', 3), tool('Read', 2), tool('Edit', 2), tool('Write', 1), tool('Glob', 1)),
      summary(0, tool('Bash', 12, 2)), summary(0, tool('Read', 1), tool('Bash', 5)), summary(1234567), summary(0, tool('Bash', 1234, 1000), tool('Read', 1000)),
    ].map((given): [SessionSummary] => [given]),
  },
  // Each side of a day and of a week, and a time that cannot be read.
  'stale-task-warning': {
    call: (archivedAt: string) => pieces(drawn(createElement(StaleTaskWarning, { archivedAt }))),
    inputs: ['2026-11-02T09:09:00.000Z', '2026-11-01T09:10:00.001Z', '2026-11-01T09:10:00.000Z', '2026-10-26T09:10:00.001Z', '2026-10-26T09:10:00.000Z', '2020-01-01T00:00:00.000Z', '2026-11-03T09:10:00.000Z', 'never'].map((time): [string] => [time]),
    now: '2026-11-02T09:10:00.000Z',
  },
};
