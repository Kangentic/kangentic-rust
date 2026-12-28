// The parts that wait on a timer and call back.
import type { ActivityEngine } from '../../../../../../src/main/activity-engine/engine';
import { PlanApprovalGate } from '../../../../../../src/main/activity-engine/plan-approval-gate';
import { PtyActivityTracker } from '../../../../../../src/main/activity-engine/pty-activity-tracker';
import { UserInterruptCoordinator } from '../../../../../../src/main/activity-engine/user-interrupt-coordinator';
import type { SessionEvent } from '../../../../../../src/shared/types';
import { event, rolled, type Dice, type Step } from './helpers';
import { withTime } from './virtual-time';

const SESSIONS = ['one', 'one', 'two'];

type Call = [string, ...unknown[]];

/** Runs a script. `advance` moves the clock, `set` changes a fact, and the rest are calls on the target. Each
 *  step gives its answer and the calls the original made back. */
function run(steps: Step[], build: (call: (...call: Call) => void, facts: Record<string, unknown>) => object): unknown[] {
  return withTime((time) => {
    let calls: Call[] = [];
    const facts: Record<string, unknown> = {};
    const target = build((...call) => { calls.push([...call, time.now]); }, facts) as Record<string, (...values: unknown[]) => unknown>;
    return steps.map(([method, ...values]) => {
      calls = [];
      let answer: unknown;
      if (method === 'advance') time.advance(values[0] as number);
      else if (method === 'set') facts[values[0] as string] = values[1];
      else answer = target[method](...values);
      return structuredClone([answer ?? null, calls]);
    });
  });
}

const trackerStep = (dice: Dice): Step => {
  const sessionId = dice.pick(SESSIONS);
  const roll = dice.below(100);
  if (roll < 30) return ['onData', sessionId];
  if (roll < 40) return ['onIdleDetected', sessionId];
  if (roll < 70) return ['advance', dice.pick([1, 500, 2999, 3000, 3001, 7000])];
  if (roll < 85) return ['set', `activity:${sessionId}`, dice.pick(['idle', 'thinking', 'thinking', 'permission', null])];
  if (roll < 90) return ['set', `stopped:${sessionId}`, dice.chance(0.4)];
  if (roll < 93) return ['suppress', sessionId];
  if (roll < 96) return ['isSuppressed', sessionId];
  if (roll < 99) return ['clearSession', sessionId];
  return ['dispose'];
};

const TOOLS = ['ExitPlanMode', 'ExitPlanMode', 'mcp__docs__search', 'mcp__docs__search', 'Bash', '', undefined];
const GATE_TYPES = [
  'plan_approval_sent', 'tool_approval_sent', 'tool_approval_sent', 'idle', 'idle', 'idle', 'idle', 'tool_end', 'tool_end',
  'interrupted', 'prompt', 'turn_failed', 'tool_start', 'something_new',
];

const gateEvent = (dice: Dice, index: number): SessionEvent => {
  const type = dice.pick(GATE_TYPES);
  const detail = type === 'idle' ? dice.pick(['permission', 'permission', 'permission', 'permission', 'prompt', undefined])
    : dice.pick(['Moved to Executing', undefined]);
  return event(type, { tool: dice.pick(TOOLS), detail }, index);
};

const gateStep = (dice: Dice, index: number): Step => {
  const sessionId = dice.pick(SESSIONS);
  const roll = dice.below(100);
  if (roll < 60) return ['admit', sessionId, gateEvent(dice, index)];
  if (roll < 88) return ['advance', dice.pick([1, 30, 999, 1000, 1001, 2000, 5000, 5001, 15000, 15001, 30000])];
  if (roll < 92) return ['set', 'approves', dice.chance(0.7)];
  if (roll < 95) return ['clear', sessionId];
  if (roll < 98) return dice.chance(0.4) ? ['end', sessionId] : ['clear', sessionId];
  return dice.chance(0.5) ? ['dispose'] : ['set', 'approves', true];
};

const coordinatorStep = (dice: Dice): Step => {
  const sessionId = dice.pick(SESSIONS);
  const roll = dice.below(100);
  if (roll < 25) return ['notify', sessionId, dice.pick([undefined, 'user-ctrl-c', 'idle-prompt', 'idle-prompt'])];
  if (roll < 30) return ['cancelIdlePrompt', sessionId];
  if (roll < 45) return ['promptSubmitted', sessionId, dice.pick([-1, 0, 1, 1000])];
  if (roll < 70) return ['advance', dice.pick([1, 1000, 2999, 3000, 3001])];
  if (roll < 99) {
    return ['set', sessionId, dice.pick([null, {
      activity: dice.pick(['thinking', 'thinking', 'thinking', 'idle', 'permission']),
      turnActive: dice.chance(0.6),
      pendingToolCount: dice.pick([0, 0, 1, 2]),
      subagentDepth: dice.pick([0, 0, 1]),
    }])];
  }
  return ['dispose'];
};

const script = (length: number, step: (dice: Dice, index: number) => Step, start: Step[] = []) => (
  (dice: Dice) => [...start, ...Array.from({ length }, (_, index) => step(dice, index))]
);

export default {
  'pty-activity-tracker': {
    call: (steps: Step[]) => run(steps, (call, facts) => new PtyActivityTracker({
      onThinking: (sessionId) => call('thinking', sessionId),
      onIdle: (sessionId, reason) => call('idle', sessionId, reason),
      getActivity: (sessionId) => (facts[`activity:${sessionId}`] ?? undefined) as 'idle' | undefined,
      isSessionRunning: (sessionId) => !facts[`stopped:${sessionId}`],
    })),
    inputs: rolled(20, script(120, trackerStep, [['set', 'activity:one', 'idle']])),
  },
  'plan-approval-gate': {
    call: (steps: Step[]) => run(steps, (call, facts) => new PlanApprovalGate({
      approvesPlans: () => facts.approves === true,
      mayApproveTool: (_sessionId, tool) => tool.startsWith('mcp__'),
      release: (sessionId, released) => call('release', sessionId, released),
    })),
    inputs: rolled(60, script(120, gateStep, [['set', 'approves', true]])),
  },
  'user-interrupt-coordinator': {
    call: (steps: Step[]) => run(steps, (call, facts) => {
      const engine = {
        getState: (sessionId: string) => facts[sessionId] ?? undefined,
        processEvent: (sessionId: string, processed: SessionEvent) => call('process', sessionId, processed),
        discardInterruptedTurnWork: (sessionId: string) => call('discard', sessionId),
      };
      const coordinator = new UserInterruptCoordinator({
        engine: engine as unknown as ActivityEngine,
        pushEvent: (sessionId, pushed) => call('push', sessionId, pushed),
      });
      // A prompt's time, counted from now.
      const promptSubmitted = (sessionId: string, after: number) => coordinator.notePromptSubmitted(sessionId, Date.now() + after);
      return Object.assign(coordinator, { promptSubmitted });
    }),
    inputs: rolled(40, script(100, coordinatorStep)),
  },
};
