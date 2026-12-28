import { mock } from 'node:test';
import {
  BETWEEN_TOOLS_SAFE_FOR_MS,
  RECHECK_AFTER_TOOL_END_MS,
  SessionAccountMover,
  type MoveOrigin,
  type RestartOutcome,
  type RunningSession,
  type SafePoint,
} from '../../../../../src/main/accounts/account-session-move';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { account } from './samples';
import { Outside, scripts, settle, type Choices } from './script';

type Step =
  | { request: string; agent?: string; origin?: MoveOrigin }
  | { check: string }
  | { toolEnded: string }
  | { dropRechecks: string }
  | { forget: string }
  | { cancelFollowing: string }
  | { dispose: true }
  | { wait: number }
  | { hold: string }
  | { release: string }
  | { fail: string }
  | { session: string; is: Partial<{ point: SafePoint; draft: boolean; handled: boolean; restarts: RestartOutcome; running: boolean; accountId: string }> };

interface Sample extends RunningSession {
  point?: SafePoint;
  draft?: boolean;
  handled?: boolean;
  restarts?: RestartOutcome;
  running?: boolean;
}

const WAIT_STEP_MS = 50;

/** Runs the steps against one mover. A session that moved comes back with a new id, on the account it moved to. */
async function runMover(accounts: AgentAccount[], samples: Sample[], steps: Step[]): Promise<unknown[]> {
  const outside = new Outside();
  const sessions = new Map(samples.map((sample) => [sample.sessionId, { ...sample }]));
  const running = (sample: Sample): RunningSession => {
    const { sessionId, kind, projectId, ownerId, agent, accountId } = sample;
    return { sessionId, kind, projectId, ownerId, agent, accountId };
  };
  const found = (sessionId: string): Sample | undefined => {
    const sample = sessions.get(sessionId);
    return sample?.running === false ? undefined : sample;
  };
  const steady: unknown[] = [];
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const mover = new SessionAccountMover({
      listRunning: (agent) => [...sessions.values()].filter((sample) => sample.agent === agent && sample.running !== false).map(running),
      findRunning: (sessionId) => { const sample = found(sessionId); return sample ? running(sample) : null; },
      accountsOf: (agent) => { outside.check('accountsOf'); return accounts.filter((row) => row.agent === agent); },
      isHandledElsewhere: (sessionId) => sessions.get(sessionId)?.handled ?? false,
      safePoint: (sessionId) => outside.later('safePoint', [sessionId], () => { const point = sessions.get(sessionId)?.point; return point === undefined ? 'idle' : point; }),
      hasDraft: (sessionId) => outside.later('hasDraft', [sessionId], () => sessions.get(sessionId)?.draft ?? false),
      restartOn: (session, accountId, point) => outside.later('restartOn', [session.sessionId, session.accountId, accountId, point], () => {
        const sample = sessions.get(session.sessionId);
        const outcome = sample?.restarts ?? 'moved';
        if (sample && outcome === 'moved') {
          sessions.delete(session.sessionId);
          sessions.set(`${session.sessionId}+`, { ...sample, sessionId: `${session.sessionId}+`, accountId });
        }
        return outcome;
      }),
      reportFailure: (error) => { outside.told.push(['reported', (error as Error).message]); },
    });
    for (const step of steps) {
      if ('request' in step) outside.answer(() => mover.request(step.agent ?? 'claude', step.request, step.origin));
      else if ('check' in step) mover.check(step.check);
      else if ('toolEnded' in step) mover.noteToolEnded(step.toolEnded);
      else if ('dropRechecks' in step) mover.dropRechecks(step.dropRechecks);
      else if ('forget' in step) mover.forget(step.forget);
      else if ('cancelFollowing' in step) mover.cancelFollowing(step.cancelFollowing);
      else if ('hold' in step) outside.hold(step.hold);
      else if ('release' in step) outside.release(step.release);
      else if ('fail' in step) outside.fail(step.fail);
      else if ('session' in step) Object.assign(sessions.get(step.session) ?? {}, step.is);
      else if ('dispose' in step) mover.dispose();
      else {
        for (let passed = 0; passed < step.wait; passed += WAIT_STEP_MS) {
          mock.timers.tick(WAIT_STEP_MS);
          await settle();
        }
      }
      await settle();
      steady.push({ ...outside.take(), pending: [...sessions.keys()].filter((sessionId) => mover.isPending(sessionId)) });
    }
  } finally {
    mock.timers.reset();
  }
  return steady;
}

const ACCOUNTS = [
  account('one'),
  account('two'),
  account('three', { email: 'shared@example.com' }),
  account('three-again', { email: 'Shared@example.com' }),
  account('other', { agent: 'codex' }),
];
const sample = (sessionId: string, accountId: string | null, more: Partial<Sample> = {}): Sample =>
  ({ sessionId, kind: 'task', projectId: 'project-1', ownerId: `owner-${sessionId}`, agent: 'claude', accountId, ...more });

const byHand: Array<[Sample[], Step[]]> = [
  [[sample('a', 'one'), sample('b', 'two', { kind: 'command-terminal' }), sample('c', null), sample('d', 'other', { agent: 'codex' })], [{ request: 'two' }]],
  [[sample('a', 'one', { point: 'between-tools' })], [{ request: 'two', origin: 'follow' }]],
  [[sample('a', 'three-again')], [{ request: 'three' }]],
  [[sample('a', 'gone')], [{ request: 'nowhere' }]],
  // It waits, and moves at its first safe point.
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { check: 'a' }, { session: 'a', is: { point: 'between-tools' } }, { check: 'a' }]],
  // The looks after a request, and after a tool's end.
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { wait: 2600 }, { toolEnded: 'a' }, { wait: 300 }, { session: 'a', is: { point: 'between-tools' } }, { wait: 300 }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { toolEnded: 'a' }, { dropRechecks: 'a' }, { wait: 2600 }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { wait: 200 }, { toolEnded: 'a' }, { wait: 2600 }]],
  [[sample('a', 'one', { draft: true })], [{ request: 'two' }, { session: 'a', is: { draft: false } }, { check: 'a' }]],
  [[sample('a', 'one', { restarts: 'deferred' })], [{ request: 'two' }, { session: 'a', is: { restarts: 'moved' } }, { check: 'a' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { request: 'one' }, { check: 'a' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { request: 'three' }, { session: 'a', is: { point: 'idle' } }, { check: 'a' }]],
  // A newer request while the restart runs.
  [[sample('a', 'one')], [{ hold: 'restartOn' }, { request: 'two' }, { request: 'three', origin: 'follow' }, { release: 'restartOn' }, { release: 'restartOn' }]],
  [[sample('a', 'one', { restarts: 'failed' })], [{ hold: 'restartOn' }, { request: 'two' }, { request: 'three' }, { release: 'restartOn' }, { release: 'restartOn' }]],
  // A newer request while the session is looked at.
  [[sample('a', 'one')], [{ hold: 'hasDraft' }, { request: 'two' }, { request: 'three' }, { release: 'hasDraft' }, { release: 'hasDraft' }]],
  [[sample('a', 'one'), sample('b', 'one')], [{ hold: 'hasDraft' }, { request: 'two' }, { forget: 'a' }, { release: 'hasDraft' }, { release: 'hasDraft' }]],
  [[sample('a', 'one'), sample('b', 'one')], [{ hold: 'safePoint' }, { request: 'two' }, { dispose: true }, { release: 'safePoint' }, { check: 'a' }, { request: 'two' }, { wait: 200 }]],
  [[sample('a', 'one', { point: null }), sample('b', 'one', { point: null })], [{ request: 'two', origin: 'follow' }, { cancelFollowing: 'codex' }, { cancelFollowing: 'claude' }, { request: 'two' }, { cancelFollowing: 'claude' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { session: 'a', is: { running: false } }, { check: 'a' }]],
  [[sample('a', 'one', { handled: true })], [{ request: 'two' }]],
  // One that cannot be looked at ends the request, and the ones after it only wait.
  [[sample('a', 'one'), sample('b', 'one')], [{ fail: 'safePoint' }, { request: 'two' }, { wait: 2600 }, { check: 'b' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { fail: 'safePoint' }, { check: 'a' }]],
  [[sample('a', 'one'), sample('b', 'one', { restarts: 'failed' }), sample('c', 'one', { kind: 'workflow' })], [{ fail: 'restartOn' }, { request: 'two' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { hold: 'safePoint' }, { check: 'a' }, { check: 'a' }, { check: 'a' }, { release: 'safePoint' }, { release: 'safePoint' }, { release: 'safePoint' }]],
  // The accounts cannot be read: when it is asked, when a session is looked at, and when it asks again after a restart.
  [[sample('a', 'one')], [{ fail: 'accountsOf' }, { request: 'two' }]],
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { fail: 'accountsOf' }, { check: 'a' }, { check: 'a' }]],
  [[sample('a', 'one')], [{ hold: 'restartOn' }, { request: 'two' }, { request: 'three' }, { fail: 'accountsOf' }, { release: 'restartOn' }, { release: 'restartOn' }]],
  // It got to its account another way before it was looked at.
  [[sample('a', 'one', { point: null })], [{ request: 'two' }, { session: 'a', is: { accountId: 'two', point: 'idle' } }, { check: 'a' }]],
];

const CALLS = ['safePoint', 'hasDraft', 'restartOn'] as const;

function makeUp(choices: Choices): [Sample[], Step[]] {
  const point = (): SafePoint => choices.one(['idle', 'between-tools', null, null] as const);
  const samples = ['a', 'b', 'c'].map((name) => sample(name, choices.one(['one', 'two', 'three', null]), { point: point(), draft: choices.chance(10), handled: choices.chance(10) }));
  const name = (): string => choices.one(['a', 'b', 'c', 'a+', 'b+', 'a++']);
  const steps = Array.from({ length: 18 }, () => choices.weighted<Step>([
    [5, () => ({ request: choices.one(['one', 'two', 'three', 'three-again']), origin: choices.one(['switch', 'follow'] as const) })],
    [4, () => ({ check: name() })],
    [2, () => ({ toolEnded: name() })],
    [1, () => ({ dropRechecks: name() })],
    [1, () => ({ forget: name() })],
    [1, () => ({ cancelFollowing: 'claude' })],
    [3, () => ({ wait: choices.one([150, 400, 1300]) })],
    [2, () => ({ hold: choices.one(CALLS) })],
    [8, () => ({ release: choices.one(CALLS) })],
    [1, () => ({ fail: choices.one(CALLS) })],
    [4, () => ({ session: name(), is: { point: point(), draft: choices.chance(10), handled: choices.chance(10), restarts: choices.one(['moved', 'moved', 'deferred', 'failed'] as const), running: choices.chance(90) } })],
  ]));
  return [samples, steps];
}

const inputs = [...byHand, ...scripts(80, makeUp)].map(([samples, steps]): [AgentAccount[], Sample[], Step[]] => [ACCOUNTS, samples, steps]);

export default {
  'session-account-mover': { call: runMover, inputs },
  'session-account-mover-times': { call: () => ({ RECHECK_AFTER_TOOL_END_MS, BETWEEN_TOOLS_SAFE_FOR_MS }), inputs: [[]] },
};
