// Writes down what a real activity engine did, so a test of its owner can play the same engine again without
// one. Another crate ports the engine.
import { isDeepStrictEqual } from 'node:util';
import type { ActivityEngine, SessionEngineState } from '../../../../../../src/main/activity-engine/engine';

type Call = (...values: unknown[]) => unknown;

/** `call` with its arguments, then what happened during it, then `return` with its answer. A timer of the
 *  engine is a `tick` in place of the `call`. `arm` and `clear` set and stop such a timer. `callback` is a call
 *  of the engine on its owner, and `done` its end. The last entry of each says which states changed. */
export type TraceEntry = [string, ...unknown[]];

/** How the port takes the arguments of a call, where that differs. */
const ARGUMENTS: Record<string, (...values: never[]) => unknown[]> = {
  initSession: (sessionId: string, active = false) => [sessionId, active],
  forceThinking: (sessionId: string, byHeartbeat = false) => [sessionId, byHeartbeat],
  forceIdle: (sessionId: string, options: { keepBackgroundShells?: boolean } = {}) => [sessionId, options.keepBackgroundShells === true],
  markBackgroundShellEnded: (sessionId: string, shellId?: string, options?: { source?: string }) => (
    [sessionId, shellId ?? null, options?.source ?? null]
  ),
};

const CALLS = [
  'initSession', 'deleteSession', 'dispose', 'getOrCreateState', 'processEvent', 'isInternalAgentEvent', 'forceThinking', 'forceIdle',
  'discardInterruptedTurnWork', 'markThinkingSignal', 'markIdleAuthoritative', 'restartIdleClock', 'markBackgroundShellEnded',
  'markBackgroundShellsAlive', 'markBackgroundShellsAsServices', 'markPermissionRejected', 'isTurnHeldByBackgroundWork',
  'getActivityReason', 'getStatsSnapshot',
];

/** Their answer is the state, which each entry names anyway. */
const WITHOUT_ANSWER = new Set(['getOrCreateState']);

/** The part of a state the port reads. */
const facts = (state: SessionEngineState) => ({
  activity: state.activity,
  turnActive: state.turnActive,
  pendingToolCount: state.pendingToolCount,
  subagentDepth: state.subagentDepth,
  backgroundShellIds: [...state.activeBackgroundShellIds],
  exemptBackgroundShellIds: [...state.exemptBackgroundShellIds],
  anonymousBackgroundShellCount: state.anonymousBackgroundShellCount,
  pendingToolIds: state.pendingToolStack.flatMap((pending) => (pending.id === undefined ? [] : [pending.id])),
  permissionPending: state.permissionPending,
  permissionAwaitedToolId: state.permissionAwaitedToolId,
  needsUserSince: state.needsUserSince,
  idleTimestamp: state.idleTimestamp,
  idleHintPending: state.idleHintPending,
  idleAuthoritative: state.idleAuthoritative,
  workSerial: state.workSerial,
});

export function traceEngine(engine: ActivityEngine): TraceEntry[] {
  const trace: TraceEntry[] = [];
  const target = engine as unknown as Record<string, Call> & {
    states: Map<string, SessionEngineState>; timers: Map<string, unknown>; callbacks: Record<string, Call>;
  };
  const known = new Map<string, Record<string, unknown>>();
  let isInside = false;

  /** What differs from the last entry, field by field. A session that is gone is `null`. */
  const changes = () => {
    const changed: Record<string, unknown> = {};
    for (const sessionId of known.keys()) {
      if (target.states.has(sessionId)) continue;
      known.delete(sessionId);
      changed[sessionId] = null;
    }
    for (const [sessionId, state] of target.states) {
      const [before, after] = [known.get(sessionId), facts(state)];
      const fields = Object.entries(after).filter(([name, value]) => !isDeepStrictEqual(value, before?.[name]));
      if (fields.length > 0) changed[sessionId] = Object.fromEntries(fields);
      known.set(sessionId, after);
    }
    return Object.keys(changed).length > 0 ? changed : null;
  };
  const note = (...entry: TraceEntry) => { trace.push([...JSON.parse(JSON.stringify(entry)), changes()] as TraceEntry); };

  const during = (inside: boolean, run: () => unknown) => {
    const before = isInside;
    isInside = inside;
    try {
      return run();
    } finally {
      isInside = before;
    }
  };

  for (const name of CALLS) {
    const original = target[name].bind(engine);
    target[name] = (...values) => {
      if (isInside) return original(...values);
      note('call', name, (ARGUMENTS[name] as Call | undefined)?.(...values) ?? values);
      const answer = during(true, () => {
        if (name === 'dispose') for (const sessionId of target.timers.keys()) trace.push(['clear', sessionId]);
        return original(...values);
      });
      note('return', WITHOUT_ANSWER.has(name) ? null : answer ?? null);
      return answer;
    };
  }

  const armTimer = target.armTimer.bind(engine);
  target.armTimer = (sessionId, delay) => {
    trace.push(['arm', sessionId, delay]);
    return armTimer(sessionId, delay);
  };
  const clearTimer = target.clearTimer.bind(engine);
  target.clearTimer = (sessionId) => {
    if (target.timers.has(sessionId as string)) trace.push(['clear', sessionId]);
    return clearTimer(sessionId);
  };
  const onTick = target.onTick.bind(engine);
  target.onTick = (sessionId) => {
    note('tick', sessionId);
    during(true, () => onTick(sessionId));
    note('return', null);
  };

  const calledBack = (name: string, original: Call): Call => (...values) => {
    note('callback', name, values);
    const answer = during(false, () => original(...values));
    note('done', answer ?? null);
    return answer;
  };
  const callbacks = Object.entries(target.callbacks).map(([name, original]) => [name, calledBack(name, original)]);
  Object.assign(target, { callbacks: Object.fromEntries(callbacks), isHeld: calledBack('isHeld', target.isHeld) });
  return trace;
}
