// The messages of the accounts of the agents, and what moves a running session to another account. The parts of
// `src/main/accounts` run for real here, on agents, sessions and terminals that are made up. The recordings of
// `crates/main/accounts` have the cases of each part.
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';
import os from 'node:os';
import { accountsReporter, countAccountProblem, reasonOf, reportAccountProblem, sendableFacts, sendableTags, type AccountProblemFacts, type AccountProblemTags } from '../../../../../../src/main/accounts/account-report';
import { setAccountService, type AccountService } from '../../../../../../src/main/accounts/account-service';
import { switchTaskAccount } from '../../../../../../src/main/accounts/account-task-switch';
import { noteAccountsConfigChanged } from '../../../../../../src/main/accounts/accounts-config-changed';
import { resetInheritedAccountHomes } from '../../../../../../src/main/accounts/inherited-home-env';
import { agentRegistry } from '../../../../../../src/main/agent/agent-registry';
import { resolveCliTarget } from '../../../../../../src/main/agent/shared/cli-target';
import { appUnfocusedSince } from '../../../../../../src/main/analytics/run-state-tags';
import { markRecapSession, recapKindOf, resetRecapSessionsForTests, whenRecapTurnEnds } from '../../../../../../src/main/automations/turn-end/recap-turns';
import { whenBootSettled } from '../../../../../../src/main/boot-settle';
import { PATHS } from '../../../../../../src/main/config/paths';
import { getGlobalDb, projectDbs, resetGlobalDb } from '../../../../../../src/main/db/database';
import { recordPush } from '../../../../../../src/main/diagnostics/ipc-recorder';
import { getCurrentProjectLogName } from '../../../../../../src/main/diagnostics/project-log-context';
import { registerAccountHandlers, stopAccounts } from '../../../../../../src/main/ipc/handlers/accounts';
import { restartSessionForSettingsChange } from '../../../../../../src/main/ipc/handlers/session-reconcile';
import { restartCommandTerminalOn } from '../../../../../../src/main/ipc/handlers/transient-sessions';
import { withTaskLock } from '../../../../../../src/main/ipc/task-lifecycle-lock';
import { hostSchedulingGap } from '../../../../../../src/main/pty/host/host-scheduling-gap';
import { FileWatcher } from '../../../../../../src/main/pty/readers/file-watcher';
import { retrievalClient } from '../../../../../../src/main/retrieval/retrieval-client';
import { childProcessEnv } from '../../../../../../src/main/shared/child-env';
import { spawnOffMainPty } from '../../../../../../src/main/utility-process/off-main-pty';
import { restartWorkflowAgentOn } from '../../../../../../src/main/workflows/workflow-agent';
import type { Session, SessionEvent } from '../../../../../../src/shared/types';
import { contextOf, Fake, openDatabases, replace, type World } from '../../../task-lifecycle/fixtures/record/world';
import { scenarios, type Call, type Log } from '../../../../automations/fixtures/record/steps';
import { provideElectron } from './electron';
import { usage } from './metrics';
import { card, given, now, recordOf, running } from './settings';

const HOMES: Record<string, string> = { claude: '/home/dev/.claude', codex: '/home/dev/.codex', bare: '/home/dev/.bare' };
const homeName = (folder: string | null) => folder?.split('/').pop() ?? 'own';
const signedIn = (name: string) => ({ signedIn: true, email: `${name}@example.com`, plan: 'max', hasSubscription: true });

/** `claude` can do everything. The conversations of `codex` stay where they are. `bare` is told nothing as it starts, and
 *  its transcript says nothing. `keys` has files of keys, and `plain` no accounts. */
function agentsOf(fake: Fake): Record<string, object> {
  const asked = (name: string, agent: string, usual: (home: string) => unknown) => async (cliPath: string, folder: string | null) =>
    (await fake.later(name, `${agent} ${homeName(folder)}`, cliPath)) ?? usual(homeName(folder));
  const folder = (agent: string, more: object = {}) => ({
    kind: 'folder',
    overridingCredentialEnvVars: [],
    accountEnv: (home: string) => ({ [`${agent.toUpperCase()}_HOME`]: home }),
    homeEnvVars: [`${agent.toUpperCase()}_HOME`],
    defaultHome: () => HOMES[agent],
    loginArgs: ['login'],
    sharedEntries: [],
    identify: asked('identify', agent, (home) => signedIn(home === 'own' ? 'one' : home)),
    readHomeIdentity: async (home: string | null) => (await fake.later('home', `${agent} ${homeName(home)}`)) ?? null,
    readIdleUsage: asked('usage', agent, () => null),
    checkPlan: asked('plan', agent, () => ({ outcome: 'answered' })),
    loginFiles: (home: string | null) => [`${home ?? HOMES[agent]}/login.json`],
    isUsageLimitFailure: (detail: string) => detail.startsWith('limit'),
    isPlanRefusal: (detail: string) => detail.startsWith('no plan'),
    isConversationRefusal: (detail: string) => detail.startsWith('not your conversation'),
    ...more,
  });
  const agent = (name: string, more: object) => ({
    name,
    detect: async (path: string | null, options?: object) => {
      const found = await fake.later('detect', name, path, options ?? {});
      return found ?? { found: true, path: path ?? `/bin/${name}`, version: '1.0' };
    },
    ...more,
  });
  const windows = { usageWindows: [{ id: 'five-hour', label: '5h session', iconKind: 'session' }, { id: 'seven-day', label: '7d weekly', iconKind: 'period' }] };
  return {
    claude: agent('claude', { reportsRateLimits: true, supportsWslCli: true, deliversSessionStartContext: true, transcriptToolResultsWritten: () => null, accounts: folder('claude', windows) }),
    codex: agent('codex', { accounts: folder('codex', { conversationsStayOnAccount: true, unproven: true }) }),
    bare: agent('bare', { reportsRateLimits: true, accounts: folder('bare', windows) }),
    keys: agent('keys', { accounts: { kind: 'key-file', overridingCredentialEnvVars: [], keyEnvVars: ['API_*'], envFileVar: 'ENV_FILE' } }),
    plain: agent('plain', {}),
  };
}

type Handlers = Record<string, (...values: unknown[]) => unknown>;
type Restarted = { session?: string; sessions?: Session[]; reason?: string } | null;
type Move = (context: unknown, of: string, accountId: string, prompt: string | undefined, stillSafe: () => boolean, startContext?: string) => Promise<unknown>;

/** Which new id is made when is not the same everywhere, so each is called by when it was first seen. */
function namesOf() {
  const names = new Map<string, string>();
  const named = (value: unknown): unknown => {
    const kind = typeof value !== 'string' ? null : value.startsWith('random-') ? 'login' : value.startsWith('00000000-') ? 'new' : null;
    if (typeof value === 'string' && kind) {
      if (!names.has(value)) names.set(value, `${kind}-${[...names.values()].filter((name) => name.startsWith(kind)).length + 1}`);
      return names.get(value);
    }
    if (Array.isArray(value)) return value.map(named);
    if (value === null || typeof value !== 'object') return value;
    return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, named(member)]));
  };
  const idOf = (value: unknown) => [...names].find(([, name]) => name === value)?.[0] ?? value;
  return { named, idOf };
}

function app(world: World, plainLog: Log) {
  const { named, idOf } = namesOf();
  const log: Log = (event) => { plainLog(named(event) as unknown[]); };
  const fake = new Fake(world, log);
  openDatabases(world);
  resetRecapSessionsForTests();
  resetInheritedAccountHomes();
  Object.defineProperty(PATHS, 'globalDb', { value: ':memory:', configurable: true });
  Object.defineProperty(PATHS, 'configDir', { value: '/config', configurable: true });
  resetGlobalDb();
  getGlobalDb().exec(String(fake.quiet('account-rows') ?? ''));

  const [makeId, homedir, report] = [crypto.randomUUID, os.homedir, accountsReporter.report];
  let ids = 0;
  crypto.randomUUID = () => `random-${(ids += 1)}` as never;
  os.homedir = () => '/home/dev';
  const [marked, told] = [new WeakSet<object>(), new Set<string>()];
  const once = (key: string, event: unknown[]) => {
    if (!told.has(key)) log(event);
    told.add(key);
  };
  Object.assign(accountsReporter, {
    report: (error: Error, options: { tags: { stage: string } }) => {
      if (marked.has(error)) return;
      marked.add(error);
      once(`failure ${options.tags.stage} ${error.name}`, ['failure', options.tags.stage, error.name]);
    },
  });

  // Why a session at a limit stays where it is, which only the newer original says.
  const writeLine = console.log;
  console.log = (...parts: unknown[]) => {
    if (String(parts[0]).startsWith('[ACCOUNTS] session ')) log(['log', getCurrentProjectLogName(), parts[0]]);
  };

  const sessions = () => (fake.quiet('sessions') ?? []) as Session[];
  const moved = (name: string): Move => async (_context, of, accountId, prompt, stillSafe, startContext) => {
    log(['still-safe', stillSafe()]);
    const outcome = await fake.later(name, of, accountId, prompt ?? null, startContext ?? null);
    return stillSafe() ? outcome : 'deferred';
  };
  const terminals: Array<{ data?: (text: string) => void; exit?: () => void }> = [];
  const watches = new Map<string, () => void>();
  const restore = replace({
    recordPush: (channel: string, values: unknown[], options?: { dropped?: boolean }) => { log(['record-push', channel, values, options?.dropped ?? false]); },
    reportAccountProblem: (problem: string, agent: string, facts: AccountProblemFacts = {}, error?: unknown, tags: AccountProblemTags = {}) => {
      if (error instanceof Error) marked.add(error);
      once(`${problem} ${agent} ${reasonOf(facts)}`, ['problem', problem, agent, sendableFacts(facts), error instanceof Error ? error.name : null, sendableTags(tags)]);
    },
    countAccountProblem: (problem: string, agent: string, reason: string) => { log(['count', problem, agent, reason]); },
    resolveCliTarget: async (path: string | null, supportsWsl: boolean) => (fake.ask('is-elsewhere', path, supportsWsl) ? {} : null),
    appUnfocusedSince: (since: number) => fake.ask('unfocused-since', since) ?? false,
    whenBootSettled: () => fake.later('boot-settled'),
    childProcessEnv: (more: object) => more,
    spawnOffMainPty: async (file: string, args: unknown, options: object) => {
      await fake.later('open-terminal', file, args, options);
      const terminal: (typeof terminals)[number] = {};
      const number = terminals.push(terminal);
      return {
        write: (text: string) => { log(['terminal-write', number, text]); },
        resize: (cols: number, rows: number) => { log(['terminal-resize', number, cols, rows]); },
        kill: () => { log(['terminal-kill', number]); },
        onData: (listener: (text: string) => void) => { terminal.data = listener; },
        onExit: (listener: () => void) => { terminal.exit = listener; },
      };
    },
    FileWatcher: class {
      private readonly path: string;
      constructor(options: { filePath: string; onChange: () => void }) {
        this.path = options.filePath;
        log(['watch', this.path]);
        watches.set(this.path, options.onChange);
      }
      close() {
        log(['unwatch', this.path]);
        watches.delete(this.path);
      }
    },
    restartSessionForSettingsChange: async (_context: unknown, projectId: string, path: string, taskId: string, options: { phase: string; resumePrompt?: string; accountId?: string; sessionStartContext?: string }) => {
      const { phase, resumePrompt, accountId, sessionStartContext } = options;
      const answer = await fake.later('restart', taskId, projectId, path, { phase, prompt: resumePrompt ?? null, account: accountId ?? null, context: sessionStartContext ?? null }) as Restarted;
      if (answer?.session) projectDbs.get(projectId)!.prepare('UPDATE tasks SET session_id = ? WHERE id = ?').run(answer.session, taskId);
      if (answer?.sessions) world.answers = { ...world.answers, sessions: answer.sessions };
      return answer?.reason ? { ok: false, reason: answer.reason } : { ok: true };
    },
    restartCommandTerminalOn: moved('move-terminal'),
    restartWorkflowAgentOn: moved('move-workflow-agent'),
  }, () => ({ recordPush, reportAccountProblem, countAccountProblem, resolveCliTarget, appUnfocusedSince, whenBootSettled, childProcessEnv, spawnOffMainPty, FileWatcher, restartSessionForSettingsChange, restartCommandTerminalOn, restartWorkflowAgentOn }));

  const agents = agentsOf(fake);
  const members = {
    registry: { get: (name: string) => agents[name], list: () => Object.keys(agents) },
    retrieval: { call: (method: string, params: object, options: { timeoutMs: number }) => fake.later('retrieval', method, params, options.timeoutMs) },
    gap: { mark: () => ({ tail: null, seen: 0 }), since: () => 'no' },
  };
  const { mark, since } = hostSchedulingGap;
  Object.assign(agentRegistry, members.registry);
  Object.assign(retrievalClient, members.retrieval);
  Object.assign(hostSchedulingGap, members.gap);

  const events = new EventEmitter();
  let homeOf: (accountId: string) => string | null | undefined = () => undefined;
  const context = contextOf(fake, {
    on: events.on.bind(events),
    off: events.off.bind(events),
    listSessions: sessions,
    getSession: (id: string) => sessions().find((one) => one.id === id),
    getSessionAgentName: (id: string) => fake.quiet('agent-name', id) ?? undefined,
    getActivityCache: () => Object.fromEntries(sessions().map((one) => [one.id, fake.quiet('activity', one.id)])),
    automatedKeysBlocker: (id: string) => fake.quiet('blocker', id) ?? null,
    getOpenWork: (id: string) => fake.quiet('open-work', id) ?? { toolCalls: [], backgroundShells: [], backgroundSubagents: [] },
    getActivityStatsSnapshot: (id: string) => ({ subagentDepth: fake.quiet('subagents', id) ?? 0 }),
    getPendingDraft: (id: string) => fake.quiet('draft', id) ?? undefined,
    readPendingDraft: (id: string) => fake.later('read-draft', id),
    getSessionCliTarget: (id: string) => fake.quiet('cli-target', id) ?? null,
    getSessionHomeAccountId: (id: string) => fake.quiet('home-account', id) ?? null,
    repointAccount: (home: string, to: string) => fake.ask('repoint', home, to) ?? 0,
    setAccountHomeResolver: (resolver: typeof homeOf) => { homeOf = resolver; },
  }, {
    configManager: {
      load: () => ({ agent: { accounts: fake.quiet('account-settings') ?? undefined, cliPaths: fake.quiet('cli-paths') ?? {} } }),
      save: (next: { agent: { accounts: object } }) => {
        log(['save-settings', next.agent.accounts]);
        world.answers = { ...world.answers, 'account-settings': next.agent.accounts };
      },
    },
  });
  const handlers: Handlers = {};
  const register = (channel: string, handler: (...values: unknown[]) => unknown) => { handlers[channel] = handler; };
  provideElectron({ ipcMain: { handle: register, on: register }, dialog: { showOpenDialog: () => fake.later('pick') } });
  const service: AccountService = registerAccountHandlers(context);

  const message = (channel: string) => (...values: unknown[]) => {
    const answer = handlers[`accounts:${channel}`]({}, ...values.map(idOf));
    return answer instanceof Promise ? answer.then(named) : answer;
  };
  return {
    end: () => {
      stopAccounts();
      setAccountService(null);
      restore();
      resetRecapSessionsForTests();
      for (const [of, added] of [[agentRegistry, members.registry], [retrievalClient, members.retrieval]] as const) for (const name of Object.keys(added)) Reflect.deleteProperty(of, name);
      Object.assign(hostSchedulingGap, { mark, since });
      Object.assign(accountsReporter, { report });
      console.log = writeLine;
      crypto.randomUUID = makeId;
      os.homedir = homedir;
    },
    now: (name: string, answer: unknown) => { world.answers = { ...world.answers, [name]: answer }; },
    accounts: (statement: string) => { getGlobalDb().exec(statement); },
    stored: () => named(getGlobalDb().prepare('SELECT id, agent, kind, folder_path, email, status, position, refused_text, picked_at IS NOT NULL AS picked, last_usage_json FROM agent_accounts ORDER BY agent, position').all()),
    list: message('list'),
    'start-login': message('startLogin'),
    backlog: message('loginBacklog'),
    input: message('loginInput'),
    resize: message('loginResize'),
    cancel: message('cancelLogin'),
    'add-key-file': message('addKeyFile'),
    remove: message('remove'),
    reorder: message('reorder'),
    'switch-to': message('switchTo'),
    refresh: message('refreshUsage'),
    // A TypeError is what the original answers a wrong id with, and what the recorder stops at.
    'check-plan': async (...values: unknown[]) => {
      try {
        return await message('checkPlan')(...values);
      } catch (error) {
        throw new Error((error as Error).message);
      }
    },
    'switch-tool': (taskId: string, account: string) => switchTaskAccount(taskId, account),
    spawn: async (agent: string) => (await service.resolveForSpawn(agent))?.id,
    'home-of': (accountId: string) => { const home = homeOf(accountId); return home === undefined ? 'unknown' : home; },
    'settings-changed': (settings: object) => { world.answers = { ...world.answers, 'account-settings': settings }; noteAccountsConfigChanged(); },
    printed: (terminal: number, text: string) => { terminals[terminal - 1].data!(text); },
    exited: (terminal: number) => { terminals[terminal - 1].exit!(); },
    'file-changed': (path: string) => { watches.get(path)!(); },
    event: (sessionId: string, event: Partial<SessionEvent>) => { events.emit('event', sessionId, { ts: 1, ...event }); },
    usage: (sessionId: string, value: object) => { events.emit('usage', sessionId, value); },
    activity: (sessionId: string, activity: string) => { events.emit('activity', sessionId, activity); },
    'turn-ended': (sessionId: string) => { events.emit('turn-ended', { sessionId }); },
    removed: (sessionId: string) => { events.emit('session-removed', sessionId, {}); },
    lock: (taskId: string, milliseconds: number) => { void withTaskLock(taskId, () => new Promise<void>((resolve) => { setTimeout(resolve, milliseconds); })); },
    recap: (sessionId: string) => { markRecapSession(sessionId, 'return'); },
    'recap-of': (sessionId: string) => recapKindOf(sessionId),
    'recap-ends': (sessionId: string, milliseconds: number) => whenRecapTurnEnds(sessionId, milliseconds),
    stop: () => { stopAccounts(); },
  };
}

type Columns = Record<string, string | number | null>;
const literal = (value: string | number | null) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${value.replaceAll("'", "''")}'`);
/** The rows in their order. Each is a folder account of Claude's with an email of its own, unless it says otherwise. */
function list(...rows: Array<[string, Columns?]>): string {
  const inserts = rows.map(([id, more], index) => {
    const agent = more?.agent ?? 'claude';
    const own = more?.kind === undefined ? { folder_path: `/config/accounts/${agent}/${id}` } : {};
    const columns: Columns = { id, agent, kind: 'folder', email: `${id}@example.com`, status: 'ok', position: index + 1, created_at: 't', ...own, ...more };
    return `INSERT INTO agent_accounts (${Object.keys(columns).join(', ')}) VALUES (${Object.values(columns).map(literal).join(', ')});`;
  });
  return ['DELETE FROM agent_accounts;', ...inserts].join('\n');
}

const NOW_SECONDS = 1_798_016_887;
export const DAY = 86_400;
export const week = (usedPercentage: number, resetsIn = 3 * DAY) => ({ id: 'seven-day', label: '7d weekly', iconKind: 'period', usedPercentage, resetsAt: NOW_SECONDS + resetsIn, windowDurationSeconds: 7 * DAY });
const read = (used: number, resetsIn?: number): Columns => ({ last_usage_json: JSON.stringify([week(used, resetsIn)]), last_usage_at: '2026-12-23T09:08:00.000Z' });
const OWN: Columns = { kind: 'default' };
const MANUAL = { orderMode: 'manual', autoSwitchAtLimit: true };
const AUTOMATIC = { orderMode: 'automatic', autoSwitchAtLimit: true };
const limitsOf = (...rateLimits: object[]) => ({ ...usage(), rateLimits });
const OUT = { signedIn: false, email: null, plan: null, hasSubscription: null };
const holds = (name: string) => ({ email: `${name}@example.com`, orgId: null });
const PAIR = list(['one', OWN], ['two']);
export const STORED: Call = ['stored'];
export const by = (values: object) => ({ $by: values });
export const later = (value: unknown = null, milliseconds = 10) => ({ $after: milliseconds, $value: value });

/** A task whose session runs on the first of two accounts. The order stays as it is. */
const onOne = (answers: object = {}, rows: string[] = [card(), recordOf()]): World => given(rows, {
  'account-rows': PAIR, 'account-settings': MANUAL, sessions: [running('s', 't', { accountId: 'one', agentSessionId: 'c' })], 'agent-name': 'claude', activity: 'idle',
  restart: { session: 's2', sessions: [running('s2', 't', { accountId: 'two' })] }, ...answers,
});
export const event = (type: string, more: object = {}, id = 's'): Call => ['event', id, { type, ...more }];
const tool = (toolId = 'call'): Call => event('tool_end', { tool: 'Bash', toolId });

/** Two things run side by side here, so what happens in a step has no order that counts. */
const sideBySide = (world: World): World => ({ ...world, anyOrder: true }) as World;

const CARDS: Array<[World, Call[]]> = [
  // Only the cards may show what an earlier launch found.
  [{}, [['list'], ['tick', 10], ['list'], STORED]],
  [{ answers: { 'account-rows': PAIR, 'cli-paths': { claude: '/own/claude' }, detect: by({ claude: later({ found: true, path: '/own/claude', version: '2.0' }), codex: { found: false, path: null, version: null }, bare: { found: true, path: '', version: null } }) } }, [['list'], ['tick', 10], ['list']]],
  [{ answers: { 'account-rows': PAIR, 'is-elsewhere': true } }, [['list']]],
  [{ answers: { detect: { $throws: 'Cannot look' } } }, [['list']]],
  [{ answers: { 'account-rows': PAIR } }, [['home-of', 'one'], ['home-of', 'two'], ['home-of', 'gone'], ['spawn', 'claude'], ['spawn', 'plain'], ['stop'], ['settings-changed', MANUAL]]],
  // Two that start at once wait for one read of what nobody has read yet.
  [{ answers: { 'account-rows': PAIR, usage: later([week(5)]) } }, [['spawn', 'claude'], ['tick', 10], ['tick', 10], STORED]],
  // The usage read that fails twice says of which version the CLI is.
  [{ answers: { 'account-rows': PAIR, usage: [] } }, [['refresh'], ['refresh'], ['refresh']]],
];

const LOGINS: Array<[World, Call[]]> = [
  [{}, [null, 'claude', {}, { agent: 7 }, { agent: 'plain' }, { agent: 'keys' }, { agent: 'gone' }, { accountId: 'gone' }].map((request): Call => ['start-login', request])],
  [{ answers: { 'account-rows': list(['k', { agent: 'keys', kind: 'key-file' }]) } }, [['start-login', { accountId: 'k' }]]],
  // From the first click to the first usage.
  [{ answers: { 'account-rows': list(['one', OWN]), identify: by({ 'claude 2': signedIn('new') }), usage: [week(5)] } }, [
    ['start-login', { agent: 'claude' }], ['printed', 1, 'Open https://example.com/é'], ['backlog', 'login-1'], ['input', 'login-1', 'code\r'], ['resize', 'login-1', 80, 30], ['resize', 'login-1', 10, 30],
    ['exited', 1], STORED, ['backlog', 'login-1'], ['input', 'login-1', 'x'],
  ]],
  [{ answers: { identify: OUT } }, [['start-login', { accountId: 7, agent: 'claude' }], ['cancel', 'login-1'], STORED]],
  // The same for an agent nobody could try.
  ...['new', 'two'].map((email): [World, Call[]] => [{ answers: { 'account-rows': list(['one', { ...OWN, agent: 'codex' }], ['two', { agent: 'codex' }]), identify: signedIn(email) } }, [['start-login', { agent: 'codex' }], ['exited', 1], STORED]]),
  // The login that comes back is one the list has.
  [{ answers: { 'account-rows': PAIR, identify: signedIn('two') } }, [['start-login', { agent: 'claude' }], ['exited', 1], STORED]],
  // Cancelled, by the user and by the clock. The row that was made goes.
  [{ answers: { identify: OUT } }, [['start-login', { agent: 'claude' }], ['cancel', 'login-1'], ['cancel', 'login-1'], STORED]],
  [sideBySide({ answers: { identify: OUT } }), [['start-login', { agent: 'claude' }], ['tick', 20_000], ['tick', 880_000], STORED]],
  // It ends without a login, which is worth a report when nobody could try the agent.
  [{ answers: { identify: OUT } }, [['start-login', { agent: 'claude' }], ['exited', 1]]],
  [{ answers: { identify: OUT } }, [['start-login', { agent: 'codex' }], ['exited', 1]]],
  [{ answers: { identify: OUT } }, [['start-login', { agent: 'codex' }], ['cancel', 'login-1']]],
  [{ answers: { identify: { $throws: 'Nobody answers' } } }, [['start-login', { agent: 'claude' }], ['exited', 1], STORED]],
  // Without a CLI a new row goes, and one that was there stays.
  [{ answers: { detect: { found: false, path: null, version: null } } }, [['start-login', { agent: 'claude' }], STORED]],
  [{ answers: { 'account-rows': PAIR, detect: { found: false, path: null, version: null } } }, [['start-login', { accountId: 'two' }], STORED]],
  [{ answers: { 'account-rows': PAIR, 'open-terminal': { $throws: 'No terminal\nat all' } } }, [['start-login', { agent: 'claude' }], ['start-login', { accountId: 'two' }], STORED]],
  // A second click joins the first.
  [{ answers: { 'account-rows': PAIR, 'open-terminal': later() } }, [['start-login', { accountId: 'two' }], ['start-login', { accountId: 'two' }], ['tick', 10], ['start-login', { accountId: 'two' }], ['stop']]],
  // Words and sizes of the wrong kind.
  [{ answers: { 'account-rows': PAIR } }, [
    ['start-login', { accountId: 'one' }], ['backlog', 7], ['backlog', 'gone'], ['input', 'login-1', 7], ['input', null, 'x'], ['resize', 'login-1', '80', 30], ['resize', 'login-1', 80, null], ['resize', 'login-1', 80.5, 30], ['cancel', null], ['cancel', 'gone'],
  ]],
  [{ windowGone: true }, [['start-login', { agent: 'claude' }], ['printed', 1, 'x'], ['exited', 1]]],
];

const picks = (path?: string) => ({ canceled: path === undefined, filePaths: path === undefined ? [] : [path] });
const EDITS: Array<[World, Call[]]> = [
  [{ answers: { pick: { $each: [picks(), picks('/keys/some.env'), picks('/keys/gone.env'), picks('/keys/none.env'), picks('/keys/some.env')] } } }, [
    ['add-key-file', 7], ['add-key-file', 'keys'], ['add-key-file', 'claude'], ['add-key-file', 'keys'], ['add-key-file', 'keys'], ['add-key-file', 'keys'], ['add-key-file', 'keys'], STORED,
  ]],
  [{ answers: { pick: { $throws: 'The window is gone' } } }, [['add-key-file', 'keys']]],
  [{ answers: { 'account-rows': list(['one', OWN], ['two'], ['three']), 'account-settings': MANUAL } }, [
    ['remove', 7], ['remove', 'gone'], ['reorder', 7, ['two']], ['reorder', 'claude', 'two'], ['reorder', 'claude', ['three', 7, 'one', 'two']], STORED, ['remove', 'two'], STORED, ['remove', 'one'], STORED,
  ]],
  [{ answers: { 'account-rows': PAIR, 'account-settings': AUTOMATIC } }, [['reorder', 'claude', ['two', 'one']], STORED]],
];

const refused: Columns = { refused_at: '2026-12-20T00:00:00.000Z', refused_text: 'no plan' };
const CHECKS: Array<[World, Call[]]> = [
  [{ answers: { 'account-rows': list(['one', OWN], ['two', refused]), plan: { $each: [{ outcome: 'refused', text: 'no plan' }, { outcome: 'answered' }] } } }, [['check-plan', 7], ['check-plan', 'gone'], ['check-plan', 'two'], ['check-plan', 'two'], STORED]],
  [{ answers: { 'account-rows': PAIR, plan: later({ outcome: 'answered' }) } }, [['check-plan', 'two'], ['check-plan', 'two'], ['accounts', "DELETE FROM agent_accounts WHERE id = 'two'"], ['tick', 10]]],
  [{ answers: { 'account-rows': PAIR, plan: { $throws: 'No network' } } }, [['check-plan', 'two']]],
];

const REFRESHES: Array<[World, Call[]]> = [
  // Two pages share one, and the next is a new one.
  [{ answers: { 'account-rows': list(['one', OWN], ['two'], ['k', { agent: 'keys', kind: 'key-file' }]), identify: by({ 'claude own': later(signedIn('one')), 'claude two': signedIn('two') }), usage: [week(40)] } }, [['refresh'], ['refresh'], ['tick', 10], ['refresh'], ['tick', 10], STORED]],
  [sideBySide({ answers: { 'account-rows': PAIR, identify: { $throws: 'Nobody answers' }, usage: [week(40)] } }), [['refresh'], STORED]],
  [{ answers: { 'account-rows': PAIR, usage: { $throws: 'Nobody answers' } } }, [['refresh'], ['refresh']]],
];

const SWITCHES: Array<[World, Call[]]> = [
  [onOne(), [['switch-to', 7], ['switch-to', 'gone'], ['switch-to', 'two'], STORED, ['switch-to', 'two']]],
  // The session came back on another account, did not restart, or nobody can say whose task it is.
  [onOne({ restart: { session: 's2', sessions: [running('s2', 't', { accountId: 'one' })] } }), [['switch-to', 'two']]],
  [onOne({ restart: { reason: 'Its worktree is gone' } }), [['switch-to', 'two']]],
  [onOne({ sessions: [running('s', 't', { accountId: 'one', projectId: 'nowhere' })] }), [['switch-to', 'two']]],
  // Somebody else moved the task on.
  ...['one', 'two'].map((accountId): [World, Call[]] => [onOne({}, [card({ session_id: 'other' }), recordOf()]), [
    ['lock', 't', 10], ['switch-to', 'two'], now('sessions', [running('s', 't', { accountId: 'one', status: 'running' }), running('other', 't', { accountId })].reverse()), ['tick', 10],
  ]]),
  [{ ...onOne(), projects: [] }, [['switch-to', 'two']]],
  [onOne({}, []), [['switch-to', 'two']]],
  // A session of another agent stays where it is.
  [onOne({ sessions: [running('s', 't', { accountId: 'one', agentSessionId: 'c' }), running('c', 'u', { accountId: 'one' })], 'agent-name': by({ s: 'claude', c: 'codex' }) }), [['switch-to', 'two']]],
  // Only what runs, and never a Design agent.
  [onOne({
    sessions: [
      running('s', 't', { accountId: 'one', status: 'suspended' }), running('q', 'u', { accountId: 'one', status: 'queued' }), running('d', 'v', { accountId: 'one', transient: true, designAgentFor: 'v' }),
      running('n', 'w', { accountId: null }), running('on', 'x', { accountId: 'two' }),
      running('ct', 'y', { accountId: 'one', transient: true }), running('w', 'z', { accountId: 'one', transient: true, workflowId: 'flow' }),
    ],
    'move-terminal': 'moved', 'move-workflow-agent': 'failed',
  }), [['switch-to', 'two']]],
  [onOne({ sessions: [running('ct', 'y', { accountId: 'one', transient: true })], 'move-terminal': later('moved') }), [['switch-to', 'two'], now('draft', 'typed'), ['tick', 10], now('draft', null), ['activity', 'ct', 'idle'], ['tick', 10]]],
  [onOne({ sessions: [running('ct', 'y', { accountId: 'one', transient: true })], 'move-terminal': { $throws: 'It broke' } }), [['switch-to', 'two'], ['activity', 'ct', 'idle']]],
  // Conversations that stay, and an agent that hears nothing as it starts.
  [onOne({ 'account-rows': list(['one', { ...OWN, agent: 'codex' }], ['two', { agent: 'codex' }]), 'agent-name': 'codex' }), [['switch-to', 'two']]],
  [onOne({ 'account-rows': list(['one', { ...OWN, agent: 'bare' }], ['two', { agent: 'bare' }]), 'agent-name': 'bare' }), [['switch-to', 'two']]],
  // Something is on.
  ...[{ blocker: 'permission' }, { 'open-work': { toolCalls: [], backgroundShells: [{ id: 'b', command: null, since: 1 }], backgroundSubagents: [] } }, { 'open-work': { toolCalls: [], backgroundShells: [], backgroundSubagents: [{ id: 'a', type: null, since: 1 }] } }, { subagents: 1 }, { draft: 'typed' }, { 'read-draft': ' typed ' }, { 'read-draft': '  ' }]
    .map((answers): [World, Call[]] => [onOne(answers), [['switch-to', 'two'], ...Object.keys(answers).map((name) => now(name, null)), ['activity', 's', 'idle'], ['activity', 's', 'idle']]]),
  // A working session goes when its turn ends, or at the next event that finds it idle.
  ...[['turn-ended', 's'], ['activity', 's', 'idle'], event('idle')].map((ends): [World, Call[]] => [onOne({ activity: 'thinking' }), [['switch-to', 'two'], now('activity', 'idle'), ends as Call]]),
  [onOne({ activity: 'thinking' }), [['switch-to', 'two'], ['removed', 's'], now('activity', 'idle'), ['turn-ended', 's']]],
  [onOne({ activity: 'thinking' }), [['switch-to', 'two'], ['stop'], now('activity', 'idle'), ['turn-ended', 's']]],
  // It began to work while its task was locked.
  [onOne(), [['lock', 't', 10], ['switch-to', 'two'], now('activity', 'thinking'), ['tick', 10], now('activity', 'idle'), ['turn-ended', 's']]],
];

const working = (answers: object = {}) => onOne({ activity: 'thinking', 'cli-target': by({ s: { kind: 'wsl', distro: 'Ubuntu' } }), retrieval: true, ...answers });
const BETWEEN: Array<[World, Call[]]> = [
  [working({ 'cli-target': null }), [['switch-to', 'two'], tool()]],
  [working({ 'cli-target': null }), [tool(), ['switch-to', 'two']]],
  // A Command Terminal's agent goes on in the same way.
  [working({ 'cli-target': null, sessions: [running('ct', 'y', { accountId: 'one', transient: true, agentSessionId: null })], 'move-terminal': 'moved' }), [['switch-to', 'two'], event('tool_end', { tool: 'Bash', toolId: 'call' }, 'ct')]],
  // The results are not there yet, or nobody can say.
  ...[false, null, { $throws: 'No worker' }].map((retrieval): [World, Call[]] => [working({ 'cli-target': null, retrieval }), [['switch-to', 'two'], tool(), ['tick', 150], now('retrieval', true), ['tick', 150]]]),
  // What was written once stays written, but not for long.
  [working({ 'cli-target': null, draft: null, 'read-draft': 'typed' }), [tool(), ['switch-to', 'two'], ['tick', 150], now('read-draft', null), ['tick', 150]]],
  [working({ 'cli-target': null, 'read-draft': 'typed' }), [tool(), ['switch-to', 'two'], now('read-draft', null), ['tick', 3001], ['activity', 's', 'thinking'], tool('next')]],
  [working({ 'cli-target': null }), [tool(), ['tick', 3000], ['switch-to', 'two']]],
  [working({ 'cli-target': null }), [tool(), ['tick', 3001], ['switch-to', 'two']]],
  // It grew old, or another tool started, while it waited.
  [working({ 'cli-target': null }), [tool(), ['lock', 't', 4000], ['switch-to', 'two'], ['tick', 4000], tool('next')]],
  [working({ 'cli-target': null, retrieval: later(true) }), [tool(), ['switch-to', 'two'], event('tool_start', { tool: 'Bash', toolId: 'next' }), ['tick', 10]]],
  // Ends that say nothing: without an id, of a subagent, or with something after it.
  [working(), [['switch-to', 'two'], event('tool_end', { tool: 'Bash' }), event('tool_end', { tool: 'Bash', toolId: 'call', subagentId: 'a' })]],
  ...['tool_start', 'prompt', 'idle'].map((type): [World, Call[]] => [working(), [tool(), event(type), ['switch-to', 'two']]]),
  [working({ 'cli-target': null }), [tool(), event('tool_end', { tool: 'Bash' }), ['switch-to', 'two']]],
  ...['tool_start', 'prompt', 'idle'].map((type): [World, Call[]] => [working({ 'cli-target': null }), [tool(), event(type, { subagentId: 'a' }), ['switch-to', 'two']]]),
  [working({ 'agent-name': 'bare', 'account-rows': list(['one', { ...OWN, agent: 'bare' }], ['two', { agent: 'bare' }]) }), [['switch-to', 'two'], tool(), now('activity', 'idle'), ['turn-ended', 's']]],
];

export const FULL = [week(100)];
export const limited = (answers: object = {}, rows: string[] = [card(), recordOf({ prompt: 'Do it' })]) => onOne({ usage: by({ 'claude own': FULL, 'claude two': [week(10)] }), ...answers }, rows);
const resuming = { sessions: [running('s', 't', { accountId: 'one', resuming: true })], 'account-rows': list(['one', { ...OWN, ...read(100) }], ['two']) };
/** The newer original reads the full accounts again too, so these are recorded from it: `fixtures/newer/record.ts`. */
export const LIMITS: Array<[World, Call[]]> = [
  [limited(), [event('turn_failed', { detail: 'limit reached' }), STORED]],
  [limited(), [event('turn_retrying', { detail: 'limit reached' })]],
  [limited(), [event('turn_failed', { detail: 'limit reached' }), event('turn_retrying', { detail: 'limit reached' }, 's2')]],
  [limited({ usage: [week(20)] }), [event('turn_failed', { detail: 'limit reached' })]],
  [limited({ 'account-settings': { ...MANUAL, autoSwitchAtLimit: false } }), [event('turn_failed', { detail: 'limit reached' })]],
  ...[{ transient: true }, { status: 'suspended' as const }, { accountId: null }].map((more): [World, Call[]] => [limited({ sessions: [running('s', 't', { accountId: 'one', ...more })] }), [event('turn_failed', { detail: 'limit reached' }), event('turn_failed')]]),
  // A resumed one that starts on a full account has its opening prompt still to answer.
  [limited(resuming), [event('session_start'), event('session_start')]],
  [limited(resuming, [card(), recordOf({ prompt: null })]), [event('session_start')]],
  [limited({ ...resuming, sessions: [running('s', 't', { accountId: 'one', resuming: true, projectId: 'nowhere' })] }), [event('session_start')]],
  [limited({ ...resuming, sessions: [running('s', 't', { accountId: 'one' })] }), [event('session_start')]],
  // What waits for the recap goes to the one that comes after, or now when that one is idle.
  [limited(resuming), [['recap', 's'], ['recap-ends', 's', 1000], event('session_start'), ['recap-of', 's'], ['recap-of', 's2']]],
  [limited(resuming, [card(), recordOf({ prompt: null })]), [['recap', 's'], ['recap-ends', 's', 1000], event('session_start'), ['recap-of', 's2']]],
  // An agent that is told nothing as it starts finds it before the prompt.
  [limited({ 'account-rows': list(['one', { ...OWN, agent: 'bare' }], ['two', { agent: 'bare' }]), 'agent-name': 'bare', usage: by({ 'bare own': FULL, 'bare two': [week(10)] }) }), [event('turn_failed', { detail: 'limit reached' })]],
  // Nobody has room. The session waits, its recap does not run out, and it goes when an account is free.
  [limited({ usage: FULL }), [
    ['recap', 's'], ['recap-ends', 's', 1000], event('turn_failed', { detail: 'limit reached' }), ['tick', 20_000], ['tick', 61_000], ['switch-to', 'two'], now('usage', by({ 'claude own': FULL, 'claude two': [week(10, 9 * DAY)] })), ['refresh'], ['recap-of', 's2'],
  ]],
  [limited({ usage: FULL }), [event('turn_failed', { detail: 'limit reached' }), ['removed', 's'], ['tick', 20_000], ['tick', 61_000], now('usage', [week(10, 9 * DAY)]), ['refresh']]],
  [limited({ usage: { $throws: 'Nobody answers' } }), [event('turn_failed', { detail: 'limit reached' })]],
];

const NO_PLAN = later({ outcome: 'refused', text: 'no plan' });
/** The check turn of a refused account takes longer than the look at where its session can go. */
const refusing = (answers: object = {}) => sideBySide(limited({ plan: later({ outcome: 'answered' }), ...answers }));
const CHECKED: Call = ['tick', 10];
/** Recorded from the newer original, as `LIMITS`. */
export const REFUSALS: Array<[World, Call[]]> = [
  [refusing(), [event('turn_failed', { detail: 'no plan for dev@example.com' }), STORED, CHECKED, STORED]],
  [refusing({ plan: NO_PLAN }), [event('turn_failed', { detail: 'no plan' }), STORED, CHECKED, STORED]],
  [refusing({ 'account-rows': list(['one', OWN]), plan: NO_PLAN }), [event('turn_failed', { detail: 'no plan' }), CHECKED, STORED, now('plan', null), ['check-plan', 'one'], STORED]],
  // Whatever the session was for.
  [refusing({ sessions: [running('s', 'y', { accountId: 'one', transient: true })] }), [event('turn_failed', { detail: 'no plan' }), STORED, CHECKED, STORED]],
  [refusing({ 'account-settings': AUTOMATIC, plan: NO_PLAN }), [event('turn_failed', { detail: 'no plan' }), CHECKED]],
  // The conversation belongs to another account.
  [limited(), [event('turn_failed', { detail: 'not your conversation at /home/dev/x' }), event('turn_failed', { detail: 'not your conversation' })]],
  [limited({ 'agent-name': null }), [event('turn_failed', { detail: 'no plan' })]],
  // A turn that fails soon after a move, and long after.
  [onOne(), [['switch-to', 'two'], event('turn_failed', { detail: 'forbidden' }, 's2'), event('turn_failed', { detail: 'forbidden' }, 's2')]],
  [onOne(), [['switch-to', 'two'], ['tick', 600_000], event('turn_failed', {}, 's2')]],
  [onOne(), [['switch-to', 'two'], ['tick', 600_001], event('turn_failed', { detail: 'forbidden' }, 's2')]],
];

const soonest = list(['one', { ...OWN, ...read(10, 5 * DAY) }], ['two', read(10, 2 * DAY)]);
const FOLLOWS: Array<[World, Call[]]> = [
  // The settings name another order.
  [onOne({ 'account-rows': soonest }), [['settings-changed', AUTOMATIC], ['settings-changed', AUTOMATIC]]],
  [onOne({ 'account-rows': soonest, activity: 'thinking' }), [['settings-changed', AUTOMATIC], ['settings-changed', MANUAL], now('activity', 'idle'), ['turn-ended', 's']]],
  // What Switch to asked for stands, and its pick goes when the order is by hand.
  [onOne({ 'account-rows': soonest, 'account-settings': AUTOMATIC, activity: 'thinking', sessions: [running('s', 't', { accountId: 'two' })], restart: { session: 's2', sessions: [running('s2', 't', { accountId: 'one' })] } }), [
    ['switch-to', 'one'], STORED, ['settings-changed', MANUAL], STORED, now('activity', 'idle'), ['turn-ended', 's'],
  ]],
  [onOne({ 'account-rows': soonest }), [['stop'], ['settings-changed', AUTOMATIC]]],
  // Usage that comes in moves nothing by itself. A read does.
  [sideBySide(onOne({ 'account-rows': soonest, 'account-settings': AUTOMATIC, usage: by({ 'claude own': [week(10, 5 * DAY)], 'claude two': [week(10, 2 * DAY)] }) })), [['usage', 's', limitsOf(week(50, 5 * DAY))], STORED, ['tick', 20_000], ['tick', 61_000], ['refresh'], ['refresh']]],
  [sideBySide(onOne({ 'account-rows': soonest, 'account-settings': AUTOMATIC, restart: { reason: 'Its worktree is gone' } })), [['tick', 61_000], ['refresh']]],
  [onOne({ 'account-rows': soonest }), [['accounts', 'ALTER TABLE agent_accounts RENAME TO gone'], ['usage', 's', limitsOf(week(50))], ['usage', 's', usage()], event('turn_failed', { detail: 'no plan' })]],
];

const HOME_CHECKS: Array<[World, Call[]]> = [
  // A turn ends, or a session does, on a home that has another login now.
  [onOne({ 'home-account': 'two', home: holds('two') }), [['turn-ended', 's'], ['removed', 's']]],
  [onOne({ 'home-account': 'two', home: holds('three'), identify: signedIn('three') }), [['turn-ended', 's'], STORED]],
  [onOne({ 'home-account': 'two', home: holds('one'), identify: signedIn('one'), repoint: 2 }), [['turn-ended', 's'], STORED]],
  [onOne({ 'home-account': 'one', 'account-rows': list(['one', OWN], ['c', { ...OWN, agent: 'codex' }]) }), [['turn-ended', 's']]],
  [onOne({ 'home-account': 'gone' }), [['turn-ended', 's']]],
  // Which files are watched, from twenty seconds after the start on.
  [{ answers: { 'account-rows': list(['one', OWN], ['two'], ['nowhere', { folder_path: null }], ['c', { ...OWN, agent: 'codex' }], ['k', { agent: 'keys', kind: 'key-file' }], ['l', { agent: 'keys', kind: 'key-file' }]), 'account-settings': MANUAL, 'boot-settled': later(null, 5000), home: by({ 'claude own': holds('one'), 'claude two': holds('two') }), identify: by({ 'claude own': signedIn('one'), 'claude two': signedIn('two') }) } }, [
    ['tick', 19_999], ['tick', 1], ['file-changed', '/home/dev/.claude/login.json'], ['remove', 'two'], ['tick', 5000], ['stop'],
  ]],
  [{ answers: { 'account-rows': PAIR, 'account-settings': MANUAL, usage: [week(5)] } }, [['tick', 20_000], ['tick', 880_000]]],
];

const TOOL: Array<[World, Call[]]> = [
  [onOne(), [['switch-tool', 'gone', 'two@example.com'], ['switch-tool', 't', 'nobody'], ['switch-tool', 't', 'ONE@example.com'], ['switch-tool', 't', 'TWO@example.com'], ['turn-ended', 'other'], ['turn-ended', 's'], ['turn-ended', 's']]],
  [onOne(), [['switch-tool', 't', 'two@example.com'], ['tick', 119_999], ['tick', 1]]],
  [onOne({ sessions: [running('s', 't', { accountId: 'one', projectId: 'nowhere' })] }), [['switch-tool', 't', 'two@example.com'], ['turn-ended', 's']]],
  [onOne({ sessions: [running('s', 't', { accountId: 'one', transient: true })] }), [['switch-tool', 't', 'two@example.com']]],
  ...['plain', 'codex', null].map((name): [World, Call[]] => [onOne({ 'agent-name': name }), [['switch-tool', 't', 'two@example.com']]]),
  [onOne(), [['switch-tool', 't', 'two@example.com'], ['stop'], ['turn-ended', 's'], ['switch-tool', 't', 'two@example.com']]],
];

const byText = (left: unknown, right: unknown) => (JSON.stringify(left) < JSON.stringify(right) ? -1 : 1);
export function recorded(inputs: Array<[World, Call[]]>, more: Methods = {}) {
  const all = scenarios((world: World, log: Log) => ({ ...app(world, log), ...more }), inputs);
  const call = async (world: World, calls: Call[]) => {
    const steps = await all.call(world, calls) as unknown[][];
    return 'anyOrder' in world ? steps.map((events) => events.toSorted(byText)) : steps;
  };
  return { ...all, call, platform: 'linux' };
}

export default {
  'account-cards': recorded(CARDS),
  'account-sign-ins': recorded(LOGINS),
  'account-edits': { ...recorded(EDITS), files: { '/keys/none.env': 'A=1\n', '/keys/some.env': 'API_KEY=1\n' } },
  'account-plan-checks': recorded(CHECKS),
  'account-refreshes': recorded(REFRESHES),
  'account-switches': recorded(SWITCHES),
  'account-moves-between-tools': recorded(BETWEEN),
  'account-order-follows': recorded(FOLLOWS),
  'account-home-checks': recorded(HOME_CHECKS),
  'account-switch-tool': recorded(TOOL),
};
