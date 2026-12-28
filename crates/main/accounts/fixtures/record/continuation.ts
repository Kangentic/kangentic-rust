import { mock } from 'node:test';
import { AccountContinuation, CONTINUE_PROMPT, type LimitedSession } from '../../../../../src/main/accounts/account-continuation';
import { accountsReporter } from '../../../../../src/main/accounts/account-report';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { account, NOW_SECONDS, undated, weekly } from './samples';
import { Outside, scripts, settle, type Choices } from './script';

type Step =
  | { failed: string; detail: string }
  | { started: string }
  | { recheck: true }
  | { forget: string }
  | { live: Record<string, LimitedSession | null> }
  /** What the next read of each account finds, in percent. */
  | { fresh: Record<string, number> }
  | { account: string; is: Partial<AgentAccount> }
  | { removed: string }
  | { autoSwitch: boolean }
  | { continues: boolean }
  | { hold: string }
  | { release: string }
  | { fail: string };

interface Setup {
  accounts: AgentAccount[];
  hidden?: AgentAccount[];
  live: Record<string, LimitedSession | null>;
  stays?: boolean;
  openingPrompt?: string | null;
}

/** Runs the steps against one continuation. A session that is continued runs on its new account, under the same id. */
async function runContinuation(setup: Setup, steps: Step[]): Promise<unknown[]> {
  const outside = new Outside();
  const accounts = setup.accounts.map((row) => ({ ...row }));
  const live = { ...setup.live };
  let fresh: Record<string, number> = {};
  let autoSwitchAtLimit = true;
  let continues = true;
  const continuation = new AccountContinuation({
    readConfig: () => ({ orderMode: 'manual', autoSwitchAtLimit }),
    findTaskSession: (sessionId) => live[sessionId] ?? null,
    canContinue: () => setup.stays !== true,
    isUsageLimitFailure: (_agent, detail) => detail.includes('limit'),
    isPlanRefusal: (_agent, detail) => detail.includes('refused'),
    markRefused: (session, detail) => outside.now('markRefused', [session.accountId, detail], () => undefined),
    notifyRefusedWaiting: (session) => { outside.told.push(['refusedWaiting', session.sessionId]); },
    ordered: (agent) => outside.now('ordered', [agent], () => accounts.map((row) => ({ ...row }))),
    accountById: (accountId) => (setup.hidden ?? []).find((row) => row.id === accountId) ?? null,
    readUsageNow: (accountId) => outside.later('readUsageNow', [accountId], () => {
      const row = accounts.find((candidate) => candidate.id === accountId);
      if (row && accountId in fresh) row.lastUsage = [weekly(fresh[accountId], 3600)];
    }),
    openingPrompt: () => (setup.openingPrompt === undefined ? 'Read the handoff.' : setup.openingPrompt),
    continueOn: (session, accountId, prompt) => outside.later('continueOn', [session.sessionId, session.accountId, accountId, prompt ?? null], () => {
      const now = live[session.sessionId];
      if (continues && now) live[session.sessionId] = { ...now, accountId };
      return continues;
    }),
    notifySwitched: (session, row, reason) => { outside.told.push(['switched', session.sessionId, row.id, reason]); },
    notifyAllFull: (agent, firstFree) => { outside.told.push(['allFull', agent, firstFree?.account.id ?? null, firstFree?.resetsAt ?? null]); },
    onWaiting: (session) => { outside.told.push(['waiting', session.sessionId]); },
    now: () => NOW_SECONDS * 1000 + 999,
  });
  const steady: unknown[] = [];
  const stages: unknown[] = [];
  const reported = mock.method(accountsReporter, 'report', (_error: unknown, options?: { tags?: Record<string, string> }) => { stages.push(options?.tags?.stage); return true; });
  for (const step of steps) {
    if ('failed' in step) outside.answer(() => continuation.onTurnFailure(step.failed, step.detail));
    else if ('started' in step) outside.answer(() => continuation.onSessionStarted(step.started));
    else if ('recheck' in step) outside.answer(() => continuation.recheck());
    else if ('forget' in step) continuation.forgetSession(step.forget);
    else if ('live' in step) Object.assign(live, step.live);
    else if ('fresh' in step) fresh = step.fresh;
    else if ('account' in step) Object.assign(accounts.find((row) => row.id === step.account) ?? {}, step.is);
    else if ('removed' in step) accounts.splice(accounts.findIndex((row) => row.id === step.removed), 1);
    else if ('autoSwitch' in step) autoSwitchAtLimit = step.autoSwitch;
    else if ('continues' in step) continues = step.continues;
    else if ('hold' in step) outside.hold(step.hold);
    else if ('release' in step) outside.release(step.release);
    else outside.fail(step.fail);
    // Read at once, as the mover does in the same turn of the event loop.
    const handling = Object.keys(live).filter((sessionId) => continuation.isHandling(sessionId));
    await settle();
    steady.push({ ...outside.take(), handling, handlingAfter: Object.keys(live).filter((sessionId) => continuation.isHandling(sessionId)) });
  }
  reported.mock.restore();
  // Each once, because the port keeps what is sent, and a run sends the same failure once.
  steady.push({ reported: [...new Set(stages)] });
  return steady;
}

const session = (sessionId: string, accountId: string, more: Partial<LimitedSession> = {}): LimitedSession =>
  ({ sessionId, taskId: `task-${sessionId}`, projectId: 'project-1', agent: 'claude', accountId, resuming: false, ...more });
const at = (id: string, used: number | null, more: Partial<AgentAccount> = {}): AgentAccount =>
  account(id, { lastUsage: used === null ? null : [weekly(used, 3600)], ...more });
const LIMIT = { failed: 's', detail: 'usage limit' };
const REFUSED = { failed: 's', detail: 'plan refused' };
const on = (accountId: string, more: Partial<LimitedSession> = {}): Record<string, LimitedSession | null> => ({ s: session('s', accountId, more) });

const byHand: Array<[Setup, Step[]]> = [
  // The next account with room, after a read of both.
  [{ accounts: [at('one', 96), at('two', 40)], live: on('one') }, [{ fresh: { one: 100, two: 50 } }, LIMIT]],
  [{ accounts: [at('one', 96), at('two', 40)], live: on('one') }, [{ fresh: { one: 97 } }, LIMIT]],
  [{ accounts: [at('one', 96), at('two', 40)], live: on('one') }, [{ failed: 's', detail: 'server error' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ autoSwitch: false }, LIMIT, REFUSED]],
  [{ accounts: [at('one', 100)], live: on('one') }, [LIMIT, REFUSED]],
  [{ accounts: [at('one', 100), at('two', 40)], live: { s: null } }, [LIMIT, REFUSED, { started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one'), stays: true }, [LIMIT, REFUSED, { started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 90), at('out', 0, { status: 'signed-out' }), at('three', 10)], live: on('one') }, [{ fresh: { two: 100 } }, LIMIT]],
  [{ accounts: [at('two', 10), at('one', 100), at('three', 10)], live: on('one') }, [LIMIT]],
  // Every account is full: said once, and it goes on when one frees.
  [{ accounts: [at('one', 100), at('two', 100, { lastUsage: [weekly(100, 60)] })], live: { ...on('one'), t: session('t', 'two') } }, [
    LIMIT, { failed: 't', detail: 'limit' }, { recheck: true }, { account: 'two', is: { lastUsage: [weekly(5, 3600)] } }, { recheck: true }, { recheck: true },
  ]],
  [{ accounts: [at('one', 100), at('two', null, { lastUsage: [undated(100)] })], live: on('one') }, [LIMIT, { forget: 's' }, { recheck: true }]],
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one') }, [LIMIT, { live: { s: null } }, { recheck: true }, { live: on('one') }, { recheck: true }]],
  // Its own account frees.
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one', { resuming: true }) }, [{ started: 's' }, { account: 'one', is: { lastUsage: [weekly(5, 3600)] } }, { recheck: true }]],
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one', { resuming: true }) }, [{ started: 's' }, { continues: false }, { account: 'one', is: { lastUsage: [weekly(5, 3600)] } }, { recheck: true }, { continues: true }, { recheck: true }]],
  // A session that starts with an earlier conversation.
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one', { resuming: true }) }, [{ started: 's' }, { started: 's' }, { forget: 's' }, { started: 's' }]],
  [{ accounts: [at('one', 96), at('two', 40)], live: on('one', { resuming: true }) }, [{ started: 's' }]],
  [{ accounts: [at('one', 96), at('two', 40)], live: on('one', { resuming: true }) }, [{ fresh: { one: 100 } }, { started: 's' }]],
  [{ accounts: [at('one', 94), at('two', 40)], live: on('one', { resuming: true }) }, [{ started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one', { resuming: true }), openingPrompt: null }, [{ started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one', { resuming: true }), openingPrompt: '' }, [{ started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one', { resuming: true }) }, [{ autoSwitch: false }, { started: 's' }, { autoSwitch: true }, { started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: { s: null } }, [{ started: 's' }, { live: on('one', { resuming: true }) }, { started: 's' }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('gone', { resuming: true }) }, [{ started: 's' }, LIMIT]],
  // What it was started with stays its prompt while it waits.
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one', { resuming: true }) }, [{ started: 's' }, LIMIT, { account: 'two', is: { lastUsage: null } }, { recheck: true }]],
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one', { resuming: true }), openingPrompt: null }, [{ started: 's' }, LIMIT, { account: 'two', is: { lastUsage: null } }, { recheck: true }]],
  // The provider refuses the account.
  [{ accounts: [at('one', 10, { status: 'no-subscription' }), at('two', 40), at('three', 10)], live: on('one') }, [{ fresh: { two: 100 } }, REFUSED]],
  [{ accounts: [at('one', 10, { status: 'no-subscription' }), at('two', 100)], live: on('one') }, [REFUSED, REFUSED, { recheck: true }, { account: 'one', is: { status: 'ok' } }, { recheck: true }]],
  [{ accounts: [at('one', 10, { status: 'no-subscription' }), at('two', 100)], live: on('one') }, [REFUSED, { continues: false }, { account: 'one', is: { status: 'ok' } }, { recheck: true }]],
  [{ accounts: [at('one', 10, { status: 'no-subscription', refusedAt: '2026-01-01T00:00:00.000Z' }), at('two', 40)], live: on('one', { resuming: true }) }, [{ started: 's' }]],
  [{ accounts: [at('two', 40)], hidden: [at('one', 100, { hiddenAt: '2026-01-01T00:00:00.000Z' })], live: on('one', { resuming: true }) }, [LIMIT]],
  [{ accounts: [at('two', 40)], hidden: [at('one', 100, { hiddenAt: '2026-01-01T00:00:00.000Z' })], live: on('one', { resuming: true }) }, [{ started: 's' }]],
  [{ accounts: [], hidden: [at('one', 100)], live: on('one') }, [LIMIT]],
  // Only one decision at a time, and an error ends it.
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ hold: 'readUsageNow' }, LIMIT, LIMIT, REFUSED, { started: 's' }, { release: 'readUsageNow' }, { release: 'readUsageNow' }, LIMIT]],
  // Two reads find room while the session moves, and it moves once.
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one') }, [
    LIMIT, { account: 'two', is: { lastUsage: [weekly(5, 3600)] } }, { hold: 'continueOn' }, { recheck: true }, { recheck: true }, { release: 'continueOn' }, { recheck: true },
  ]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ fail: 'readUsageNow' }, LIMIT, LIMIT]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ fail: 'continueOn' }, LIMIT, { fail: 'ordered' }, LIMIT, { fail: 'markRefused' }, REFUSED, { fail: 'ordered' }, REFUSED]],
  [{ accounts: [at('one', 100), at('two', 100)], live: on('one', { resuming: true }) }, [{ fail: 'ordered' }, { started: 's' }, LIMIT, { fail: 'ordered' }, { recheck: true }]],
  [{ accounts: [at('one', 100), at('two', 40)], live: on('one') }, [{ continues: false }, LIMIT, REFUSED]],
  // The next account is removed while it is read.
  ...[LIMIT, REFUSED].map((failure): [Setup, Step[]] => [
    { accounts: [at('one', 100, failure === REFUSED ? { status: 'no-subscription' } : {}), at('two', 40), at('three', 10)], live: on('one') },
    [{ hold: 'readUsageNow' }, failure, ...(failure === LIMIT ? [{ release: 'readUsageNow' }] : []), { removed: 'two' }, { release: 'readUsageNow' }, { release: 'readUsageNow' }],
  ]),
];

const CALLS = ['readUsageNow', 'continueOn'] as const;

function makeUp(choices: Choices): [Setup, Step[]] {
  const used = (): number => choices.one([10, 96, 100, 100]);
  const names = ['one', 'two', 'three'];
  const status = (): AgentAccount['status'] => choices.one(['ok', 'ok', 'ok', 'signed-out', 'no-subscription'] as const);
  const sessions = (): Record<string, LimitedSession | null> => ({
    s: session('s', choices.one(names), { resuming: choices.chance(60) }),
    t: choices.chance(20) ? null : session('t', choices.one([...names, 'gone']), { resuming: choices.chance(60) }),
  });
  const setup: Setup = {
    accounts: names.map((name) => at(name, used(), { status: status(), refusedAt: choices.chance(15) ? '2026-01-01T00:00:00.000Z' : null })),
    hidden: [at('gone', used())],
    live: sessions(),
    openingPrompt: choices.one([null, 'Read the handoff.']),
  };
  const id = (): string => choices.one(['s', 't']);
  const steps = Array.from({ length: 16 }, () => choices.weighted<Step>([
    [5, () => ({ failed: id(), detail: choices.one(['usage limit', 'usage limit', 'plan refused', 'other']) })],
    [3, () => ({ started: id() })],
    [4, () => ({ recheck: true })],
    [1, () => ({ forget: id() })],
    [1, () => ({ live: sessions() })],
    [3, () => ({ fresh: Object.fromEntries(names.map((name) => [name, used()])) })],
    [4, () => ({ account: choices.one(names), is: { lastUsage: [weekly(used(), 3600)], status: status() } })],
    [1, () => ({ autoSwitch: choices.chance(80) })],
    [1, () => ({ continues: choices.chance(70) })],
    [2, () => ({ hold: choices.one(CALLS) })],
    [8, () => ({ release: choices.one(CALLS) })],
    [1, () => ({ fail: choices.one([...CALLS, 'ordered', 'markRefused']) })],
  ]));
  return [setup, steps];
}

export default {
  'account-continuation': { call: runContinuation, inputs: [...byHand, ...scripts(100, makeUp)] },
  'continue-prompt': { call: () => CONTINUE_PROMPT, inputs: [[]] },
};
