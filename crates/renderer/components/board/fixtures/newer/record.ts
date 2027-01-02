// What the desktop app at d1b1d8652 draws, which is newer than 0.74.0. Record it with `--original <clone>`.
import type { Session, SessionUsage } from '../../../../../../src/shared/types';
import { draw } from '../record/draw';
import type { Scenario } from '../record/draw';
import { AGENTS, NOW, base, reasons, running, session, task, taskMenus, taskMenusOfBoards } from '../record/scenarios';

/** The card of a task whose shell is slow to run the agent's command, which 0.74.0 does not know. */
const card = (changes: object, more: object = {}, agent = 'claude'): Scenario => {
  const shown = task({ agent });
  const sessions = [session(changes as Partial<Session>)];
  return base({
    component: 'TaskCard', props: { task: shown }, board: { tasks: [shown] }, config: { agentList: AGENTS, config: {} },
    session: running('thinking', reasons.turn, { sessions, ...more }),
  });
};
const noUsage = { sessionUsage: {} as Record<string, SessionUsage> };

const slowStarts = [
  card({ startSlow: true }), card({ startSlow: false }), card({ startSlow: true, resuming: true }), card({ startSlow: true }, noUsage), card({ startSlow: true, resuming: true }, noUsage),
  // An agent that reports no usage says that it starts as long as it does, and not that it has none.
  card({ startSlow: true }, noUsage, 'aider'), card({ startSlow: false }, noUsage, 'aider'),
  card({ startSlow: true, status: 'suspended' }), card({ startSlow: true, status: 'exited', exitCode: 1 }), card({ startSlow: true, status: 'queued' }),
];

const drawing = (scenarios: Scenario[]) => ({ call: draw, inputs: scenarios.map((scenario) => [scenario]), now: new Date(NOW).toISOString() });

export default {
  'draw-slow-starts': drawing(slowStarts),
  'draw-task-menus': drawing(taskMenus),
  'draw-task-menus-of-boards': drawing(taskMenusOfBoards),
};
