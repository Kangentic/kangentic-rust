import { mock } from 'node:test';
import {
  createTaskAccountSwitcher,
  switchTaskAccount,
  type SwitchableSession,
} from '../../../../../src/main/accounts/account-task-switch';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { account, NOW_SECONDS, undated, weekly } from './samples';

type Step =
  | { switch: string; task?: string }
  | { turnEnded: string }
  | { wait: number }
  | { live: SwitchableSession | null }
  | { failNext: string }
  /** The next restart answers that it did not happen. */
  | { refuseNext: true }
  /** The next read of this kind fails. */
  | { unread: 'ordered' | 'accountById' }
  | { dispose: true };

interface Setup {
  accounts?: AgentAccount[];
  hidden?: AgentAccount[];
  live?: SwitchableSession | null;
  agent?: string | null;
  canMove?: boolean | null;
}

const settle = async (): Promise<void> => {
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
};

/** Runs the steps against one switcher, and returns what it answered, asked for and kept. */
async function runSwitcher(setup: Setup, steps: Step[]): Promise<unknown[]> {
  const told: unknown[] = [];
  let live = setup.live === undefined ? { id: 'session-1', projectId: 'project-1', accountId: 'alice' } : setup.live;
  let failure: string | null = null;
  let isRefused = false;
  let unread: string | null = null;
  const reading = (name: string): void => {
    if (unread !== name) return;
    unread = null;
    throw new Error(`${name} failed`);
  };
  const listeners = new Set<(sessionId: string) => void>();
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const switcher = createTaskAccountSwitcher({
      liveSession: () => live,
      agentOf: () => (setup.agent === undefined ? 'claude' : setup.agent ?? undefined),
      sessionsCanMove: () => (setup.canMove === undefined ? true : setup.canMove),
      ordered: () => { reading('ordered'); return setup.accounts ?? []; },
      accountById: (accountId) => { reading('accountById'); return (setup.hidden ?? []).find((hidden) => hidden.id === accountId) ?? null; },
      onTurnEnded: (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      restartOn: async (session, accountId, prompt) => {
        told.push({ restart: { ...session, accountId, prompt } });
        if (isRefused) {
          isRefused = false;
          return false;
        }
        if (failure === null) return true;
        const message = failure;
        failure = null;
        throw new Error(message);
      },
      reportFailure: (error) => told.push({ reported: (error as Error).message }),
      turnEndBoundMs: 60_000,
      nowSeconds: () => NOW_SECONDS,
    });
    for (const step of steps) {
      if ('switch' in step) {
        told.push(await switcher.switchAccount(step.task ?? 'task-1', step.switch).catch((error: unknown) => ({ failed: (error as Error).message })));
      }
      else if ('turnEnded' in step) for (const listener of [...listeners]) listener(step.turnEnded);
      else if ('wait' in step) mock.timers.tick(step.wait);
      else if ('live' in step) live = step.live;
      else if ('failNext' in step) failure = step.failNext;
      else if ('refuseNext' in step) isRefused = true;
      else if ('unread' in step) unread = step.unread;
      else switcher.dispose();
      await settle();
      told.push({ listeners: listeners.size });
    }
  } finally {
    mock.timers.reset();
  }
  return told;
}

const ACCOUNTS = [
  account('alice', { position: 1 }),
  account('bob', { position: 2 }),
  account('carol', { position: 3 }),
  account('dave', { position: 4, status: 'signed-out' }),
  account('erin', { position: 5, status: 'no-subscription' }),
  account('full', { position: 6, lastUsage: [weekly(100, 500)] }),
  account('undated', { position: 7, lastUsage: [undated(100)] }),
  account('passed', { position: 8, lastUsage: [weekly(100, -5)] }),
  account('alice-again', { position: 9, email: 'ALICE@example.com' }),
];
const own = account('own', { kind: 'default', email: null });
const keyed = account('keyed', { kind: 'key-file', email: null, keyFilePath: 'C:\\keys\\Work.env' });
const twins = (first: Partial<AgentAccount>, second: Partial<AgentAccount>): AgentAccount[] => [
  account('one', { email: 'twin@example.com', orgId: 'one', ...first }),
  account('two', { email: 'twin@example.com', orgId: 'two', ...second }),
];
const on = (accountId: string | null): SwitchableSession => ({ id: 'session-1', projectId: 'project-1', accountId });

const inputs: Array<[Setup, Step[]]> = [
  [{ live: null }, [{ switch: 'bob@example.com' }]],
  [{ agent: null }, [{ switch: 'bob@example.com' }]],
  [{ agent: '' }, [{ switch: 'bob@example.com' }]],
  [{ canMove: null }, [{ switch: 'bob@example.com' }]],
  [{ canMove: false }, [{ switch: 'bob@example.com' }]],
  ...['nobody', '', 'dave@example.com', 'erin@example.com', 'full@example.com', 'undated@example.com', 'passed@example.com', 'ALICE@example.com', 'alice@example.com']
    .map((name): [Setup, Step[]] => [{}, [{ switch: name }]]),
  [{ accounts: [own, ...ACCOUNTS], live: on('own') }, [{ switch: '' }, { switch: 'BOB@example.com' }, { turnEnded: 'session-1' }]],
  [{ accounts: [account('alice'), own] }, [{ switch: '' }, { wait: 60_000 }]],
  [{ accounts: [account('alice'), keyed] }, [{ switch: 'work.ENV' }, { wait: 60_000 }]],
  [{ live: on('gone'), hidden: [account('gone', { hiddenAt: '2026-01-01T00:00:00.000Z' })] }, [{ switch: 'nobody' }]],
  [{ live: on('gone') }, [{ switch: 'nobody' }]],
  [{ live: on(null) }, [{ switch: 'nobody' }]],
  [{ accounts: twins({ status: 'replaced' }, {}), live: on('one') }, [{ switch: 'twin@example.com' }]],
  [{ accounts: twins({}, {}), live: on('one') }, [{ switch: 'twin@example.com' }, { wait: 60_000 }]],
  [{ accounts: [...twins({ lastUsage: [weekly(100, 9)] }, {}), account('alice')] }, [{ switch: 'twin@example.com' }, { wait: 60_000 }]],
  [{ accounts: twins({ lastUsage: [weekly(100, 9)] }, { lastUsage: [weekly(100, 5)] }), live: on(null) }, [{ switch: 'twin@example.com' }]],
  [{ accounts: twins({}, { lastUsage: [weekly(100, 5)] }), live: on('one') }, [{ switch: 'twin@example.com' }]],
  // The turn's end and the bound: only the first restarts.
  [{}, [{ switch: 'bob@example.com' }, { turnEnded: 'other' }, { turnEnded: 'session-1' }, { turnEnded: 'session-1' }, { wait: 60_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { wait: 59_999 }, { wait: 1 }, { turnEnded: 'session-1' }]],
  // The last request wins, and naming the current account takes a waiting switch back.
  [{}, [{ switch: 'bob@example.com' }, { wait: 30_000 }, { switch: 'carol@example.com' }, { wait: 30_000 }, { wait: 30_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { switch: 'alice@example.com' }, { wait: 60_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { switch: 'nobody' }, { wait: 60_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { switch: 'carol@example.com', task: 'task-2' }, { turnEnded: 'session-1' }]],
  // The session is gone, or is another one, when the moment comes.
  [{}, [{ switch: 'bob@example.com' }, { live: null }, { turnEnded: 'session-1' }]],
  [{}, [{ switch: 'bob@example.com' }, { live: { id: 'session-2', projectId: 'project-1', accountId: 'alice' } }, { wait: 60_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { failNext: 'no restart' }, { turnEnded: 'session-1' }]],
  [{}, [{ switch: 'bob@example.com' }, { dispose: true }, { turnEnded: 'session-1' }, { wait: 60_000 }, { switch: 'carol@example.com' }, { wait: 60_000 }]],
  // A request that is refused leaves the switch that waits as it is.
  ...['full@example.com', 'dave@example.com', 'erin@example.com'].map((name): [Setup, Step[]] => [{}, [{ switch: 'bob@example.com' }, { switch: name }, { turnEnded: 'session-1' }]]),
  [{}, [{ switch: 'bob@example.com' }, { refuseNext: true }, { turnEnded: 'session-1' }, { wait: 60_000 }]],
  [{}, [{ switch: 'bob@example.com' }, { unread: 'ordered' }, { switch: 'carol@example.com' }, { wait: 60_000 }]],
  [{ live: on('gone') }, [{ unread: 'accountById' }, { switch: 'bob@example.com' }, { switch: 'bob@example.com' }]],
];

export default {
  'switch-task-account': { call: runSwitcher, inputs: inputs.map(([setup, steps]): [Setup, Step[]] => [{ accounts: ACCOUNTS, ...setup }, steps]) },
  'switch-with-no-switcher': { call: () => switchTaskAccount('task-1', 'bob@example.com'), inputs: [[]] },
};
