// What the desktop app does in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import '../../../../libraries/mcp-server/fixtures/no-builtin-modules';
import '../../../agent/launch/fixtures/record/loading-starts';
import { automaticOrder, hasFullWindow, keepFullWindowsOfIdleRead, nextFullAccount } from '../../../../../src/main/accounts/account-order';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import type { RateLimitWindow } from '../../../../../src/shared/types';
import { lists } from '../record/lists';
import { NOW_SECONDS, session, undated, weekly } from '../record/samples';
import { call, inStep, list, OWN, says, scriptsOf, usage } from '../record/service';
import continuation from './continuation';
import refresher from './usage';
import '../../../agent/launch/fixtures/record/loading-ends';

type Times = { storedAtMs: number | null; fetchedAtMs: number | null };
const [STORED_AT, LATER] = [1_000, 1_001];
const newer: Times = { storedAtMs: STORED_AT, fetchedAtMs: LATER };
const times: Times[] = [newer, { storedAtMs: STORED_AT, fetchedAtMs: STORED_AT }, { storedAtMs: LATER, fetchedAtMs: STORED_AT }, { storedAtMs: null, fetchedAtMs: LATER }, { storedAtMs: STORED_AT, fetchedAtMs: null }];

const NOW_MS = NOW_SECONDS * 1000;
const iso = (ms: number): string => new Date(ms).toISOString();
const stored = (at: string, ...windows: RateLimitWindow[]): string => list(['own', OWN], ['two', { last_usage_json: JSON.stringify(windows), last_usage_at: at }]);
const reading = (fetchedAtMs: number | undefined, ...windows: RateLimitWindow[]) => says('usage claude two', { windows, absentWindowIds: [], ...(fetchedAtMs === undefined ? {} : { fetchedAtMs }) });
const FULL = weekly(100, 5000);

export default {
  ...continuation,
  ...refresher,
  'next-full-account': {
    call: (accounts: AgentAccount[], nowSeconds: number) => {
      const ordered = automaticOrder(accounts, nowSeconds);
      return {
        next: Object.fromEntries([...accounts.map((row) => row.id), 'gone'].map((id) => [id, nextFullAccount(ordered, id, nowSeconds)?.id ?? null])),
        full: accounts.map((row) => hasFullWindow(row, nowSeconds)),
      };
    },
    inputs: lists.map((rows): [AgentAccount[], number] => [rows, NOW_SECONDS]),
  },
  'keep-full-windows-of-idle-read': {
    call: keepFullWindowsOfIdleRead,
    inputs: [
      ...times.map((at): [RateLimitWindow[], RateLimitWindow[], Times, number] => [[FULL], [weekly(0, 5000)], at, NOW_SECONDS]),
      ...[94.9, 95, 99, 100].map((used): [RateLimitWindow[], RateLimitWindow[], Times, number] => [[FULL], [weekly(used, 5000)], newer, NOW_SECONDS]),
      [[FULL, session(100, 60)], [session(3, 60), weekly(99, 5000), undated(1)], newer, NOW_SECONDS],
      [[], [weekly(3, 5000)], newer, NOW_SECONDS],
      [[FULL], [], newer, NOW_SECONDS],
    ],
  },
  'account-service-early-resets': scriptsOf(inStep([
    // A read that is newer than what is stored finds the reset. One from before it filled, or one near full, does not.
    ...[NOW_MS, NOW_MS - 60_000, NOW_MS - 60_001, undefined].flatMap((fetchedAtMs) => [0, 94, 95, 99].map((used): ReturnType<typeof inStep>[number] =>
      [stored(iso(NOW_MS - 60_000), FULL), {}, [reading(fetchedAtMs, weekly(used, 5000)), usage('two')]])),
    // No time that can be read, and none at all.
    ...['soon', ''].map((at): ReturnType<typeof inStep>[number] => [stored(at, FULL), {}, [reading(NOW_MS, weekly(0, 5000)), usage('two')]]),
    // A session reports full while the CLI runs, which is newer than what the CLI read.
    [stored(iso(NOW_MS - 60_000), weekly(40, 5000)), {}, [reading(NOW_MS - 1, weekly(41, 5000)), { hold: 'usage' }, usage('two'), call('recordUsage', [weekly(100, 5000, { accountId: 'two' })]), { release: 'usage' }]],
    // What a session reports never lowers it.
    [stored(iso(NOW_MS - 60_000), FULL), {}, [call('recordUsage', [weekly(0, 5000, { accountId: 'two' })])]],
  ])),
};
