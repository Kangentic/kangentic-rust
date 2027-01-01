import { buildSessionEnv } from '../../../../../src/main/accounts/account-env';
import {
  decideIdentity,
  duplicateLoginRows,
  isSignedIn,
  loginFromRead,
  oneRowPerLogin,
  preferSignedIn,
  sameLogin,
  type LoginIdentity,
} from '../../../../../src/main/accounts/account-identity';
import { accountMoveDelivery, accountMoveNotice } from '../../../../../src/main/accounts/account-move-notice';
import {
  automaticOrder,
  firstReset,
  freesAt,
  hasRoom,
  isNearFull,
  keepFullWindows,
  multiAccountAgents,
  nextAccountWithRoom,
  orderingReset,
  topAccountWithRoom,
} from '../../../../../src/main/accounts/account-order';
import { parseKeyFileText, readKeyFile } from '../../../../../src/main/accounts/key-file';
import { listedAgentsPath, readListedAgentsFile } from '../../../../../src/main/accounts/listed-agents-file';
import type { AgentAdapter, SpawnCommandOptions } from '../../../../../src/main/agent/agent-adapter';
import type { AgentAccount } from '../../../../../src/shared/agent/agent-accounts';
import { account, NOW_SECONDS, session, undated, weekly } from './samples';

const login = (email: string | null, orgId: string | null = null): LoginIdentity => ({ email, orgId });

const STATUSES: Array<AgentAccount['status']> = ['ok', 'signed-out', 'no-subscription', 'not-found', 'link-failed', 'replaced'];

/** Every status of the row and of the other row, for each way the two can relate to the login found. */
function identityInputs(): Array<[AgentAccount, AgentAccount[], LoginIdentity, boolean]> {
  const found = login('Found@Example.com', 'org-1');
  const inputs: Array<[AgentAccount, AgentAccount[], LoginIdentity, boolean]> = [];
  for (const mayTakeListed of [true, false]) {
    for (const status of STATUSES) {
      for (const email of [null, 'own@example.com', 'found@example.com']) {
        for (const kind of ['default', 'folder'] as const) {
          const own = account('own', { status, email, kind });
          inputs.push([own, [own], found, mayTakeListed]);
          for (const otherStatus of STATUSES) {
            inputs.push([own, [own, account('other', { status: otherStatus, email: 'found@example.com' })], found, mayTakeListed]);
          }
        }
      }
    }
  }
  const own = account('own', { email: 'own@example.com' });
  inputs.push(
    [own, [account('out', { status: 'signed-out', email: 'found@example.com' }), account('in', { email: 'found@example.com' })], found, true],
    [own, [account('elsewhere', { email: 'found@example.com', orgId: 'org-2' })], found, true],
    [account('own', { email: 'found@example.com', orgId: 'org-2' }), [], found, true],
    [account('own', { email: '' }), [], found, true],
    [own, [account('other', { email: 'found@example.com' })], login(null), true],
    [own, [], login('own@example.com'), false],
  );
  return inputs;
}

export const lists: AgentAccount[][] = [
  [],
  [account('a', { position: 2 }), account('b', { position: 1 }), account('c', { position: 1 })],
  // By the longest window's reset, with a reading that says nothing last.
  [
    account('late', { position: 1, lastUsage: [weekly(10, 5000), session(99, 10)] }),
    account('soon', { position: 2, lastUsage: [session(1, 9000), weekly(80, 1000)] }),
    account('unread', { position: 3 }),
    account('empty', { position: 0, lastUsage: [] }),
    account('out', { position: 0, status: 'signed-out', lastUsage: [weekly(1, 10)] }),
  ],
  // At a limit: the later reset of two full windows, and an unknown reset last.
  [
    account('both', { position: 1, lastUsage: [session(100, 100), weekly(100, 9000)] }),
    account('short', { position: 2, lastUsage: [session(100, 500), weekly(20, 9000)] }),
    account('unknown', { position: 3, lastUsage: [undated(100)] }),
    account('mixed', { position: 4, lastUsage: [undated(100), weekly(100, 50)] }),
    account('room', { position: 5, lastUsage: [weekly(99.9, 90000)] }),
  ],
  // Resets that passed, or pass this second.
  [
    account('passed', { position: 1, lastUsage: [weekly(100, -1), session(40, 100)] }),
    account('now', { position: 2, lastUsage: [weekly(100, 0), session(100, 1)] }),
    account('twin-window', { position: 3, lastUsage: [weekly(100, -5), weekly(30, 700, { id: 'seven-day-opus' })] }),
    account('no-length', { position: 4, lastUsage: [weekly(3, -5), session(5, 60, { windowDurationSeconds: undefined })] }),
    account('only-no-length', { position: 5, lastUsage: [session(5, 60, { windowDurationSeconds: undefined })] }),
  ],
  // One login on two rows, one email in two organizations, and rows with no email.
  [
    account('first', { position: 3, email: 'Same@example.com' }),
    account('second', { position: 1, email: 'same@example.com' }),
    account('org-1', { position: 2, email: 'org@example.com', orgId: 'one' }),
    account('org-2', { position: 4, email: 'org@example.com', orgId: 'two' }),
    account('any-org', { position: 5, email: 'org@example.com' }),
    account('nameless', { position: 6, email: null }),
    account('nameless-too', { position: 7, email: null }),
    account('other-agent', { position: 8, agent: 'codex', status: 'link-failed' }),
  ],
  // The own home, two folder rows and a set-aside one name one login.
  [
    account('own', { kind: 'default', position: 0, email: 'a@example.com', createdAt: '2025-01-01T00:00:00.000Z' }),
    account('newer', { position: 1, email: 'a@example.com', createdAt: '2026-02-01T00:00:00.000Z' }),
    account('older', { position: 5, email: 'a@example.com', createdAt: '2026-01-01T00:00:00.000Z' }),
    account('same-time', { position: 4, email: 'a@example.com', createdAt: '2026-01-01T00:00:00.000Z' }),
    account('aside', { position: 6, email: 'a@example.com', status: 'replaced' }),
    account('no-email', { position: 7, email: null }),
    account('key', { position: 8, kind: 'key-file', email: null, keyFilePath: 'C:\\keys\\work.env' }),
  ],
];

const ids = (rows: readonly AgentAccount[]): string[] => rows.map((row) => row.id);
const withNow = lists.map((list): [AgentAccount[], number] => [list, NOW_SECONDS]);

const ALLOWED = ['ANTHROPIC_API_KEY', 'AWS_*', '*', 'API'];
const keyFileTexts = [
  '',
  'ANTHROPIC_API_KEY=sk-1',
  'ANTHROPIC_API_KEY="sk-1" # the work key',
  "ANTHROPIC_API_KEY='a#b' # note",
  'ANTHROPIC_API_KEY="open # note',
  'ANTHROPIC_API_KEY=""',
  'ANTHROPIC_API_KEY=" "',
  'ANTHROPIC_API_KEY=sk-1 # note # more',
  'ANTHROPIC_API_KEY=sk#1',
  'ANTHROPIC_API_KEY=#only a comment',
  'ANTHROPIC_API_KEY= # only a comment',
  '\uFEFFANTHROPIC_API_KEY=one\r\nAWS_REGION=eu\r\n\r\n# AWS_NO=1\r\nOTHER=x\r\n',
  'export ANTHROPIC_API_KEY = spaced \nexport\tAWS_B=2\nexportAWS_C=3\nAWS_B=3\nAWS_A=1',
  'ANTHROPIC_API_KEY=first\nANTHROPIC_API_KEY=\nANTHROPIC_API_KEY=last',
  'ANTHROPIC_API_KEY=caf\u00e9 \u{1F511} key\u2028more',
  'ANTHROPIC_API_KEY=a\u2028# b',
  'ANTHROPIC_API_KEY=a\rb',
  '1AWS=1\nAWS-X=1\nAWS_=1\nAWS=1\nAPI=v=w=\n=x\nAPI',
  'AWS_\u00e9=1\nAPI=\u0085x\u0085',
];

const listedTexts = [
  '',
  'null',
  '[]',
  '"agents"',
  '{}',
  '{"agents":{}}',
  '{"agents":[]}',
  '{"agents":[{"agent":"claude","unsupportedTarget":true},{"agent":"codex"},{"agent":"","unsupportedTarget":1},{"agent":7},null,"claude",[],{"unsupportedTarget":true}]}',
  '\uFEFF{"agents":[]}',
  '{"agents":[',
];

const adapterWith = (env: Record<string, string> | null | undefined): AgentAdapter =>
  (env === undefined ? {} : { buildEnv: () => env }) as unknown as AgentAdapter;

export default {
  'same-login': {
    call: sameLogin,
    inputs: [
      [login('a@example.com'), login('A@Example.COM')],
      [login('a@example.com', 'one'), login('a@example.com', 'two')],
      [login('a@example.com', 'one'), login('a@example.com', 'one')],
      [login('a@example.com', 'one'), login('a@example.com')],
      [login('a@example.com', 'one'), login('a@example.com', '')],
      [login('a@example.com'), login('b@example.com')],
      [login(null), login(null)],
      [login(''), login('')],
      [login(null, 'one'), login('a@example.com', 'one')],
      [login('\u0130stanbul@example.com'), login('i\u0307stanbul@example.com')],
    ],
  },
  'login-from-read': {
    call: loginFromRead,
    inputs: [[{ email: null }], [{ email: 'a@example.com', orgId: null }], [{ email: 'a@example.com', orgId: 'one' }]],
  },
  'decide-identity': { call: decideIdentity, inputs: identityInputs() },
  'identity-lists': {
    call: (accounts: AgentAccount[]) => ({
      signedIn: ids(accounts.filter(isSignedIn)),
      preferred: preferSignedIn(accounts)?.id ?? null,
      duplicates: ids(duplicateLoginRows(accounts)),
      onePerLogin: ids(oneRowPerLogin(accounts)),
      agents: [...multiAccountAgents(accounts)],
    }),
    inputs: [...lists.map((list) => [list]), [STATUSES.map((status) => account(status, { status })).reverse()]],
  },
  'order-lists': {
    call: (accounts: AgentAccount[], nowSeconds: number) => {
      const ordered = automaticOrder(accounts, nowSeconds);
      const first = firstReset(ordered, nowSeconds);
      return {
        ordered: ids(ordered),
        top: topAccountWithRoom(ordered, nowSeconds)?.id ?? null,
        next: Object.fromEntries([...ids(accounts), 'gone'].map((id) => [id, nextAccountWithRoom(ordered, id, nowSeconds)?.id ?? null])),
        first: first && { id: first.account.id, resetsAt: first.resetsAt },
        rows: accounts.map((row) => ({
          room: hasRoom(row, nowSeconds),
          nearFull: isNearFull(row, nowSeconds),
          reset: orderingReset(row, nowSeconds),
          freesAt: freesAt(row, nowSeconds),
        })),
      };
    },
    inputs: [
      ...withNow,
      [[account('near', { lastUsage: [weekly(95, 10)] }), account('below', { lastUsage: [weekly(94.9, 10)] }), account('near-unknown', { lastUsage: [undated(96)] }), account('near-passed', { lastUsage: [weekly(99, -1)] })], NOW_SECONDS],
    ],
  },
  'keep-full-windows': {
    call: keepFullWindows,
    inputs: [
      [[weekly(100, 5000)], [weekly(3, 5000)], NOW_SECONDS],
      [[weekly(100, 5000)], [weekly(3, 5600)], NOW_SECONDS],
      [[weekly(100, 5000)], [weekly(3, 5601)], NOW_SECONDS],
      [[weekly(100, 5000)], [weekly(100, 9000)], NOW_SECONDS],
      [[weekly(100, 0)], [weekly(3, 10)], NOW_SECONDS],
      [[undated(100)], [undated(4)], NOW_SECONDS],
      [[weekly(100, 5000), session(40, 10)], [session(2, 10), weekly(99, -100)], NOW_SECONDS],
      [[weekly(100, 5000), weekly(104, 6000)], [weekly(3, 5000)], NOW_SECONDS],
      [[], [weekly(3, 5000)], NOW_SECONDS],
      [[weekly(100, 5000)], [], NOW_SECONDS],
    ],
  },
  'account-move-notice': { call: accountMoveNotice, inputs: [[null], [''], ['work@example.com'], ['caf\u00e9.env']] },
  'account-move-delivery': {
    call: accountMoveDelivery,
    inputs: [true, false].flatMap((deliversSessionStartContext) =>
      [null, 'work@example.com'].flatMap((accountName) =>
        [undefined, '', 'Continue.'].map((prompt) => [{ deliversSessionStartContext, accountName, prompt }] as [Parameters<typeof accountMoveDelivery>[0]]))),
  },
  'parse-key-file': { call: parseKeyFileText, inputs: keyFileTexts.map((text): [string, string[]] => [text, ALLOWED]) },
  'read-key-file': {
    call: readKeyFile,
    files: { '/keys/work.env': 'export API=1\nB=2\n', '/keys/none.env': 'B=2\n' },
    inputs: [['/keys/work.env', ['API']], ['/keys/none.env', ['API']], ['/keys/gone.env', ['API']], ['/keys', ['API']]] as Array<[string, string[]]>,
  },
  'read-listed-agents': {
    call: (text: string | null) => {
      const files = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;
      files.delete('/config/accounts-listed.json');
      if (text !== null) files.set('/config/accounts-listed.json', Buffer.from(text));
      return readListedAgentsFile('/config/accounts-listed.json');
    },
    files: {},
    inputs: [[null], ...listedTexts.map((text) => [text])],
  },
  'listed-agents-path-win32': { call: listedAgentsPath, platform: 'win32', inputs: [['C:\\Users\\dev\\config\\'], ['C:/Users/dev']] },
  'listed-agents-path-linux': { call: listedAgentsPath, platform: 'linux', inputs: [['/home/dev/.config/kangentic']] },
  'build-session-env': {
    call: (adapterEnv: Record<string, string> | null | undefined, accountEnv: Record<string, string> | null) =>
      buildSessionEnv(adapterWith(adapterEnv), { account: accountEnv && { env: accountEnv } } as unknown as SpawnCommandOptions),
    inputs: [
      [undefined, null],
      [null, {}],
      [{}, null],
      [{ A: '1' }, null],
      [{ A: '1' }, {}],
      [undefined, { HOME: 'x' }],
      [{ A: '1', HOME: 'y', B: '2' }, { C: '3', HOME: 'x' }],
    ],
  },
};
