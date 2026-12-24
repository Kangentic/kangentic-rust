// The small readers of session events that hold no timer. The pull request detector is not here: it loads
// every pull request adapter, which the recorder refuses. Its Rust test holds the original's test cases.
import { ConversationSwitchGate } from '../../../../src/main/activity-engine/conversation-switch-gate';
import { PlanModeTrail } from '../../../../src/main/activity-engine/plan-mode-trail';
import { PushCommandDetector } from '../../../../src/main/activity-engine/push-command-detector';
import { parsePushedBranch } from '../../../../src/main/git/push-command';
import type { SessionEvent } from '../../../../src/shared/types';
import { drive, event, rolled, usage, type Dice, type Step } from './helpers';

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

const steps = (count: number, step: (dice: Dice, index: number) => Step) => (
  (dice: Dice) => Array.from({ length: count }, (_, index) => step(dice, index))
);

export default {
  'conversation-switch-gate': {
    call: (list: Step[]) => drive(new ConversationSwitchGate(), list),
    inputs: rolled(30, steps(60, switchStep)),
  },
  'plan-mode-trail': {
    call: (list: Step[]) => drive(new PlanModeTrail(), list),
    inputs: rolled(20, steps(120, planStep)),
  },
  'push-command-detector': {
    call: (list: Step[]) => drive(new PushCommandDetector(), list),
    inputs: rolled(20, steps(60, commandStep)),
  },
  // What the test's stand-in for the git code answers.
  'pushed-branch': {
    call: (command: string) => parsePushedBranch(command),
    inputs: COMMANDS.filter((command) => command !== undefined).map((command) => [command]),
  },
};
