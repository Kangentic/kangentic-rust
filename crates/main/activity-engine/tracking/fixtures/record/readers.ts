// The small readers of session events that hold no timer. The pull request detector is not here: it loads
// every pull request adapter, which the recorder refuses. Its Rust test holds the original's test cases.
import { ConversationSwitchGate } from '../../../../../../src/main/activity-engine/conversation-switch-gate';
import { PlanModeTrail } from '../../../../../../src/main/activity-engine/plan-mode-trail';
import { PushCommandDetector } from '../../../../../../src/main/activity-engine/push-command-detector';
import { parsePushedBranch } from '../../../../../../src/main/git/push-command';
import type { SessionEvent } from '../../../../../../src/shared/types';
import { drive, event, rolled, steps, usage, type Dice, type Step } from './helpers';

const SESSIONS = ['one', 'two'];
const IDS = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'é🙂'];

const switchStep = (dice: Dice): Step => {
  const sessionId = dice.pick(SESSIONS);
  const id = dice.pick(IDS);
  switch (dice.below(12)) {
    case 0: case 1: case 2: case 3: return ['confirm', sessionId, id, dice.pick([undefined, ...IDS])];
    case 4: case 5: case 6: case 7: case 8: case 9:
      return ['admit', sessionId, id, usage({ cost: { totalCostUsd: dice.below(100), totalDurationMs: 0 }, sessionId: id })];
    case 10: return ['adopt', sessionId, id];
    default: return dice.chance(0.2) ? ['removeSession', sessionId] : ['adopt', sessionId, id];
  }
};

const planEvent = (dice: Dice): SessionEvent => {
  const type = dice.pick(['tool_start', 'tool_end', 'tool_end', 'prompt']);
  const tool = dice.pick(['ExitPlanMode', 'ExitPlanMode', 'Bash', undefined]);
  return event(type, { tool, planMode: dice.pick([undefined, undefined, true, false]) });
};

const planStep = (dice: Dice, index: number): Step => {
  const sessionId = dice.pick(SESSIONS);
  switch (dice.below(20)) {
    case 0: return ['reportedPlanMode', sessionId];
    case 1: case 2: return ['hadLeftPlanModeBy', sessionId, index * 10 - dice.below(80)];
    case 3: return dice.chance(0.2) ? ['removeSession', sessionId] : ['reportedPlanMode', sessionId];
    default: return ['note', sessionId, planEvent(dice), index * 10];
  }
};

/** Longer than a hook passes on, so a name at the very end may be cut. */
const PADDING = 'y'.repeat(2000);
const COMMANDS = [
  'gh pr create --fill', 'git push origin feature/login', 'git push -u origin other-branch', 'npm test', '', undefined,
  'git push', `echo ${PADDING} && git push origin cut-off`, `git push origin whole && echo ${PADDING}`, 'git push origin HEAD:été-🙂',
];

const commandStep = (dice: Dice): Step => {
  const sessionId = dice.pick(SESSIONS);
  const toolId = dice.pick(['t1', 't2', '', undefined]);
  const roll = dice.below(20);
  if (roll === 0) return ['removeSession', sessionId];
  if (roll < 3) return ['hasPending', sessionId];
  if (roll === 3) return ['takePending', sessionId];
  if (roll === 4) return ['detect', sessionId, event('interrupted', { toolId })];
  if (roll < 12) return ['detect', sessionId, event('tool_end', { tool: dice.pick(['Bash', 'Bash', 'Bash', 'Read', undefined]), toolId })];
  return ['detect', sessionId, event('tool_start', { tool: dice.pick(['Bash', 'Bash', 'Bash', 'Read']), detail: dice.pick(COMMANDS), toolId })];
};

/** A push that ends a command of so many UTF-16 units. From 2000 on its name may be cut. */
const pushOfLength = (units: number, padding: string): string => {
  const [start, end] = ['echo ', ' && git push origin edge'];
  return start + padding.repeat(units - start.length - end.length) + end;
};
const EDGE_COMMANDS = [pushOfLength(1999, 'y'), pushOfLength(2000, 'y'), pushOfLength(1999, 'é'), pushOfLength(2000, 'é')];

const edgeCommands: Step[] = EDGE_COMMANDS.flatMap((detail): Step[] => [
  ['detect', 'one', event('tool_start', { tool: 'Bash', detail })],
  ['hasPending', 'one'],
  ['detect', 'one', event('tool_end', { tool: 'Bash' })],
]);

/** More changes than are kept, asked about around the oldest ones. */
const manyPlanChanges: Step[] = [
  ...Array.from({ length: 41 }, (_, index): Step => ['note', 'one', event('prompt', { planMode: index % 2 === 0 }), index * 10]),
  ...[0, 10, 80, 90, 99, 100, 110, 400].map((at): Step => ['hadLeftPlanModeBy', 'one', at]),
  ['reportedPlanMode', 'one'],
];

/** More ids than are kept, held and confirmed. */
const manyIds: Step[] = [
  ...IDS.slice(0, 10).map((id): Step => ['admit', 'one', id, usage({ sessionId: id })]),
  ...IDS.slice(0, 10).map((id): Step => ['confirm', 'one', id, undefined]),
  ...IDS.slice(0, 10).map((id): Step => ['admit', 'one', id, usage({ sessionId: id })]),
];

export default {
  'conversation-switch-gate': {
    call: (list: Step[]) => drive(new ConversationSwitchGate(), list),
    inputs: [...rolled(30, steps(60, switchStep)), [manyIds]],
  },
  'plan-mode-trail': {
    call: (list: Step[]) => drive(new PlanModeTrail(), list),
    inputs: [...rolled(20, steps(120, planStep)), [manyPlanChanges]],
  },
  'push-command-detector': {
    call: (list: Step[]) => drive(new PushCommandDetector(), list),
    inputs: [...rolled(20, steps(60, commandStep)), [edgeCommands]],
  },
  // What the test's stand-in for the git code answers.
  'pushed-branch': {
    call: (command: string) => parsePushedBranch(command),
    inputs: [...COMMANDS, ...EDGE_COMMANDS].filter((command) => command !== undefined).map((command) => [command]),
  },
};
