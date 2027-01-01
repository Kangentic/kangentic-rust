import crypto from 'node:crypto';
import { mock } from 'node:test';
import type { AgentAdapter } from '../../../../../src/main/agent/agent-adapter';
import { stopBackgroundSessionOnAccount } from '../../../../../src/main/accounts/account-background-stop';
import { accountsReporter, reasonOf, sendableFacts, sendableTags, type AccountProblemFacts, type AccountProblemTags } from '../../../../../src/main/accounts/account-report';
import {
  AccountService,
  conversationAccountOf,
  noteLaunchNotSignedIn,
  resolveBackgroundRunAccount,
  resolveSpawnAccount,
  resumeAccountMatch,
  setAccountService,
  type SpawnResume,
} from '../../../../../src/main/accounts/account-service';
import {
  EmptyUsageReadError,
  IdentityReadError,
  PlanCheckError,
  UnreadableUsageError,
  type AccountIdentity,
  type EmptyUsageReadReason,
  type SharedEntry,
} from '../../../../../src/main/accounts/account-support';
import { resetInheritedAccountHomes } from '../../../../../src/main/accounts/inherited-home-env';
import { PATHS } from '../../../../../src/main/config/paths';
import { getGlobalDb, resetGlobalDb } from '../../../../../src/main/db/database';
import { AgentAccountRepository } from '../../../../../src/main/db/repositories/agent-account-repository';
import type { ListedAgent } from '../../../../../src/shared/agent/agent-accounts';
import type { RateLimitWindow } from '../../../../../src/shared/types';
import { NOW_SECONDS, session, undated, weekly } from './samples';
import { Outside, scripts, settle, type Choices } from './script';

/** What the rest of the app is and answers. `tests/recordings/service.rs` has the same. */
interface World {
  config: { orderMode: 'automatic' | 'manual'; autoSwitchAtLimit: boolean };
  environment: Record<string, string>;
  /** The CLI of each agent, or null. */
  cliPaths: Record<string, string | null>;
  /** The agents whose CLI runs where the homes do not reach. */
  remote: string[];
  listed: ListedAgent[] | null;
  saves: boolean;
  version: string | null;
  gap: 'yes' | 'no' | 'unknown';
  moved: number;
  unfocused: boolean;
  /** The home a background session stops in. */
  stopsIn: string | null;
  lockFails: boolean;
  /** What a CLI or a home answers, by call, agent and home: `identify claude own`. */
  says: Record<string, unknown>;
}

interface Failure {
  error: string;
  run?: { kind: string; exitCode: number | null };
  output?: { shape: string; length: string };
  cacheAge?: string;
  keys?: string;
  cause?: true;
}

type Step =
  | { call: string; values: unknown[] }
  | { set: Partial<World> }
  | { says: Record<string, unknown> }
  /** In seconds. */
  | { wait: number }
  | { write: string; text: string }
  | { remove: string }
  | { hold: string }
  | { release: string }
  | { fail: string };

const HOMES: Record<string, string> = { claude: '/home/dev/.claude', codex: '/home/dev/.codex', bare: '/home/dev/.bare' };
const FILES = {
  '/home/dev/.claude/settings.json': '{"theme":"dark"}\n',
  '/home/dev/.claude/notes.md': 'notes\n',
  '/home/dev/.claude/state.json': '{"a":1}\n',
};
const NOW = new Date(NOW_SECONDS * 1000).toISOString();

const world = (): World => ({
  config: { orderMode: 'automatic', autoSwitchAtLimit: true },
  environment: {},
  cliPaths: { claude: '/bin/claude', codex: '/bin/codex', bare: '/bin/bare', keys: '/bin/keys', plain: '/bin/plain' },
  remote: [],
  listed: null,
  saves: true,
  version: '2.1.319 (Claude Code)',
  gap: 'no',
  moved: 0,
  unfocused: false,
  stopsIn: null,
  lockFails: false,
  says: {},
});

const homeName = (folder: string | null): string => folder?.split('/').pop() ?? 'own';

function failureOf(failure: Failure): Error {
  const detail = { ...failure, runFailure: failure.run, cause: failure.cause ? new TypeError('the cause') : undefined } as never;
  if (failure.error === 'identity-run-failed') return new IdentityReadError('run-failed', detail);
  if (failure.error === 'identity-unreadable') return new IdentityReadError('unreadable', detail);
  if (failure.error === 'usage-unreadable') return new UnreadableUsageError(failure.keys ?? '');
  if (failure.error === 'plan') return new PlanCheckError();
  return new EmptyUsageReadError(failure.error as EmptyUsageReadReason, detail);
}

function adaptersOf(facts: World, outside: Outside): AgentAdapter[] {
  const ask = (agent: string, name: string, usual: unknown) => (cliPath: string, folder: string | null): Promise<unknown> =>
    outside.later(name, [agent, cliPath, homeName(folder)], () => {
      const answer = facts.says[`${name} ${agent} ${homeName(folder)}`] ?? usual;
      if (answer && typeof answer === 'object' && 'error' in answer) throw failureOf(answer as Failure);
      return answer;
    });
  const home = (agent: string) => (folder: string | null): Promise<unknown> =>
    outside.later('home', [agent, homeName(folder)], () => facts.says[`home ${agent} ${homeName(folder)}`] ?? null);
  const folder = (agent: string, more: object): object => {
    const variable = `${agent.toUpperCase()}_HOME`;
    return {
      kind: 'folder',
      overridingCredentialEnvVars: [`${agent.toUpperCase()}_KEY`, `${agent.toUpperCase()}_TOKEN`],
      accountEnv: (accountFolder: string, defaultHome: string) => ({ [variable]: accountFolder, [`${variable}_FROM`]: defaultHome }),
      homeEnvVars: [variable],
      defaultHome: () => HOMES[agent],
      loginArgs: ['login'],
      sharedEntries: [],
      identify: ask(agent, 'identify', { signedIn: false, email: null, plan: null, hasSubscription: null }),
      ...more,
    };
  };
  const entries: SharedEntry[] = [
    { name: 'settings.json', how: 'copy-file', required: true, reportReplaced: true },
    { name: 'projects', how: 'own-dir' },
    { name: 'notes.md', how: 'text', text: (from) => `@${from}/notes.md\n` },
    {
      name: 'state.json',
      how: 'derive-json',
      derive: (source, current) => ({ ...current, ...source }),
      lock: async (_target: string, work: () => Promise<void> | void) => {
        if (facts.lockFails) throw new Error('lock failed');
        await work();
      },
    },
  ];
  const adapters = [
    {
      name: 'claude',
      reportsRateLimits: true,
      accounts: folder('claude', {
        builtinHome: () => HOMES.claude,
        sharedEntries: entries,
        homeLoginsKeptApart: true,
        usageWindows: [{ id: 'five-hour', label: '5h session', iconKind: 'session' }, { id: 'seven-day', label: '7d weekly', iconKind: 'period' }],
        loginEmailArgs: (email: string) => ['--email', email],
        readIdleUsage: ask('claude', 'usage', null),
        checkPlan: ask('claude', 'plan', { outcome: 'answered' }),
        readHomeIdentity: home('claude'),
        carryConversation: (input: SpawnResume & { defaultHome: string; toHome: string; homes: string[] }) =>
          outside.later('carry', [input.agentSessionId, input.cwd, input.defaultHome, input.toHome, input.homes], () => undefined),
      }),
    },
    {
      name: 'codex',
      accounts: folder('codex', {
        accountDataSubfolder: '.codex', loginIsInteractive: true, conversationsStayOnAccount: true, unproven: true,
        readIdleUsage: ask('codex', 'usage', null),
      }),
    },
    { name: 'plain', reportsRateLimits: true },
    { name: 'bare', accounts: folder('bare', { checkPlan: ask('bare', 'plan', { outcome: 'answered' }), readHomeIdentity: home('bare') }) },
    { name: 'keys', accounts: { kind: 'key-file', overridingCredentialEnvVars: [], keyEnvVars: ['API_*', 'OTHER_KEY'], envFileVar: 'ENV_FILE' } },
  ];
  return adapters as unknown as AgentAdapter[];
}

type Stored = ReturnType<AgentAccountRepository['list']>[number];

/** Drives one service with the steps. Its rows are in a database, and its folders on a disk, both in memory. */
export async function runService(sql: string, start: Partial<World>, steps: Step[]): Promise<unknown[]> {
  const memory = (globalThis as unknown as { portRecordFiles: { files: Map<string, Buffer> } }).portRecordFiles.files;
  const outside = new Outside();
  const facts: World = { ...world(), ...start, says: { ...start.says } };
  let reports: unknown[] = [];
  let sent = new Set<string>();
  const marked = new WeakSet<object>();
  const once = (key: string, report: unknown): void => {
    if (!sent.has(key)) reports.push(report);
    sent.add(key);
  };
  // What makes the ids of rows is not this one, which only names a file that is being written.
  const makeId = crypto.randomUUID;
  crypto.randomUUID = () => '0-0-0-0-0';
  const report = accountsReporter.report;
  Object.assign(accountsReporter, {
    report: (error: Error, options: { tags: { stage: string } }) => {
      if (marked.has(error)) return;
      marked.add(error);
      once(`failure ${options.tags.stage} ${error.name}`, ['failure', options.tags.stage, error.name]);
    },
  });
  mock.timers.reset();
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW_SECONDS * 1000 });
  try {
    Object.defineProperty(PATHS, 'globalDb', { value: ':memory:', configurable: true });
    resetInheritedAccountHomes();
    resetGlobalDb();
    getGlobalDb().exec(sql);
    const repository = new AgentAccountRepository();
    const adapters = adaptersOf(facts, outside);
    const service = new AccountService({
      repository,
      getAdapter: (agent) => adapters.find((adapter) => adapter.name === agent),
      listAdapters: () => adapters,
      configDir: '/config',
      readConfig: () => facts.config,
      writeConfig: (next) => { outside.told.push(['writeConfig', next]); facts.config = next; },
      resolveCliPath: (agent) => outside.later('cliPath', [agent], () => facts.cliPaths[agent] ?? null),
      listCliPath: (agent) => outside.later('listedCliPath', [agent], () => facts.cliPaths[agent] ?? null),
      resolveCliVersion: (agent) => outside.later('cliVersion', [agent], () => facts.version),
      usesRemoteTarget: (agent, known) => outside.later('remote', [agent, known ?? null], () => facts.remote.includes(agent)),
      onRefused: (accountId) => outside.now('onRefused', [accountId], () => undefined),
      onChanged: () => outside.now('onChanged', [], () => undefined),
      readListedAgents: () => { outside.told.push(['readListed']); return facts.listed; },
      saveListedAgents: (agents) => { outside.told.push(['saveListed', agents]); return facts.saves; },
      environment: () => facts.environment,
      reportProblem: (problem, agent, known: AccountProblemFacts = {}, error?: unknown, tags: AccountProblemTags = {}) => {
        if (error instanceof Error) marked.add(error);
        once(`${problem} ${agent} ${reasonOf(known)}`, [problem, agent, sendableFacts(known), error instanceof Error ? error.name : null, sendableTags(tags)]);
      },
      countProblem: (problem, agent, reason) => { reports.push(['count', problem, agent, reason]); },
      hostSchedulingGap: { mark: () => ({ tail: null, seen: 0 }), since: () => { outside.told.push(['gapSince']); return facts.gap; } },
      readBeforeRanking: (accounts) => outside.later('readBeforeRanking', accounts.map((account) => account.id), () => undefined),
      repointSessions: (from, to) => outside.now('repoint', [from, to], () => facts.moved),
      appUnfocusedSince: (since) => { outside.told.push(['unfocusedSince', since]); return facts.unfocused; },
    });
    setAccountService(service);
    const methods: Record<string, (...values: never[]) => unknown> = {
      refreshFolder: (accountId: string) => service.refreshFolder(repository.getById(accountId)!),
      resolveSpawnAccount,
      resolveBackgroundRunAccount,
      noteLaunchNotSignedIn: (words: string, accountId: string | null) => noteLaunchNotSignedIn(words, accountId),
      stopService: () => setAccountService(null),
      stopBackgroundSession: (agent: string, accountId: string | null) => stopBackgroundSessionOnAccount({
        name: agent,
        stopBackgroundSession: ({ env }: { env?: Record<string, string> }) =>
          outside.later('stop', [env ?? null], () => facts.stopsIn !== null && facts.stopsIn === homeName(env ? Object.values(env)[0] : null)),
      } as unknown as AgentAdapter, { agentSessionId: 'talk', cliPath: '/bin/agent' }, accountId),
    };
    const stored = (): Map<string, string> => new Map(repository.list().map((account: Stored) => [account.id, JSON.stringify({
      ...account, picked: repository.pickedFor(account.agent) === account.id, source: repository.usageSourceOf(account.id),
    })]));
    let before = stored();
    let names = '{}';
    const steady: unknown[] = [];
    for (const step of steps) {
      if ('call' in step) {
        const method = methods[step.call] ?? (service as unknown as Record<string, (...values: never[]) => unknown>)[step.call].bind(service);
        outside.answer(async () => {
          const answer = await method(...(step.values.map((value) => (value === 'undefined' ? undefined : value)) as never[]));
          return Array.isArray(answer) ? answer.map((member) => member ?? null) : answer;
        });
      } else if ('set' in step) Object.assign(facts, step.set);
      else if ('says' in step) Object.assign(facts.says, step.says);
      else if ('write' in step) memory.set(step.write, Buffer.from(step.text));
      else if ('remove' in step) memory.delete(step.remove);
      else if ('hold' in step) outside.hold(step.hold);
      else if ('release' in step) outside.release(step.release);
      else if ('fail' in step) outside.fail(step.fail);
      else mock.timers.tick(step.wait * 1000);
      await settle();
      const after = stored();
      const removed = JSON.stringify(repository.removedNames());
      steady.push({
        ...outside.take(),
        reports,
        rows: [...after].filter(([id, row]) => before.get(id) !== row).map(([, row]) => JSON.parse(row)),
        gone: [...before.keys()].filter((id) => !after.has(id)),
        ...(removed === names ? {} : { removed: JSON.parse(removed) }),
      });
      before = after;
      names = removed;
      reports = [];
      sent = new Set();
    }
    return steady;
  } finally {
    setAccountService(null);
    crypto.randomUUID = makeId;
    Object.assign(accountsReporter, { report });
  }
}

type Columns = Record<string, string | number | null>;
export type Script = [string, Partial<World>, Step[]];

const literal = (value: string | number | null): string => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${value.replaceAll("'", "''")}'`);

/** The rows in their order. Each is a folder account of Claude's with an email of its own, unless it says otherwise. */
export function list(...rows: Array<[string, Columns?]>): string {
  const inserts = rows.map(([id, more], index) => {
    const agent = more?.agent ?? 'claude';
    const own = more?.kind === undefined || more.kind === 'folder' ? { folder_path: `/config/accounts/${agent}/${id}` } : {};
    const columns: Columns = { id, agent, kind: 'folder', email: `${id}@example.com`, status: 'ok', position: index + 1, created_at: 't', ...own, ...more };
    return `INSERT INTO agent_accounts (${Object.keys(columns).join(', ')}) VALUES (${Object.values(columns).map(literal).join(', ')});`;
  });
  return ['DELETE FROM agent_accounts;', ...inserts].join('\n');
}

/** The id of the nth row the service adds. */
const id = (count: number): string => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;
export const call = (name: string, ...values: unknown[]): Step => ({ call: name, values });
export const says = (of: string, what: unknown): Step => ({ says: { [of]: what } });
const signedIn = (name: string, more: Partial<AccountIdentity> = {}): AccountIdentity => ({ signedIn: true, email: `${name}@example.com`, plan: 'max', hasSubscription: true, ...more });
const holds = (name: string, orgId: string | null = null): unknown => ({ email: `${name}@example.com`, orgId });
const SIGNED_OUT: AccountIdentity = { signedIn: false, email: null, plan: null, hasSubscription: null };
export const OWN: Columns = { kind: 'default' };
const HIDDEN: Columns = { ...OWN, hidden_at: '2026-01-02T00:00:00.000Z' };
const usageOf = (...windows: RateLimitWindow[]): Columns => ({ last_usage_json: JSON.stringify(windows), last_usage_at: 't' });
const PAIR = list(['own', OWN], ['two']);
const THREE = list(['own', OWN], ['two'], ['three']);
const refresh = (name: string): Step => call('refreshIdentity', name);
export const usage = (name: string): Step => call('refreshUsage', name);
const timeout = { kind: 'timeout', exitCode: null };
const spawn = (agent = 'claude', ...more: unknown[]): Step => call('resolveForSpawn', agent, ...more);
const RESUME = { agentSessionId: 'talk', cwd: '/repo' };
/** The own home of the agent, with a login the row names. */
const answersOf = (name: string, login: string, more: Partial<AccountIdentity> = {}): Record<string, unknown> => ({ [`identify claude ${name}`]: signedIn(login, more), [`home claude ${name}`]: holds(login) });
const both = (name: string, login: string, more: Partial<AccountIdentity> = {}): Step => ({ says: answersOf(name, login, more) });
/** Each home holds the login its row names. */
const IN_STEP = { ...answersOf('own', 'own'), ...answersOf('two', 'two'), ...answersOf('three', 'three') };
export const inStep = (all: Script[]): Script[] => all.map(([rows, start, steps]) => [rows, { ...start, says: IN_STEP }, steps]);

const signInScripts: Script[] = [
  // One read, in every shape.
  ...[
    SIGNED_OUT, signedIn('two'), signedIn('two', { hasSubscription: false }), signedIn('two', { hasSubscription: null, plan: null, orgId: 'org' }), signedIn('', { email: null }), signedIn('', { email: '' }),
    signedIn('new'), signedIn('own'), signedIn('two', { email: 'TWO@example.com', orgId: null }),
  ].flatMap((answer): Script[] => [
    [PAIR, {}, [says('identify claude two', answer), refresh('two'), refresh('two')]],
    [list(['own', OWN], ['two', { status: 'replaced', org_id: 'org', plan: 'pro' }]), {}, [says('identify claude two', answer), refresh('two')]],
    [list(['two', { ...HIDDEN, email: null }], ['own', { status: 'signed-out' }]), {}, [says('identify claude own', answer), refresh('two')]],
  ]),
  [PAIR, { cliPaths: { claude: null } }, [refresh('two'), refresh('gone'), usage('two'), call('loginCommand', 'two'), call('checkPlan', 'two')]],
  [PAIR, { remote: ['claude'] }, [refresh('two'), refresh('own'), usage('two'), usage('own'), call('loginCommand', 'two'), call('loginCommand', 'own'), call('checkHomeIdentity', 'own'), call('checkPlan', 'two'), call('checkPlan', 'own')]],
  [PAIR, {}, [{ fail: 'remote' }, refresh('two'), { fail: 'cliPath' }, refresh('two'), { fail: 'identify' }, refresh('two'), { fail: 'onChanged' }, refresh('two')]],
  // Reads with no answer.
  [PAIR, {}, [says('identify claude two', { error: 'identity-run-failed', run: { kind: 'exit_code', exitCode: 3 }, cause: true }), refresh('two'), refresh('two'), refresh('two'), says('identify claude two', signedIn('two')), refresh('two'), says('identify claude two', { error: 'identity-run-failed' }), refresh('two'), refresh('two')]],
  ...[256, -1, null, 0, 255].map((exitCode): Script => [PAIR, { version: exitCode === 0 ? null : 'odd' }, [says('identify claude two', { error: 'identity-run-failed', run: { kind: 'exit_code', exitCode } }), refresh('two'), refresh('two')]]),
  ...(['yes', 'no', 'unknown'] as const).map((gap): Script => [PAIR, { gap }, [says('identify claude two', { error: 'identity-run-failed', run: timeout }), refresh('two'), { wait: 0.5 }, { wait: 0.5 }, refresh('two'), { wait: 1 }, refresh('two'), { wait: 1 }, { set: { gap: 'no' } }, refresh('two'), { wait: 1 }]]),
  [PAIR, {}, [says('identify claude two', { error: 'identity-unreadable', output: { shape: 'leading_text', length: '<100' } }), refresh('two'), { fail: 'cliVersion' }, refresh('two'), says('identify claude two', { error: 'identity-run-failed' }), refresh('two'), says('identify claude two', { error: 'identity-unreadable' }), refresh('two'), says('identify claude two', { error: 'identity-run-failed' }), refresh('two'), refresh('two')]],
  // Two reads at once are one failure.
  [PAIR, {}, [says('identify claude two', { error: 'identity-run-failed' }), { hold: 'identify' }, refresh('two'), refresh('two'), { release: 'identify' }, { release: 'identify' }, refresh('two'), { release: 'identify' }]],
  [THREE, {}, [says('identify claude two', { error: 'identity-run-failed' }), says('identify claude three', { error: 'identity-run-failed' }), refresh('two'), refresh('three'), refresh('two'), refresh('three')]],
  // The folder of an account.
  [PAIR, {}, [call('refreshFolder', 'own'), call('refreshFolder', 'two'), { write: '/config/accounts/claude/two/settings.json', text: '{"theme":"mine"}\n' }, call('refreshFolder', 'two'), { write: '/config/accounts/claude/two/notes.md', text: 'my own\n' }, call('refreshFolder', 'two')]],
  [PAIR, { environment: { CLAUDE_HOME: '/home/dev/.claude' } }, [{ write: '/config/accounts/claude/two/projects', text: 'a file' }, call('refreshFolder', 'two'), { remove: '/config/accounts/claude/two/projects' }, says('identify claude two', signedIn('two')), refresh('two')]],
  [PAIR, {}, [{ remove: '/home/dev/.claude/settings.json' }, { write: '/home/dev/.claude/settings.json/a', text: '' }, call('refreshFolder', 'two'), says('identify claude two', signedIn('two')), refresh('two'), spawn(), spawn('claude', 'two'), { remove: '/home/dev/.claude/settings.json/a' }, refresh('two'), call('refreshFolder', 'two')]],
  [list(['own', OWN], ['two', { status: 'replaced' }]), {}, [{ remove: '/home/dev/.claude/settings.json' }, { write: '/home/dev/.claude/settings.json/a', text: '' }, call('refreshFolder', 'two')]],
  [PAIR, { lockFails: true }, [call('refreshFolder', 'two'), refresh('two'), spawn('claude', 'two'), spawn(), call('createFolderAccount', 'claude')]],
  // A folder that overlaps the home is refused, and only that account loses its turn.
  [list(['own', OWN], ['two', { folder_path: '/home/dev/.claude' }], ['three']), {}, [call('refreshFolder', 'two'), refresh('two'), spawn(), spawn('claude', 'two'), call('reorder', 'claude', ['two', 'three', 'own']), spawn()]],
  [list(['own', { ...OWN, status: 'signed-out' }], ['two', { folder_path: '/home/dev/.claude' }]), {}, [spawn(), call('resolveBackgroundRunAccount', 'claude', '/bin/claude')]],
  // A row that goes while its home is read.
  ...[signedIn('two'), signedIn('new'), signedIn('own'), SIGNED_OUT, { error: 'identity-run-failed' }].map((answer): Script => [THREE, {}, [says('identify claude two', answer), { hold: 'identify' }, refresh('two'), call('remove', 'two'), { release: 'identify' }]]),
];

/** A home that took a login another row lists. */
const changeScripts: Script[] = [
  ...[true, false].flatMap((unfocused) => [holds('two'), holds('other'), null].map((listedHome): Script => [THREE, { unfocused, moved: 1 }, [
    both('own', 'own'), refresh('own'), { wait: 360 }, both('own', 'two'), says('home claude two', listedHome), refresh('own'), refresh('own'), call('checkHomeIdentity', 'own'), { wait: 61 }, call('checkHomeIdentity', 'own'),
    both('three', 'three'), call('checkHomeIdentity', 'three'), both('three', 'two'), refresh('three'), { wait: 3600 }, both('own', 'own'), call('checkHomeIdentity', 'own'),
  ]])),
  ...[0, 299, 300, 3599, 3600, 21_599, 21_600].map((seconds, index): Script => [PAIR, { moved: index }, [both('own', 'own'), refresh('own'), { wait: seconds }, both('own', 'two'), refresh('own')]]),
  // The app's own sign-in, and another agent's.
  [THREE, { unfocused: true }, [both('own', 'own'), both('two', 'two'), refresh('own'), both('own', 'two'), call('completeLogin', 'own'), both('own', 'own'), call('completeLogin', 'own'), both('own', 'two'), refresh('own')]],
  [THREE, { unfocused: true }, [both('two', 'two'), both('own', 'own'), refresh('own'), call('completeLogin', 'gone'), call('completeLogin', 'three'), both('own', 'two'), refresh('own')]],
  [PAIR, { unfocused: true }, [both('two', 'two'), both('own', 'two'), refresh('own')]],
  [PAIR, { environment: { CLAUDE_HOME: '/other' } }, [{ fail: 'repoint' }, both('own', 'two'), refresh('own'), refresh('own')]],
  [list(['own', { ...OWN, agent: 'bare' }], ['two', { agent: 'bare' }]), { unfocused: true }, [says('identify bare own', signedIn('own')), refresh('own'), says('home bare two', holds('two')), says('identify bare own', signedIn('two')), refresh('own')]],
  // A login no row names.
  [PAIR, { moved: 2 }, [both('own', 'new', { orgId: 'org' }), refresh('own'), both('own', 'own'), refresh('own'), spawn()]],
  [PAIR, { lockFails: true }, [both('two', 'new'), { set: { lockFails: true } }, both('own', 'new'), refresh('own')]],
  [list(['own', OWN]), {}, [both('own', 'new'), refresh('own')]],
  [list(['own', { ...OWN, refused_at: 'r', refused_text: 'No plan' }]), {}, [both('own', 'own'), refresh('own'), both('own', 'new'), refresh('own')]],
  [list(['own', { ...OWN, org_id: 'one' }], ['two', { email: 'own@example.com', org_id: 'two' }]), {}, [both('own', 'own', { orgId: 'one' }), refresh('own'), both('own', 'own', { orgId: 'two' }), refresh('own'), both('own', 'own', { orgId: 'three' }), refresh('own')]],
  // Two reads that overlap decide one after the other.
  [PAIR, {}, [both('own', 'new'), { hold: 'identify' }, refresh('own'), refresh('own'), { release: 'identify' }, { release: 'identify' }]],
  // A set-aside or signed-out row names the login already.
  ...(['replaced', 'signed-out', 'no-subscription', 'link-failed', 'not-found'] as const).flatMap((status): Script[] => [
    [list(['own', OWN], ['two', { status, refused_at: 'r', refused_text: 'No plan' }], ['three']), {}, [both('own', 'two'), refresh('own'), both('two', 'two'), refresh('two'), refresh('own')]],
    [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two', { status }]), {}, [both('own', 'two'), spawn(), spawn(), { wait: 59 }, spawn(), { wait: 1 }, spawn()]],
    [list(['own', HIDDEN], ['two', { status }]), {}, [both('own', 'two'), call('checkHomeIdentity', 'own'), refresh('own')]],
    [list(['own', { ...OWN, email: null, status }], ['two']), {}, [both('own', 'two'), refresh('own'), both('own', 'own'), refresh('own')]],
  ]),
  // The question about a set-aside row is asked once for a while.
  [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two', { status: 'signed-out' }], ['three', { status: 'signed-out' }]), {}, [
    says('home claude own', holds('two')), says('identify claude own', { error: 'identity-run-failed' }), { hold: 'identify' }, spawn(), spawn(), { release: 'identify' }, { release: 'identify' }, { release: 'identify' }, spawn(), { wait: 59 }, call('checkHomeIdentity', 'own'),
    says('home claude own', holds('three')), call('checkHomeIdentity', 'own'), { release: 'identify' }, { wait: 60 }, call('checkHomeIdentity', 'own'), { release: 'identify' }, call('remove', 'two'),
  ]],
  [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two', { status: 'signed-out' }]), {}, [both('own', 'two'), { fail: 'identify' }, spawn(), { fail: 'identify' }, call('checkHomeIdentity', 'own'), spawn()]],
  [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two', { status: 'signed-out' }]), {}, [
    both('own', 'two'), says('identify claude own', { error: 'identity-run-failed' }), call('checkHomeIdentity', 'own'), call('checkHomeIdentity', 'own'), call('remove', 'own'), call('checkHomeIdentity', 'own'),
  ]],
  // A removed own login.
  [list(['own', HIDDEN], ['two']), {}, [both('own', 'own'), call('checkHomeIdentity', 'own'), refresh('own'), both('own', 'two'), refresh('own'), both('own', 'new'), refresh('own')]],
  [list(['own', HIDDEN], ['two']), {}, [both('own', 'new'), call('checkHomeIdentity', 'own')]],
  [list(['own', HIDDEN], ['two'], ['three', { email: null }]), {}, [both('two', 'own'), refresh('two'), both('three', 'own'), refresh('three')]],
  // A list that names one login twice.
  [list(['own', OWN], ['two', { email: 'OWN@example.com' }], ['three', { email: 'own@example.com', status: 'signed-out' }]), {}, [call('reconcileDuplicateLogins', 'claude'), call('reconcileDuplicateLogins', 'claude'), call('reconcileDuplicateLogins', 'codex')]],
  // Two questions about one set-aside row, the second asked before the first is answered.
  ...['two', 'new', 'own'].map((login): Script => [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two', { status: 'signed-out' }], ['three', { status: 'signed-out' }]), {}, [
    { hold: 'identify' }, says('home claude own', holds('two')), call('checkHomeIdentity', 'own'), says('home claude own', holds('three')), call('checkHomeIdentity', 'own'), says('identify claude own', login === 'own' ? { error: 'identity-run-failed' } : signedIn(login)),
    { release: 'identify' }, call('checkHomeIdentity', 'own'), { release: 'identify' }, { release: 'identify' }, call('checkHomeIdentity', 'own'), { release: 'identify' },
  ]]),
];

const addAccount = call('createFolderAccount', 'claude');
const loginScripts: Script[] = [
  [list(), {}, [addAccount, addAccount, call('nextFolderPath', 'claude'), call('nextFolderPath', 'codex'), call('createFolderAccount', 'keys'), call('createFolderAccount', 'plain'), call('createFolderAccount', 'codex')]],
  // The first sign-in of a new row, for every state of the row that names the login already.
  ...([null, 'ok', 'signed-out', 'replaced', 'no-subscription', 'link-failed'] as const).flatMap((status) => ([OWN, HIDDEN, { kind: 'folder' }] as Columns[]).map((named): Script => [
    list(['own', { ...(named.kind === 'folder' ? OWN : named), ...(named.kind !== 'folder' && status ? { status, refused_at: 'r' } : {}) }], ...(named.kind === 'folder' && status ? [['two', { status }] as [string, Columns]] : [])),
    {},
    [addAccount, call('loginCommand', id(1)), both('2', named.kind === 'folder' ? 'two' : status ? 'own' : 'new'), call('completeLogin', id(1)), call('remove', id(1))],
  ])),
  [PAIR, {}, [addAccount, call('completeLogin', id(1)), says('identify claude two', SIGNED_OUT), call('completeLogin', 'two'), call('completeLogin', 'own')]],
  [list(['own', HIDDEN]), {}, [addAccount, call('completeLogin', id(1)), call('ordered', 'claude')]],
  // The own home holds the login before its row names it.
  ...[signedIn('new'), signedIn('other'), SIGNED_OUT, { error: 'identity-run-failed' }].flatMap((own): Script[] => (['ok', 'replaced', 'signed-out'] as const).map((status): Script => [
    list(['own', { ...HIDDEN, email: null, status }], ['two']), {}, [says('home claude own', holds('new')), says('identify claude own', own), addAccount, both('2', 'new'), call('completeLogin', id(1))],
  ])),
  [list(['own', { ...OWN, email: null }]), {}, [says('home claude own', holds('other')), addAccount, both('2', 'new'), call('completeLogin', id(1))]],
  // A closing read with no answer, and one that comes while another ran.
  [PAIR, {}, [addAccount, both('2', 'two'), says('identify claude 2', { error: 'identity-run-failed' }), call('completeLogin', id(1)), both('2', 'two'), call('checkHomeIdentity', id(1)), says('identify claude 2', SIGNED_OUT), call('completeLogin', id(1))]],
  [list(['own', OWN], ['two', { status: 'signed-out' }]), {}, [addAccount, both('2', 'two'), { hold: 'identify' }, call('completeLogin', id(1)), refresh(id(1)), { release: 'identify' }, { release: 'identify' }]],
  [list(['own', OWN], ['two', { status: 'signed-out' }]), {}, [addAccount, both('2', 'two'), refresh(id(1)), call('checkHomeIdentity', id(1)), call('completeLogin', id(1))]],
  [list(['own', OWN], ['two', { status: 'signed-out' }], ['three', { email: 'two@example.com' }]), {}, [addAccount, both('2', 'two'), call('completeLogin', id(1))]],
  // The row that names the login keeps its organization, and a row that never signed in goes like a new one.
  [list(['own', OWN], ['two', { status: 'signed-out', org_id: 'org' }]), {}, [addAccount, both('2', 'two'), call('completeLogin', id(1))]],
  ...['two', 'new'].flatMap((login) => ['ok', 'signed-out'].map((status): Script => [list(['own', OWN], ['two'], ['three', { email: null, status }]), {}, [both('three', login), call('completeLogin', 'three')]])),
  // Signing in a row again.
  [PAIR, {}, [both('two', 'own'), call('completeLogin', 'two'), says('home claude two', null), call('completeLogin', 'two'), both('two', 'two'), call('completeLogin', 'two')]],
  [list(['own', { ...OWN, email: null, status: 'replaced' }], ['two']), {}, [both('own', 'two'), call('completeLogin', 'own')]],
  [list(['own', OWN], ['two', { folder_path: null }], ['three', { email: null }], ['six', { agent: 'codex' }], ['key', { agent: 'keys', kind: 'key-file' }], ['odd', { agent: 'plain' }]), {}, ['own', 'two', 'three', 'six', 'key', 'odd', 'gone'].map((name) => call('loginCommand', name))],
  // Files of keys.
  [list(['two']), {}, [
    call('addKeyFileAccount', 'claude', '/keys/a.env'), call('addKeyFileAccount', 'keys', '/keys/a.env'), { write: '/keys/a.env', text: 'API_ONE=1\nNOT=2\nOTHER_KEY=x\n' }, call('addKeyFileAccount', 'keys', '/keys'), call('addKeyFileAccount', 'keys', '/keys/../keys/a.env'), call('addKeyFileAccount', 'keys', '/keys/a.env'),
    { write: '/keys/b.env', text: 'NOT=2\n' }, call('addKeyFileAccount', 'keys', '/keys/b.env'), spawn('keys', id(1)), spawn('keys'), call('remove', id(2)), spawn('keys'), call('envsForBackgroundStop', 'keys', null), { remove: '/keys/a.env' }, spawn('keys'), call('envsForBackgroundStop', 'keys', id(1)), refresh(id(1)), call('checkHomeIdentity', id(1)), usage(id(1)), call('completeLogin', id(1)),
  ]],
  // A sign-in whose read is skipped, and one whose row goes while it is read.
  [PAIR, {}, [addAccount, { set: { cliPaths: { claude: null } } }, call('completeLogin', id(1)), call('completeLogin', 'two')]],
  [PAIR, {}, [addAccount, { set: { remote: ['claude'] } }, call('completeLogin', id(1))]],
  ...['new', 'two'].map((login): Script => [PAIR, {}, [addAccount, both('2', login), { hold: 'identify' }, call('completeLogin', id(1)), call('remove', id(1)), { release: 'identify' }]]),
  // A sign-in that is typed starts in the home it signs in.
  [list(['own', { ...OWN, agent: 'codex' }], ['six', { agent: 'codex' }]), {}, [call('loginCommand', 'own'), call('loginCommand', 'six')]],
];

const planOf = (answer: unknown): Step => says('plan claude two', answer);
const REFUSED = { outcome: 'refused', text: 'No plan.' };
const planScripts: Script[] = inStep([
  [THREE, {}, [{ hold: 'plan' }, call('notePlanRefused', 'two', ' account_on_hold '), call('notePlanRefused', 'two', 'account_on_hold'), call('ordered', 'claude'), call('switchTo', 'two'), planOf(REFUSED), { release: 'plan' }, both('two', 'two'), refresh('two'), planOf({ outcome: 'answered' }), call('checkPlan', 'two'), { release: 'plan' }]],
  [PAIR, {}, [planOf({ error: 'plan' }), call('notePlanRefused', 'two', 'a_b'), call('checkPlan', 'two'), planOf({ outcome: 'refused', text: null }), call('checkPlan', 'two'), planOf({ outcome: 'refused', text: 'Later words.' }), call('checkPlan', 'two')]],
  [PAIR, {}, [{ fail: 'onRefused' }, { hold: 'plan' }, call('notePlanRefused', 'two', 'x'), { fail: 'plan' }, call('checkPlanWhenInDoubt', 'two', 'failed-run'), { release: 'plan' }]],
  [PAIR, {}, [{ fail: 'plan' }, call('checkPlanWhenInDoubt', 'two', 'failed-run'), call('checkPlanWhenInDoubt', 'two', 'failed-run'), { wait: 899 }, call('checkPlanWhenInDoubt', 'two', 'stale-usage'), { fail: 'plan' }, { wait: 1 }, call('checkPlanWhenInDoubt', 'two', 'stale-usage'), planOf(REFUSED), { wait: 900 }, call('checkPlanWhenInDoubt', 'two', 'failed-run'), { wait: 900 }, call('checkPlanWhenInDoubt', 'two', 'failed-run'), call('checkPlanWhenInDoubt', 'gone', 'failed-run')]],
  // Callers share a check, and a refusal that comes while one runs is newer.
  [PAIR, {}, [{ hold: 'plan' }, call('checkPlan', 'two'), call('checkPlan', 'two'), call('checkPlanWhenInDoubt', 'two', 'failed-run'), call('notePlanRefused', 'two', 'x'), { release: 'plan' }, call('checkPlan', 'two'), { release: 'plan' }]],
  [PAIR, {}, [both('two', 'two', { hasSubscription: false }), call('checkPlan', 'two'), both('two', 'two'), call('checkPlan', 'two'), call('checkPlan', 'gone')]],
  [list(['own', HIDDEN], ['two', { ...HIDDEN, refused_at: 'r' }]), {}, [call('checkPlan', 'own'), call('checkPlan', 'two')]],
  [list(['own', { ...OWN, agent: 'codex' }], ['six', { agent: 'codex' }], ['key', { agent: 'keys', kind: 'key-file' }], ['odd', { agent: 'plain' }]), {}, [says('identify codex six', signedIn('six')), call('checkPlan', 'six'), call('checkPlan', 'own'), call('checkPlan', 'key'), call('checkPlan', 'odd'), call('notePlanRefused', 'key', 'x'), call('notePlanRefused', 'odd', 'x'), call('notePlanRefused', 'gone', 'x'), call('checkPlanWhenInDoubt', 'key', 'failed-run')]],
  [list(['own', { ...OWN, agent: 'codex' }], ['six', { agent: 'codex' }]), {}, [call('noteSessionNotSignedIn', 'six'), call('noteSessionNotSignedIn', 'six'), call('noteSessionNotSignedIn', 'own'), call('noteSessionNotSignedIn', 'gone'), call('isUnproven', 'codex'), call('isUnproven', 'claude'), call('isUnproven', 'keys'), call('isUnproven', 'gone')]],
  [PAIR, {}, [call('noteLaunchNotSignedIn', 'crashed', 'two'), call('noteLaunchNotSignedIn', 'login_required', null), call('noteLaunchNotSignedIn', 'login_required', 'two'), call('stopService'), call('noteLaunchNotSignedIn', 'login_required', 'two')]],
]);

const said = (reason: string, more: object = {}): Step => says('usage claude two', { error: reason, ...more });
const good = (...windows: RateLimitWindow[]): Step => says('usage claude two', { windows, absentWindowIds: [] });
const USED = list(['own', OWN], ['two', usageOf(weekly(40, 5000), session(100, 600))]);
const usageScripts: Script[] = inStep([
  [USED, {}, [good(weekly(41, 5000), session(20, 600)), usage('two'), good(weekly(100, 9000)), usage('two'), { wait: 700 }, good(session(5, 18_000)), usage('two'), says('usage claude two', [weekly(3, 9000)]), usage('two'), says('usage claude two', { windows: [weekly(3, 9000)], absentWindowIds: ['five-hour', 'other'] }), usage('two'), call('recordUsage', [session(1, 100, { accountId: 'two' })])]],
  ...(['signed-out', 'not-found', 'replaced', 'no-subscription', 'link-failed', 'later'] as const).map((status): Script => [list(['own', HIDDEN], ['two', { status }]), {}, [good(weekly(1, 5)), usage('two'), usage('own'), usage('gone')]]),
  [list(['own', { ...OWN, agent: 'bare' }], ['odd', { agent: 'plain' }], ['key', { agent: 'keys', kind: 'key-file' }]), {}, [usage('own'), usage('odd'), usage('key')]],
  // A read that gives no windows.
  ...(['state-unreadable', 'state-not-record', 'no-cache', 'no-windows', 'no-answer', 'cli-too-old', 'run-failed', 'cache-stale'] as const).flatMap((reason): Script[] => [PAIR, USED].map((rows): Script => [rows, {}, [said(reason), usage('two'), usage('two'), usage('two'), good(weekly(1, 5000)), usage('two'), said(reason, { cause: true, cacheAge: 'over_1d', run: { kind: 'signal', exitCode: null } }), usage('two'), usage('two')]])),
  [USED, {}, [says('usage claude two', []), usage('two'), says('usage claude two', { windows: [], absentWindowIds: ['x'] }), usage('two'), says('usage claude two', null), usage('two'), says('usage claude two', { error: 'usage-unreadable', keys: 'a,b' }), usage('two'), { fail: 'usage' }, usage('two')]],
  [PAIR, {}, [call('recordUsage', [weekly(1, 5000, { accountId: 'two' })]), said('no-cache'), usage('two'), good(weekly(2, 5000)), usage('two'), call('recordUsage', [weekly(9, 5000, { accountId: 'two' })]), said('no-cache'), usage('two')]],
  [PAIR, {}, [said('run-failed'), usage('two'), said('usage-unreadable'), usage('two'), said('run-failed'), usage('two'), said('cache-stale'), usage('two'), said('run-failed'), usage('two'), { fail: 'cliVersion' }, usage('two')]],
  ...[['yes', 'yes', 'yes'], ['yes', 'no', 'yes'], ['no', 'yes', 'unknown']].map((gaps): Script => [PAIR, {}, [said('run-failed', { run: timeout }), ...gaps.flatMap((gap): Step[] => [{ set: { gap: gap as World['gap'] } }, usage('two'), { wait: 1 }]), said('cache-stale'), usage('two'), said('run-failed', { run: timeout }), usage('two'), { wait: 1 }, usage('two'), { wait: 1 }, usage('two'), { wait: 1 }]]),
  // A stale reading asks for a check turn.
  ...[REFUSED, { outcome: 'answered' }, { error: 'plan' }].map((plan): Script => [PAIR, {}, [said('cache-stale', { cacheAge: '1h_to_1d' }), usage('two'), planOf(plan), { wait: 900 }, usage('two'), usage('two'), { wait: 900 }, usage('two')]]),
  [PAIR, {}, [said('cache-stale'), usage('two'), { wait: 900 }, { fail: 'plan' }, usage('two'), { wait: 900 }, { hold: 'plan' }, usage('two'), { wait: 9 }, { wait: 1 }, planOf(REFUSED), { release: 'plan' }]],
  [PAIR, {}, [said('cache-stale'), usage('two'), { wait: 900 }, { hold: 'plan' }, usage('two'), usage('two'), planOf(REFUSED), { release: 'plan' }]],
  [PAIR, {}, [said('cache-stale'), usage('two'), { hold: 'plan' }, call('notePlanRefused', 'two', 'x'), { hold: 'usage' }]],
  // A mark that comes while the read runs.
  [PAIR, {}, [said('cache-stale'), usage('two'), { hold: 'usage' }, { hold: 'plan' }, usage('two'), call('notePlanRefused', 'two', 'x'), { release: 'usage' }, planOf(REFUSED), { release: 'plan' }]],
  // Usage read under another login.
  [PAIR, {}, [good(weekly(1, 5000)), both('two', 'new'), usage('two'), usage('two')]],
  [list(['own', { ...OWN, email: null }]), {}, [says('usage claude own', { windows: [weekly(1, 5000)], absentWindowIds: [] }), says('home claude own', holds('new')), usage('own')]],
  // What a session reports.
  [USED, {}, [
    call('recordUsage', []), call('recordUsage', 'undefined'), call('recordUsage', [weekly(41, 5000)]), call('recordUsage', [weekly(40.4, 5000, { accountId: 'two', agent: 'claude', generation: 3 }), session(100, 600, { accountId: 'two' })]), call('recordUsage', [weekly(40.5, 5000, { accountId: 'two' })]), call('recordUsage', [weekly(40.5, 5001, { accountId: 'two' })]),
    call('recordUsage', [weekly(99.6, 5001, { accountId: 'two' })]), call('recordUsage', [weekly(100, 5001, { accountId: 'two' })]), call('recordUsage', [weekly(20, 5001, { accountId: 'two' }), weekly(21, 5001, { accountId: 'gone' }), session(3, 9000, { accountId: 'own' }), session(4, 9000, { accountId: 'own' }), { ...undated(1), accountId: 'own' }]), call('recordUsage', [session(1, 5, { accountId: '' })]),
  ]],
  [list(['own', { ...OWN, absent_windows_json: '["five-hour","x"]' }], ['two', { status: 'replaced' }]), {}, [call('recordUsage', [session(1, 100, { accountId: 'own' }), session(1, 100, { accountId: 'two' })])]],
]);

const LIMITED = list(['own', { ...OWN, ...usageOf(weekly(100, 5000)) }], ['two', usageOf(weekly(10, 9000))], ['three', usageOf(weekly(10, 4000))]);
const NO_NEW_ROW = `${list()}\nCREATE TRIGGER no_new_row BEFORE INSERT ON agent_accounts BEGIN SELECT RAISE(ABORT, 'no new row'); END;`;
const spawnScripts: Script[] = [
  [list(), {}, [spawn(), spawn('plain'), spawn('gone'), spawn('keys'), spawn('claude', null, null, RESUME), call('ensureDefaultAccount', 'claude'), call('ensureDefaultAccount', 'plain')]],
  ...(['automatic', 'manual'] as const).map((orderMode): Script => [LIMITED, { config: { orderMode, autoSwitchAtLimit: false } }, [
    spawn(), spawn('claude', 'own'), spawn('claude', 'two', 'own', RESUME), spawn('claude', 'gone', null, RESUME), spawn('claude', null, null, RESUME), { fail: 'carry' }, spawn('claude', '', 'two', RESUME), spawn('claude', null, 'undefined', 'undefined', false), { fail: 'readBeforeRanking' }, spawn(), call('switchTo', 'two'), spawn(), { hold: 'readBeforeRanking' }, spawn(), call('recordUsage', [weekly(100, 9000, { accountId: 'two' })]), { release: 'readBeforeRanking' },
    { fail: 'readBeforeRanking' }, call('resolveSpawnAccount', 'claude', null, null, RESUME), { release: 'readBeforeRanking' }, call('resolveBackgroundRunAccount', 'claude', '/bin/claude'),
  ]]),
  // The same choice as a start asks for it.
  [PAIR, {}, [call('resolveSpawnAccount', 'claude', null, 'own', RESUME), call('resolveSpawnAccount', 'claude', null, 'two', RESUME), call('resolveSpawnAccount', 'claude', 'two', 'own', RESUME), call('resolveSpawnAccount', 'claude', 'own'), call('resolveSpawnAccount', 'claude', null, null), { fail: 'carry' }, call('resolveSpawnAccount', 'claude', 'two', 'own', RESUME)]],
  // An agent whose conversations stay where they are.
  [list(['own', { ...OWN, agent: 'codex' }], ['six', { agent: 'codex' }]), {}, [call('resolveSpawnAccount', 'codex', null, 'six'), call('resolveSpawnAccount', 'codex', null, 'own', RESUME), call('resolveSpawnAccount', 'codex', null, null)]],
  [list(['own', { ...OWN, agent: 'codex' }], ['six', { agent: 'codex' }], ['seven', { agent: 'codex', status: 'signed-out' }]), {}, [spawn('codex'), spawn('codex', null, 'six'), spawn('codex', null, null), spawn('codex', null, 'seven'), spawn('codex', null, 'gone'), spawn('codex', 'own', 'six', RESUME)]],
  [list(['own', { ...HIDDEN, agent: 'codex' }], ['six', { agent: 'codex' }]), {}, [spawn('codex', null, null), spawn('codex'), call('noteSessionNotSignedIn', 'six'), spawn('codex'), spawn('codex', 'own')]],
  // Nothing can run.
  ...(['signed-out', 'no-subscription', 'not-found', 'link-failed', 'replaced'] as const).map((status): Script => [list(['own', { ...OWN, status }], ['two', { status }]), {}, [spawn(), spawn('claude', 'two', null, RESUME)]]),
  [list(['own', HIDDEN], ['two', { status: 'signed-out' }]), {}, [spawn(), call('checkPlan', 'own')]],
  [list(['own', HIDDEN], ['two', { folder_path: null }], ['three', { folder_path: '' }]), {}, [spawn(), call('refreshFolder', 'two'), call('checkHomeIdentity', 'two')]],
  [list(['own', HIDDEN], ['two'], ['three']), {}, [spawn(), call('remove', 'three'), spawn()]],
  // The list by hand.
  [LIMITED, {}, [call('switchTo', 'own'), call('switchTo', 'gone'), call('switchTo', 'two'), call('ordered', 'claude'), call('switchTo', 'three'), { wait: 4001 }, call('ordered', 'claude'), call('recordUsage', [weekly(100, 9000, { accountId: 'three' })]), call('ordered', 'claude'), { wait: 6000 }, call('ordered', 'claude'), call('switchTo', 'own')]],
  [LIMITED, {}, [call('switchTo', 'two'), call('reorder', 'claude', ['three', 'own']), call('reorder', 'claude', ['two']), call('ordered', 'claude'), call('switchTo', 'three'), call('clearPicks')]],
  [LIMITED, {}, [call('clearPicks'), call('switchTo', 'two'), call('remove', 'two'), call('ordered', 'claude'), call('switchTo', 'three'), call('clearPicks'), call('noteSessionNotSignedIn', 'three'), call('switchTo', 'three')]],
  [list(['own', { ...OWN, agent: 'bare' }], ['four', { agent: 'bare', status: 'signed-out' }], ['five', { agent: 'bare' }], ['two']), {}, [call('switchTo', 'two'), call('followsOrderMode', 'bare'), call('followsOrderMode', 'codex'), call('followsOrderMode', 'gone'), call('ordered', 'bare'), call('reorder', 'bare', ['four', 'five', 'own']), call('switchTo', 'five'), spawn('bare')]],
  [PAIR, {}, [call('remove', 'own'), call('remove', 'own'), call('ensureDefaultAccount', 'claude'), call('switchTo', 'own'), call('remove', 'two'), call('remove', 'own'), call('remove', 'gone')]],
  // Stopping a session in the background.
  [list(['two'], ['own', OWN], ['three', { folder_path: null }]), { stopsIn: 'two' }, [call('envsForBackgroundStop', 'claude', null), call('envsForBackgroundStop', 'claude', 'two'), call('envsForBackgroundStop', 'claude', 'own'), call('envsForBackgroundStop', 'claude', 'three'), call('envsForBackgroundStop', 'claude', 'gone'), call('envsForBackgroundStop', 'plain', 'two'), call('envsForBackgroundStop', 'codex', null), call('stopBackgroundSession', 'claude', null), call('stopBackgroundSession', 'claude', 'own'), { fail: 'stop' }, call('stopBackgroundSession', 'claude', 'two'), call('stopService'), call('stopBackgroundSession', 'claude', 'two')]],
  [list(['two']), {}, [call('envsForBackgroundStop', 'claude', null)]],
  // A run in the background.
  [PAIR, { remote: ['codex'] }, [call('resolveBackgroundRunAccount', 'codex', '/bin/codex'), call('resolveBackgroundRunAccount', 'keys', '/bin/keys'), call('resolveBackgroundRunAccount', 'plain', '/bin/plain'), { fail: 'remote' }, call('resolveBackgroundRunAccount', 'claude', '/bin/claude'), call('runsWhereHomesDoNotReach', 'codex', '/bin/x'), call('stopService'), call('resolveBackgroundRunAccount', 'claude', '/bin/claude'), call('resolveSpawnAccount', 'claude')]],
  // A database that takes no new row.
  [NO_NEW_ROW, {}, [spawn(), call('resolveSpawnAccount', 'claude'), call('resolveBackgroundRunAccount', 'claude', '/bin/claude'), addAccount, call('ensureDefaultAccount', 'claude')]],
];

const cardScripts: Script[] = [
  [list(['own', OWN], ['two', usageOf(weekly(100, 5000))], ['six', { agent: 'codex' }], ['odd', { agent: 'plain' }]), { environment: { CLAUDE_KEY: ' x ', CLAUDE_TOKEN: ' ', CODEX_TOKEN: 'y' }, remote: ['codex'], cliPaths: { claude: '/bin/claude', codex: '/bin/codex', keys: '/bin/keys', bare: '' } }, [call('cards'), { fail: 'listedCliPath' }, call('cards'), { set: { remote: [] } }, call('cards')]],
  [list(['own', OWN], ['two']), { listed: [{ agent: 'claude', unsupportedTarget: true }, { agent: 'codex', unsupportedTarget: false }, { agent: 'plain', unsupportedTarget: false }, { agent: 'gone', unsupportedTarget: false }], cliPaths: { claude: '/bin/claude' } }, [{ hold: 'listedCliPath' }, call('listForTab'), call('listForTab'), call('remove', 'two'), ...Array.from({ length: 4 }, (): Step => ({ release: 'listedCliPath' })), call('listForTab')]],
  [PAIR, { listed: [{ agent: 'claude', unsupportedTarget: false }], cliPaths: { claude: '/bin/claude' }, saves: false }, [call('listForTab'), call('listForTab'), { set: { saves: true, remote: ['claude'] } }, call('listForTab'), call('cards'), call('cards')]],
  [list(['own', OWN]), {}, [call('listForTab'), call('listForTab')]],
  [NO_NEW_ROW, {}, [call('listForTab'), call('listForTab'), call('cards')]],
];

const NAMES = ['own', 'two', 'three', 'six', id(1), id(2)] as const;
const LOGINS = ['own', 'two', 'three', 'new'] as const;
const CALLS = ['cliPath', 'identify', 'usage', 'plan', 'carry', 'readBeforeRanking'] as const;

function makeUp(choices: Choices): Script {
  const windows = (more: Partial<RateLimitWindow> = {}): RateLimitWindow[] => [
    ...(choices.chance(80) ? [weekly(choices.one([5, 60, 100]), choices.one([500, 5000, 90_000]), more)] : []),
    ...(choices.chance(60) ? [session(choices.one([5, 60, 100]), choices.one([500, 5000]), more)] : []),
  ];
  const status = (): string => choices.one(['ok', 'ok', 'ok', 'signed-out', 'replaced', 'no-subscription']);
  const columns = (): Columns => ({
    status: status(), ...(choices.chance(20) ? { email: null } : {}), ...(choices.chance(50) ? usageOf(...windows()) : {}), ...(choices.chance(10) ? { refused_at: '2026-01-02T00:00:00.000Z' } : {}),
  });
  const rows = list(['own', { ...columns(), ...(choices.chance(25) ? HIDDEN : OWN) }], ['two', columns()], ['three', columns()], ['six', { agent: 'codex' }]);
  const failure = (): object => ({ error: 'identity-run-failed', run: { kind: 'exit_code', exitCode: 1 } });
  const place = (): string => choices.one(['own', 'two', 'three', '2', '3']);
  const steps = Array.from({ length: 18 }, () => choices.weighted<Step>([
    [6, () => both(place(), choices.one(LOGINS), choices.chance(15) ? { hasSubscription: false } : {})],
    [2, () => says(`identify claude ${place()}`, choices.one([SIGNED_OUT, failure()]))],
    [1, () => says(`home claude ${place()}`, null)],
    [2, () => says(`usage claude ${place()}`, choices.one([{ windows: windows(), absentWindowIds: [] }, { error: 'cache-stale' }, { error: 'run-failed' }]))],
    [2, () => says(`plan claude ${place()}`, choices.one([REFUSED, { outcome: 'answered' }, { error: 'plan' }]))],
    [6, () => refresh(choices.one(NAMES))],
    [4, () => call('checkHomeIdentity', choices.one(NAMES))],
    [4, () => usage(choices.one(NAMES))],
    [2, () => call('checkPlan', choices.one(NAMES))],
    [1, () => call('notePlanRefused', choices.one(NAMES), 'account_on_hold')],
    [3, () => addAccount],
    [4, () => call('completeLogin', choices.one(NAMES))],
    [5, () => spawn('claude', choices.chance(30) ? choices.one(NAMES) : null, choices.one(NAMES), choices.chance(50) ? RESUME : 'undefined')],
    [2, () => call('switchTo', choices.one(NAMES))],
    [2, () => call('remove', choices.one(NAMES))],
    [1, () => call('reorder', 'claude', [choices.one(NAMES), choices.one(NAMES)])],
    [2, () => call('recordUsage', windows({ accountId: choices.one(NAMES) }))],
    [3, () => ({ wait: choices.one([1, 30, 60, 900, 4000]) })],
    [2, () => ({ hold: choices.one(CALLS) })],
    [8, () => ({ release: choices.one(CALLS) })],
    [1, () => ({ fail: choices.one(CALLS) })],
    [1, () => ({ set: { unfocused: choices.chance(50), moved: choices.below(3) } })],
  ]));
  return [rows, { says: IN_STEP }, steps];
}

export const scriptsOf = (inputs: Script[]): object => ({ call: runService, inputs, files: FILES, now: NOW, platform: 'linux' as const });

export default {
  'account-service-sign-ins': scriptsOf(signInScripts),
  'account-service-changes': scriptsOf(changeScripts),
  'account-service-logins': scriptsOf(loginScripts),
  'account-service-plans': scriptsOf(planScripts),
  'account-service-usage': scriptsOf(usageScripts),
  'account-service-spawns': scriptsOf(spawnScripts),
  'account-service-cards': scriptsOf(cardScripts),
  'account-service-mixed': scriptsOf(scripts(150, makeUp)),
  'conversation-account': {
    call: (records: Array<[string | null, string | null]>, talk: string | null, resuming: boolean) =>
      [conversationAccountOf(records.map(([agent_session_id, account_id]) => ({ agent_session_id, account_id })), talk, resuming)]
        .map((account) => (account === undefined ? 'none' : { account }))[0],
    inputs: [
      [[['a', 'one'], ['b', null], ['a', 'two']], 'a', true], [[['b', null]], 'b', true], [[['b', 'x']], 'c', true], [[], 'a', true], [[['a', 'one']], 'a', false], [[['a', 'one']], null, true], [[['', 'one']], '', true],
    ],
  },
  'resume-account-match': {
    call: (ranOn: string | null, resolved: { id: string; kind: 'default' | 'folder' } | null) => resumeAccountMatch(ranOn === 'none' ? undefined : ranOn, resolved),
    inputs: ['none', null, 'one', 'two'].flatMap((ranOn): Array<[string | null, { id: string; kind: 'default' | 'folder' } | null]> => [[ranOn, null], [ranOn, { id: 'one', kind: 'folder' }], [ranOn, { id: 'one', kind: 'default' }]]),
  },
};
