import { mock } from 'node:test';
import { AccountUsageRefresher, type UsageRefreshScope } from '../../../../../src/main/accounts/account-usage';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { undated, weekly } from '../record/samples';
import { Outside, scripts, settle, type Choices } from '../record/script';
import { NOW_MS, read } from '../record/usage';

type Step =
  | { start: true }
  | { dispose: true }
  | { refreshAll: UsageRefreshScope }
  | { refresh: string; force?: boolean }
  /** A read that several sessions share. */
  | { share: string }
  | { checkHome: string }
  | { rank: string[]; timeoutMs?: number }
  /** In seconds. */
  | { wait: number }
  | { account: string; is: Partial<AgentAccount> }
  | { removeAll: true }
  | { hold: string }
  | { release: string }
  | { fail: string };

const WAIT_STEP_SECONDS = 5;

/** Runs the steps against one refresher. A usage read leaves a new reading behind. */
async function runRefresher(rows: AgentAccount[], steps: Step[]): Promise<unknown[]> {
  const outside = new Outside();
  const accounts = rows.map((row) => ({ ...row }));
  let nowMs = NOW_MS;
  let settled = 0;
  const steady: unknown[] = [];
  mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  try {
    const refresher = new AccountUsageRefresher({
      refreshUsage: (accountId) => outside.later('refreshUsage', [accountId], () => {
        const row = accounts.find((candidate) => candidate.id === accountId);
        if (row) row.lastUsageAt = new Date(nowMs).toISOString();
        return true;
      }),
      refreshIdentity: (accountId) => outside.later('refreshIdentity', [accountId], () => null),
      checkHomeIdentity: (accountId) => outside.later('checkHomeIdentity', [accountId], () => null),
      checkPlan: (accountId) => outside.later('checkPlan', [accountId], () => 'refused' as const),
    }, {
      listAccounts: () => { if (accounts.length === 0) throw new Error('listAccounts failed'); return accounts.map((row) => ({ ...row })); },
      now: () => nowMs,
      onStartup: () => { outside.told.push(['onStartup']); },
      startupGate: () => outside.later('startupGate', [], () => undefined),
      onReadSettled: () => { settled += 1; },
    });
    for (const step of steps) {
      if ('start' in step) refresher.start();
      else if ('dispose' in step) refresher.dispose();
      else if ('refreshAll' in step) outside.answer(() => refresher.refreshAll(step.refreshAll));
      else if ('refresh' in step) outside.answer(() => refresher.refreshAccount(step.refresh, step.force));
      else if ('share' in step) outside.answer(() => refresher.readShared(step.share));
      else if ('checkHome' in step) outside.answer(() => refresher.checkHome(step.checkHome));
      else if ('rank' in step) outside.answer(() => refresher.readBeforeRanking(accounts.filter((row) => step.rank.includes(row.id)), step.timeoutMs));
      else if ('account' in step) Object.assign(accounts.find((row) => row.id === step.account) ?? {}, step.is);
      else if ('removeAll' in step) accounts.length = 0;
      else if ('hold' in step) outside.hold(step.hold);
      else if ('release' in step) outside.release(step.release);
      else if ('fail' in step) outside.fail(step.fail);
      else {
        for (let passed = 0; passed < step.wait; passed += WAIT_STEP_SECONDS) {
          nowMs += WAIT_STEP_SECONDS * 1000;
          mock.timers.tick(WAIT_STEP_SECONDS * 1000);
          await settle();
        }
      }
      await settle();
      // Counted, because a pass that ends and the next read that starts have no order.
      steady.push({ ...outside.take(), settled });
      settled = 0;
    }
    refresher.dispose();
  } finally {
    mock.timers.reset();
  }
  return steady;
}

const refused = { refusedAt: '2026-01-01T00:00:00.000Z' };
const hidden = { hiddenAt: '2026-01-01T00:00:00.000Z' };
const PAIR = [read('one', null), read('two', null)];
const MANY = [
  read('one', 30, { lastUsage: [weekly(10, 400)] }),
  read('two', 1000, { status: 'signed-out' }),
  read('refused', null, refused),
  read('hidden', null, { ...hidden, ...refused, lastUsage: [weekly(10, 40)] }),
  read('keyed', null, { kind: 'key-file', keyFilePath: '/keys/work.env', ...refused }),
  read('alone', null, { agent: 'codex', lastUsage: [weekly(10, 60)] }),
];

const byHand: Array<[AgentAccount[], Step[]]> = [
  ...(['startup', 'scheduled', 'requested'] as const).map((scope): [AgentAccount[], Step[]] => [MANY, [{ refreshAll: scope }, { refreshAll: scope }]]),
  // Two at once: each account waits once for each kind of read.
  [MANY, [{ hold: 'refreshIdentity' }, { refreshAll: 'startup' }, { refreshAll: 'startup' }, { release: 'refreshIdentity' }, { release: 'refreshIdentity' }, { release: 'refreshIdentity' }]],
  // How old a reading may be.
  ...[59, 60, 61].map((ago): [AgentAccount[], Step[]] => [[read('one', ago), read('two', null)], [{ refresh: 'one' }, { refresh: 'one', force: true }]]),
  [[read('one', 30, { lastUsage: [weekly(10, 0)] })], [{ refresh: 'one' }]],
  [[read('one', 30, { lastUsage: [undated(100)] })], [{ refresh: 'one' }, { refresh: 'nobody' }]],
  [[read('one', 0, { lastUsageAt: 'soon' })], [{ refresh: 'one' }]],
  // Queued twice, and forced after it was queued.
  [[read('one', null), read('two', 5)], [{ hold: 'refreshUsage' }, { refresh: 'one' }, { refresh: 'two' }, { refresh: 'two', force: true }, { refresh: 'one' }, { release: 'refreshUsage' }, { release: 'refreshUsage' }, { release: 'refreshUsage' }]],
  [PAIR, [{ fail: 'refreshUsage' }, { refresh: 'one' }, { refresh: 'two' }]],
  [PAIR, [{ fail: 'refreshIdentity' }, { refreshAll: 'startup' }]],
  [MANY, [{ fail: 'checkPlan' }, { fail: 'checkHomeIdentity' }, { refreshAll: 'scheduled' }]],
  [PAIR, [{ hold: 'refreshUsage' }, { refresh: 'one' }, { checkHome: 'one' }, { checkHome: 'one' }, { release: 'refreshUsage' }]],
  // The first pass, the schedule, and the read after a window started again.
  [MANY, [{ start: true }, { start: true }, { wait: 15 }, { wait: 5 }, { wait: 880 }, { wait: 900 }, { dispose: true }, { wait: 900 }]],
  [PAIR, [{ hold: 'startupGate' }, { start: true }, { wait: 20 }, { wait: 60 }, { release: 'startupGate' }]],
  [PAIR, [{ hold: 'startupGate' }, { start: true }, { wait: 20 }, { dispose: true }, { release: 'startupGate' }, { start: true }, { wait: 900 }]],
  [[read('one', null, { lastUsage: [weekly(10, 300)] }), read('two', null, { lastUsage: [weekly(10, 100)] })], [{ refreshAll: 'requested' }, { wait: 125 }, { wait: 5 }, { wait: 200 }]],
  ...[869, 870, 871].map((resetsIn): [AgentAccount[], Step[]] => [[read('one', null, { lastUsage: [weekly(10, resetsIn)] }), read('two', null)], [{ refreshAll: 'requested' }, { wait: 905 }]]),
  [[read('one', null, { lastUsage: [weekly(10, 100)] })], [{ refreshAll: 'requested' }, { wait: 200 }]],
  [[read('own', null, { ...hidden, lastUsage: [weekly(10, 60)] }), read('one', null, { lastUsage: [weekly(10, 300)] }), read('two', null)], [{ refreshAll: 'requested' }, { wait: 95 }, { wait: 240 }]],
  // Reads before the accounts are ranked.
  [[read('one', 1201), read('two', 1200), read('three', null, { status: 'signed-out' }), read('keyed', null, { kind: 'key-file' })], [{ rank: ['one', 'two', 'three', 'keyed'] }, { rank: ['one', 'two'] }]],
  [PAIR, [{ hold: 'refreshUsage' }, { rank: ['one'] }, { rank: ['one'] }, { release: 'refreshUsage' }]],
  [PAIR, [{ hold: 'refreshUsage' }, { rank: ['one'] }, { wait: 5 }, { wait: 5 }, { release: 'refreshUsage' }]],
  [PAIR, [{ hold: 'refreshUsage' }, { rank: ['one'], timeoutMs: 5000 }, { wait: 5 }]],
  [PAIR, [{ hold: 'refreshUsage' }, { refresh: 'two' }, { rank: ['one'] }, { release: 'refreshUsage' }, { release: 'refreshUsage' }]],
  [PAIR, [{ fail: 'refreshUsage' }, { rank: ['one'] }, { wait: 55 }, { rank: ['one'] }, { wait: 5 }, { rank: ['one'] }, { hold: 'refreshUsage' }, { refresh: 'two' }, { account: 'one', is: { lastUsageAt: null } }, { rank: ['one'] }]],
  [[], [{ refreshAll: 'startup' }, { refresh: 'one' }]],
  [PAIR, [{ hold: 'refreshUsage' }, { refresh: 'one' }, { refresh: 'two' }, { dispose: true }, { release: 'refreshUsage' }, { refresh: 'one' }, { checkHome: 'one' }, { refreshAll: 'requested' }, { rank: ['one'] }]],
  // The accounts cannot be read when the pass ends, which is when the read after a window's start is set.
  [[read('one', null, { lastUsage: [weekly(10, 60)] })], [{ hold: 'refreshUsage' }, { refreshAll: 'requested' }, { removeAll: true }, { release: 'refreshUsage' }, { wait: 100 }]],
  // The reports of a full account's sessions keep its row young, so only a read of our own counts.
  [[read('one', 30, { lastUsage: [weekly(100, 9000)] })], [{ refresh: 'one' }, { refresh: 'one' }, { wait: 55 }, { refresh: 'one' }, { account: 'one', is: { lastUsageAt: new Date(NOW_MS + 60_000).toISOString() } }, { wait: 5 }, { refresh: 'one' }]],
  [[read('one', 30, { lastUsage: [weekly(99, 9000)] })], [{ refresh: 'one' }]],
  // One read for all that ask at the same time, also when it failed.
  [[read('one', 30), read('two', null)], [{ share: 'one' }, { share: 'one' }, { refresh: 'one' }, { wait: 55 }, { share: 'one' }, { wait: 5 }, { share: 'one' }]],
  [[read('one', 30), read('two', null)], [{ fail: 'refreshUsage' }, { share: 'one' }, { share: 'one' }, { wait: 60 }, { share: 'one' }]],
  [[read('one', 30), read('two', null)], [{ hold: 'refreshUsage' }, { share: 'one' }, { share: 'one' }, { release: 'refreshUsage' }, { share: 'one' }]],
  // It joins one that has not begun, which would have found the reading young.
  [[read('one', 5), read('two', null)], [{ hold: 'refreshUsage' }, { refresh: 'two' }, { refresh: 'one' }, { share: 'one' }, { release: 'refreshUsage' }, { release: 'refreshUsage' }]],
  [[read('one', 5), read('two', null)], [{ refresh: 'one' }, { share: 'one' }, { share: 'gone' }, { dispose: true }, { share: 'two' }]],
];

const CALLS = ['refreshUsage', 'refreshIdentity', 'checkHomeIdentity', 'checkPlan', 'startupGate'] as const;

function makeUp(choices: Choices): [AgentAccount[], Step[]] {
  const names = ['one', 'two', 'three', 'four'];
  const reset = (): AgentAccount['lastUsage'] => choices.one([null, [weekly(10, choices.below(1200))], [weekly(10, 100_000), undated(100)], [weekly(100, 100_000)]]);
  const status = (): AgentAccount['status'] => choices.one(['ok', 'ok', 'signed-out'] as const);
  const rows = names.map((name) => read(name, choices.one([null, 10, 70, 2000]), {
    agent: choices.one(['claude', 'claude', 'codex']),
    status: status(),
    lastUsage: reset(),
    ...(choices.chance(15) ? refused : {}),
    ...(choices.chance(15) ? hidden : {}),
    ...(choices.chance(10) ? { kind: 'key-file' as const } : {}),
  }));
  const steps = Array.from({ length: 16 }, () => choices.weighted<Step>([
    [1, () => ({ start: true })],
    [3, () => ({ refreshAll: choices.one(['startup', 'scheduled', 'requested'] as const) })],
    [3, () => ({ refresh: choices.one(names), force: choices.chance(40) })],
    [3, () => ({ share: choices.one(names) })],
    [2, () => ({ checkHome: choices.one(names) })],
    [3, () => ({ rank: names.filter(() => choices.chance(60)) })],
    [4, () => ({ wait: choices.one([5, 10, 60, 300]) })],
    [2, () => ({ account: choices.one(names), is: { lastUsageAt: null, lastUsage: reset(), status: status() } })],
    [2, () => ({ hold: choices.one(CALLS) })],
    [9, () => ({ release: choices.one(CALLS) })],
    [1, () => ({ fail: choices.one(CALLS.slice(0, 4)) })],
  ]));
  return [rows, steps];
}

export default {
  'account-usage-refresher': { call: runRefresher, inputs: [...byHand, ...scripts(80, makeUp)] },
};
