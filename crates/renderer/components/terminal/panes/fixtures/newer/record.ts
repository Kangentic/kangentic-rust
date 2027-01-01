// What the desktop app at d1b1d8652 draws, which is newer than 0.74.0. Record it with `--original <clone>`.
import type { MonitorSessionRow } from '../../../../../../../src/shared/types';
import { session } from '../../../../board/fixtures/record/scenarios';
import { draw } from '../record/draw';
import type { Scenario } from '../record/draw';
import { row } from '../record/monitor';
import { NOW, agentTask, bar, base, usage } from '../record/scenarios';

/** The bar under the terminal of a shell that is slow to run the agent's command, which 0.74.0 does not know. */
const slowBar = (changes: object, hasUsage: boolean, agent = 'claude'): Scenario => bar({
  board: agentTask(agent),
  session: { sessions: [session(changes as never)], sessionUsage: hasUsage ? { 'session-1': usage() } : {} } as never,
});
const slowCard = (changes: object, dense: boolean): Scenario => base({
  component: 'MonitorCard', props: { row: row(changes as Partial<MonitorSessionRow>), labelColors: {}, dense },
});
const both = <T>(make: (flag: boolean) => T): T[] => [false, true].map(make);

const slowStarts = [
  ...both((hasUsage) => slowBar({ startSlow: true }, hasUsage)), ...both((hasUsage) => slowBar({ startSlow: true, resuming: true }, hasUsage)),
  slowBar({ startSlow: false }, true), slowBar({ startSlow: true, status: 'exited', exitCode: 0 }, true), slowBar({ startSlow: true, status: 'suspended' }, true),
  // An agent that reports no usage says that it starts as long as it does, and not that it has none.
  ...[true, false].map((startSlow) => slowBar({ startSlow }, false, 'aider')),
  ...[{ startSlow: true }, { startSlow: true, modelReported: false }, { startSlow: false }, { startSlow: true, status: 'suspended' }, { startSlow: true, status: 'exited', activity: null }]
    .flatMap((changes) => both((dense) => slowCard(changes, dense))),
];

export default {
  'draw-slow-starts': { call: draw, inputs: slowStarts.map((scenario) => [scenario]), now: new Date(NOW).toISOString() },
};
