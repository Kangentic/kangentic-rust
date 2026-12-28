import { AutomaticOrderFollower } from '../../../../../src/main/accounts/account-order-follow';
import type { AgentAccount, AgentAccountsConfig } from '../../../../../src/shared/agent/agent-accounts';
import { account, NOW_SECONDS, weekly } from './samples';
import { Outside, scripts, settle, type Choices } from './script';

type Step =
  | { evaluate: true }
  | { noteTop: string; agent: string }
  | { orderMode: AgentAccountsConfig['orderMode'] }
  | { ordered: Record<string, AgentAccount[]> }
  | { stays: string[] }
  | { ownOrder: string[] }
  | { moves: { moved: number; pending: number; failed: number } }
  | { now: number }
  | { hold: string }
  | { release: string }
  | { fail: string };

/** Runs the steps against one follower of the agents claude and codex. */
async function runFollower(steps: Step[]): Promise<unknown[]> {
  const outside = new Outside();
  let orderMode: AgentAccountsConfig['orderMode'] = 'automatic';
  let ordered: Record<string, AgentAccount[]> = {};
  let stays: string[] = [];
  let ownOrder: string[] = [];
  let moves = { moved: 1, pending: 0, failed: 0 };
  let now = NOW_SECONDS;
  const follower = new AutomaticOrderFollower({
    readConfig: () => ({ orderMode, autoSwitchAtLimit: true }),
    agents: () => outside.now('agents', [], () => ['claude', 'codex']),
    followsOrderMode: (agent) => !ownOrder.includes(agent),
    sessionsCanMove: (agent) => !stays.includes(agent),
    ordered: (agent) => outside.now('ordered', [agent], () => ordered[agent] ?? []),
    request: (agent, accountId) => { outside.check('requestAtOnce'); return outside.later('request', [agent, accountId], () => ({ ...moves })); },
    cancelFollowing: (agent) => { outside.told.push(['cancelFollowing', agent]); },
    notifyFollowing: (agent, row) => { outside.told.push(['following', agent, row.id]); },
    reportFailure: (error) => { outside.told.push(['reported', (error as Error).message]); },
    now: () => now * 1000 + 500,
  });
  const steady: unknown[] = [];
  for (const step of steps) {
    if ('evaluate' in step) outside.answer(async () => follower.evaluate());
    else if ('noteTop' in step) follower.noteTop(step.agent, step.noteTop);
    else if ('orderMode' in step) orderMode = step.orderMode;
    else if ('ordered' in step) ordered = step.ordered;
    else if ('stays' in step) stays = step.stays;
    else if ('ownOrder' in step) ownOrder = step.ownOrder;
    else if ('moves' in step) moves = step.moves;
    else if ('now' in step) now = NOW_SECONDS + step.now;
    else if ('hold' in step) outside.hold(step.hold);
    else if ('release' in step) outside.release(step.release);
    else outside.fail(step.fail);
    await settle();
    steady.push(outside.take());
  }
  return steady;
}

const row = (id: string, used: number, resetsIn = 3600): AgentAccount => account(id, { lastUsage: [weekly(used, resetsIn)] });
const FIRST = { ordered: { claude: [row('one', 10), row('two', 10)] } };
const SECOND = { ordered: { claude: [row('one', 100, 60), row('two', 10)] } };
const FULL = { ordered: { claude: [row('one', 100, 60), row('two', 100)] } };
const EVALUATE = { evaluate: true } as const;

const byHand: Step[][] = [
  [FIRST, EVALUATE, EVALUATE, SECOND, EVALUATE, { now: 61 }, EVALUATE],
  [FULL, EVALUATE, EVALUATE, FIRST, EVALUATE, FULL, EVALUATE, FIRST, EVALUATE],
  [{ orderMode: 'manual' }, FIRST, EVALUATE, { noteTop: 'one', agent: 'claude' }, { orderMode: 'automatic' }, EVALUATE],
  [FIRST, EVALUATE, { orderMode: 'manual' }, EVALUATE, EVALUATE, { orderMode: 'automatic' }, EVALUATE],
  [FULL, EVALUATE, { orderMode: 'manual' }, EVALUATE],
  [FIRST, { noteTop: 'one', agent: 'claude' }, EVALUATE, { noteTop: 'two', agent: 'claude' }, EVALUATE],
  [FIRST, { ownOrder: ['claude'] }, { noteTop: 'one', agent: 'claude' }, EVALUATE, { ownOrder: [] }, EVALUATE, { ownOrder: ['claude'] }, EVALUATE],
  [FIRST, { stays: ['claude'] }, EVALUATE, { stays: [] }, EVALUATE, { stays: ['claude'] }, EVALUATE],
  [FIRST, { moves: { moved: 0, pending: 0, failed: 2 } }, EVALUATE],
  [FIRST, { moves: { moved: 0, pending: 1, failed: 0 } }, { fail: 'request' }, EVALUATE, EVALUATE, SECOND, EVALUATE],
  [{ fail: 'agents' }, EVALUATE, FIRST, { fail: 'ordered' }, EVALUATE, EVALUATE],
  // The mover cannot read the accounts, and says so before it answers.
  [FIRST, { fail: 'requestAtOnce' }, EVALUATE, EVALUATE, SECOND, EVALUATE],
];

function makeUp(choices: Choices): [Step[]] {
  const rows = (): AgentAccount[] => ['one', 'two', 'three'].slice(0, choices.below(4)).map((id) => row(id, choices.one([10, 100]), choices.one([60, 3600])));
  return [Array.from({ length: 16 }, () => choices.weighted<Step>([
    [8, () => EVALUATE],
    [4, () => ({ ordered: { claude: rows(), codex: rows() } })],
    [1, () => ({ noteTop: choices.one(['one', 'two']), agent: choices.one(['claude', 'codex']) })],
    [2, () => ({ orderMode: choices.one(['automatic', 'automatic', 'manual'] as const) })],
    [1, () => ({ stays: choices.one([[], ['codex']]) })],
    [1, () => ({ ownOrder: choices.one([[], ['claude']]) })],
    [1, () => ({ moves: { moved: choices.below(2), pending: choices.below(2), failed: 0 } })],
    [1, () => ({ now: choices.one([0, 61]) })],
    [1, () => ({ hold: 'request' })],
    [3, () => ({ release: 'request' })],
    [1, () => ({ fail: choices.one(['request', 'ordered', 'agents']) })],
  ]))];
}

export default {
  'automatic-order-follower': { call: runFollower, inputs: [...byHand.map((steps): [Step[]] => [steps]), ...scripts(40, makeUp)] },
};
