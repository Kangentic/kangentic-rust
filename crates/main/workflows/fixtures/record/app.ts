// Runs a list of calls on the original with a made-up app around it: real tables in memory, and a list of what the
// calls asked of everything else. `src/tests/app.rs` has the same for the port.
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import { mock } from 'node:test';
import Database from 'better-sqlite3';
import { setAccountService } from '../../../../../src/main/accounts/account-service';
import { agentListCaches } from '../../../../../src/main/agent/agent-list';
import { agentRegistry } from '../../../../../src/main/agent/agent-registry';
import { followUps, groupControllers, messageDeliveryControllers } from '../../../../../src/main/automations/turn-end/turn-end-passes';
import { projectDbs } from '../../../../../src/main/db/database';
import { dbReporter } from '../../../../../src/main/db/db-report';
import { runProjectMigrations } from '../../../../../src/main/db/migrations';
import { SwimlaneRepository } from '../../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../../src/main/db/repositories/task-repository';
import type { IpcContext } from '../../../../../src/main/ipc/ipc-context';
import { inFlightSpawnProgress } from '../../../../../src/main/transition-engine/spawn-progress';
import { setRemoteLaunchResolver } from '../../../../../src/main/remote/remote-launch';
import { retrievalClient } from '../../../../../src/main/retrieval/retrieval-client';
import * as agentState from '../../../../../src/main/workflows/workflow-agent';
import { setWorkflowCatchUp } from '../../../../../src/main/workflows/workflow-catch-up';
import { mainListeners, setWorkflowChangedWindow } from '../../../../../src/main/workflows/workflow-changed';
import { workflowEngineReporter } from '../../../../../src/main/workflows/workflow-report';
import { setWorkflowRuntimeContext } from '../../../../../src/main/workflows/workflow-runtime';
import { setWorkflowWake } from '../../../../../src/main/workflows/workflow-wake';
import type { BoardProfile, Project, Session, Swimlane, Task } from '../../../../../src/shared/types';
import { namingTheHomeBoard } from './home-board-id';
import { endEngine, slotFacts, unopened } from './engine-app';
import { endTurns, hangFacts, prepareTurns, sessionFacts, taskNotices, type Turns } from './turns';

export const NOW = '2026-12-23T09:08:07.654Z';

/** The id of the nth row. Each project in turn starts with seven columns: the first has 1 to 7, the second 8 to 14. */
export const id = (count: number) => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;
export const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTING, MERGE, DONE] = [1, 2, 3, 4, 5, 6, 7].map(id);
export const [B_TO_DO, B_PLANNING, B_EXECUTING, , , , B_DONE] = [8, 9, 10, 11, 12, 13, 14].map(id);

type Values = Record<string, unknown>;

/** What is about to reach the agents of these tasks. */
interface Pending { turnEnd?: string[]; followUp?: string[]; message?: string[]; submit?: string[]; spawn?: string[] }

/** What an agent's adapter does differently from one that can do everything the plain way. */
export interface AgentChanges {
  /** The app does not have it. */
  gone?: boolean;
  /** Its CLI is not on this computer. */
  notFound?: boolean;
  /** Kangentic's tools reach it through a file that sessions share. */
  sharedMcp?: boolean;
  /** Why Kangentic's tools cannot reach it here. */
  blocked?: string;
  /** Kangentic does not choose its conversation's id. */
  noCallerId?: boolean;
  /** Its CLI makes an id before the start. */
  creates?: { agentSessionId: string | null; outcome: string };
  /** It says its id once it runs. */
  capturesId?: boolean;
  readable?: boolean;
  readOnly?: boolean;
  /** A first prompt may be typed in. */
  typedFirst?: boolean;
  /** A prompt cannot ride the command that resumes it. */
  typedResume?: boolean;
  env?: Record<string, string>;
  exitKeys?: string[];
  /** Its output reads as a start that failed. */
  startFails?: boolean;
  trustFails?: boolean;
  envFails?: boolean;
}

export interface World {
  /**
   * `at` is where the project's database is: closed, shut (the app closed it), gone, unopened,
   * or open when it is left out.
   * `remote` is the folder of a project on a host.
   */
  projects?: Array<{ id: string; at?: 'closed' | 'shut' | 'gone' | 'unopened'; hidden?: boolean; remote?: { hostId: string; path: string }; path?: string; noFolder?: boolean }>;
  /** Projects with a database that the app no longer lists. */
  unlisted?: string[];
  rows?: Record<string, string[]>;
  sessions?: Session[];
  activity?: Record<string, string>;
  workSerials?: Record<string, number>;
  /** Sessions where keys the app types would answer something. */
  blockedKeys?: string[];
  /** Tasks whose agent starts and has no session yet. */
  starting?: string[];
  pending?: Pending;
  profiles?: BoardProfile[];
  /** A listener of the board throws. */
  boardListenerFails?: boolean;
  /** The app is not up yet. */
  notReady?: boolean;
  agents?: Record<string, AgentChanges>;
  config?: { workflows?: Values; mcpOff?: boolean; browserOff?: boolean; cliPaths?: Record<string, string>; models?: Record<string, string[]>; baseBranch?: string };
  /** Kangentic's own server does not run. */
  noMcpServer?: boolean;
  /** Folders of this computer besides the projects'. */
  folders?: string[];
  /** The agent of each session that is there from the start. */
  sessionAgents?: Record<string, string>;
  transcripts?: Record<string, string>;
  /** The account each agent runs on. */
  accounts?: Record<string, { id: string; kind: string; env: Record<string, string> }>;
  /** The host cannot start an agent. */
  hostFails?: string;
  /** What throws: shell, spawn, suspend, index, usage, conversation, desktop, phone, locate or project. */
  fails?: string[];
  /**
   * Calls made while the app waits for something: shell, trust, spawn, suspend, or a neighbor of `turns.ts`. Each
   * once.
   */
  during?: Record<string, Call[]>;
  turns?: Turns;
}

/**
 * A method and its arguments. `sql` and `tick` prepare what follows, and record only what they caused. `set` changes
 * members of `turns`, and `abort` stops the check or the attempt that runs.
 */
export type Call = [method: string, ...values: unknown[]];

export interface App {
  context: IpcContext;
  log: unknown[];
  db(projectId: string): Database.Database;
  task(projectId: string, taskId: string): Task;
  columns(projectId: string): Swimlane[];
  session(sessionId: string): Session;
  sessions: Session[];
  activity: Record<string, string>;
  turns: Turns;
  /** Stops the check or the attempt that runs. */
  controller: AbortController;
  missing?: string;
  at(point: string): void;
  fails(what: string): void;
  set(changes: Turns): void;
  /** Tells the listeners of the session manager. */
  emit(event: string, ...values: unknown[]): void;
}
export type Methods = Record<string, (app: App, ...values: never[]) => unknown>;

const AGENTS: Record<string, { displayName: string; supportsPlanAutoApproval: boolean; sessionType: string }> = {
  planner: { displayName: 'Planner', supportsPlanAutoApproval: true, sessionType: 'claude_agent' },
  writer: { displayName: 'Writer', supportsPlanAutoApproval: false, sessionType: 'codex_agent' },
};

function adapterOf(name: string, world: World, log: unknown[], at: (point: string) => void, turns: Turns) {
  const changes = world.agents?.[name] ?? {};
  if (!AGENTS[name] || changes.gone) return undefined;
  const { creates } = changes;
  const kindOf = (target: { kind: string } | null | undefined) => target?.kind ?? null;
  return {
    ...AGENTS[name],
    ...hangFacts(name, turns),
    name,
    runtime: {},
    permissions: [],
    defaultPermission: 'default',
    kangenticMcp: changes.sharedMcp ? 'shared-folder' : 'per-session',
    supportsCallerSessionId: !changes.noCallerId,
    capturesInteractiveSessionId: changes.capturesId,
    supportsReadableDirectories: changes.readable,
    supportsReadOnlyLaunch: changes.readOnly,
    resumePromptDelivery: changes.typedResume ? 'typed' : 'command-line',
    detect: async (override: string | null) => (changes.notFound ? { found: false, path: null, version: null } : { found: true, path: override ?? `/bin/${name}`, version: '1.2.3' }),
    ...(changes.blocked ? { kangenticMcpBlockedReason: () => changes.blocked } : {}),
    ...(creates ? {
      createSessionId: async (cliPath: string, folder: string, target?: { kind: string }) => {
        log.push(['create-id', name, cliPath, folder, kindOf(target)]);
        return creates;
      },
    } : {}),
    ensureTrust: async (folder: string, target: { kind: string } | null) => {
      log.push(['trust', name, folder, kindOf(target)]);
      at('trust');
      if (changes.trustFails) throw new Error('The folder cannot be trusted.');
    },
    firstPromptMayBeTyped: () => changes.typedFirst === true,
    buildCommand: (options: Values & { cliTarget: { kind: string } | null }) => {
      log.push(['build', name, { ...options, cliTarget: kindOf(options.cliTarget) }]);
      return `${name} ${options.resume ? 'resume' : 'start'}`;
    },
    buildEnv: () => {
      if (changes.envFails) throw new Error('The environment cannot be built.');
      return changes.env ?? null;
    },
    removeHooks: (folder: string, sessionId: string) => log.push(['release', name, folder, sessionId]),
    ...(changes.exitKeys ? { getExitSequence: () => changes.exitKeys } : {}),
    describeStartupFailure: (output: string, exitCode: number) => {
      log.push(['startup-failure', name, output, exitCode]);
      return changes.startFails ? 'It did not start.' : null;
    },
  };
}

export const project = (projectId: string): Project => ({
  id: projectId, name: `Project ${projectId}`, path: `/${projectId}`, github_url: null, default_agent: 'planner', default_model: null, default_effort: null,
  group_id: null, position: 0, last_opened: 't', created_at: 't',
});

/** A session with these fields changed. */
export const liveSession = (sessionId: string, taskId: string, changes: Partial<Session> = {}): Session => ({
  id: sessionId, taskId, projectId: 'a', pid: 1, status: 'running', shell: 'sh', cwd: '/a', startedAt: 't', exitCode: null, resuming: false, agentSessionId: null, ...changes,
});

const literal = (value: unknown) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
export const row = (table: string, values: Values) =>
  `INSERT INTO ${table} (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map(literal).join(', ')})`;
let displayId = 0;
export const task = (taskId: string, values: Values = {}) =>
  row('tasks', { id: taskId, title: `Task ${taskId}`, display_id: ++displayId, swimlane_id: TO_DO, position: 0, created_at: 't', updated_at: 't', ...values });
export const workflow = (workflowId: string, values: Values = {}) =>
  row('workflows', { id: workflowId, title: `Workflow ${workflowId}`, state: 'running', created_at: 't', ...values });
export const link = (blocker: [string, string], blocked: [string, string], workflowId = 'w') =>
  row('task_links', { id: `${blocker[1]}-${blocked[1]}`, workflow_id: workflowId, blocker_project_id: blocker[0], blocker_task_id: blocker[1], blocked_project_id: blocked[0], blocked_task_id: blocked[1], created_at: 't' });
export const session = (sessionId: string, taskId: string, values: Values = {}) =>
  row('sessions', { id: sessionId, task_id: taskId, session_type: 'claude_agent', command: 'claude', cwd: '/a', started_at: 't', ...values });
export const automation = (automationId: string, columnId: string, values: Values = {}) =>
  row('column_automations', { id: automationId, swimlane_id: columnId, name: `Row ${automationId}`, type: 'move_to_column', trigger: 'turn_end', position: 0, config_json: '{"targetColumn":"Next"}', created_at: 't', updated_at: 't', ...values });

type Tables = Map<string, Map<number, Values>>;
function tables(db: Database.Database): Tables {
  const names = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%' ORDER BY name").all() as Array<{ name: string }>;
  return new Map(names.map(({ name }) => {
    const rows = db.prepare(`SELECT rowid AS row_number, * FROM "${name}"`).all() as Array<Values & { row_number: number }>;
    return [name, new Map(rows.map(({ row_number, ...columns }) => [row_number, asData(columns)]))];
  }));
}

/** A plan is compared as data: the port stores its keys in another order. One that is not JSON stays a text. */
function asData(columns: Values): Values {
  if (typeof columns.draft_json !== 'string') return columns;
  try {
    return { ...columns, draft_json: sorted(JSON.parse(columns.draft_json)) };
  } catch {
    return columns;
  }
}

/** Per table, each row's number with its changed columns. A new row has every column that is not null. */
function changes(before: Tables, after: Tables): Values {
  const changed: Values = {};
  for (const [table, rows] of after) {
    const old = before.get(table) ?? new Map<number, Values>();
    const list = [...new Set([...old.keys(), ...rows.keys()])].sort((left, right) => left - right).flatMap((number) => {
      const is = rows.get(number);
      if (!is) return [[number, null]];
      const columns = Object.entries(is).filter(([column, value]) => JSON.stringify(value) !== JSON.stringify(old.get(number)?.[column] ?? null));
      return columns.length > 0 ? [[number, Object.fromEntries(columns)]] : [];
    });
    if (list.length > 0) changed[table] = list;
  }
  return changed;
}

/** Plain data with its keys in order. A set is a list. */
function sorted(value: unknown): unknown {
  if (value instanceof Set) return [...value].map(sorted);
  if (Array.isArray(value)) return value.map(sorted);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).filter(([, member]) => member !== undefined).sort(([left], [right]) => (left < right ? -1 : 1)).map(([key, member]) => [key, sorted(member)]));
}

const textOf = (error: unknown) => (error instanceof SyntaxError ? 'not JSON' : error instanceof Error ? error.message : String(error));
const CLOSED = 'The database connection is not open';
/** An error a call may end in. A failure of the made-up app itself stops the recording. */
class Failure extends Error {}
const REFUSALS = ['WorkflowRequestError', 'RefusalError', 'StaleWorkflowRevisionError', 'SqliteError'];
const nameOf = (error: Error) => (REFUSALS.includes(error.name) ? error.name : 'Error');

/** A closed database fails with an error that is not SQLite's, whatever is asked of it. */
const closedDatabase = new Proxy({}, { get: () => { throw new Error(CLOSED); } }) as Database.Database;
/** The app closed this one: better-sqlite3's own error. */
const shutDatabase = new Proxy({}, { get: () => { throw new TypeError(CLOSED); } }) as Database.Database;

function appOf(world: World, log: unknown[], methods: Methods): App {
  const projects = world.projects ?? [{ id: 'a' }];
  const projectOf = ({ id: projectId, remote, path }: NonNullable<World['projects']>[number]): Project =>
    ({ ...project(projectId), ...(path ? { path } : {}), ...(remote ? { remote } : {}) });
  const listed = projects.filter(({ id: projectId, hidden }) => !hidden && !(world.unlisted ?? []).includes(projectId)).map(projectOf);
  const hidden = projects.filter((entry) => entry.hidden).map(projectOf);
  const isBack = (entry: Project) => (turns.shown ?? []).includes(entry.id);
  const listedNow = () => [...listed, ...hidden.filter(isBack)];
  const hiddenNow = () => hidden.filter((entry) => !isBack(entry));
  const sessions = [...(world.sessions ?? [])];
  const activity = { ...world.activity };
  const agentNames: Record<string, string> = { ...world.sessionAgents };
  const fails = (what: string) => {
    if (world.fails?.includes(what)) throw new Failure(`No ${what}.`);
  };
  const { config = {} } = world;
  const during = { ...world.during };
  const at = (point: string) => {
    const calls = during[point] ?? [];
    delete during[point];
    for (const [method, ...values] of calls) {
      if (method === 'sql') {
        try {
          for (const statement of values.slice(1)) app.db(String(values[0])).exec(String(statement));
        } catch (error) {
          // The original may swallow it, so the end of the list tells.
          app.missing = `A statement failed: ${textOf(error)}`;
        }
      }
      else if (method === 'tick') mock.timers.tick(Number(values[0]));
      else if (method === 'set') app.set(values[0] as Turns);
      else if (method === 'abort') app.controller.abort();
      else void Promise.resolve(methods[method](app, ...(values as never[]))).catch(() => undefined);
    }
  };
  const settings = {
    workflows: config.workflows,
    agent: { cliPaths: config.cliPaths ?? {} },
    discoveredModelsByAgent: config.models,
    mcpServer: { enabled: !config.mcpOff },
    browserAutomation: { enabled: !config.browserOff },
    git: { defaultBaseBranch: 'main' },
  };
  const turns: Turns = { workSerials: world.workSerials, ...world.turns };
  const notices = taskNotices(() => app);
  const db = (projectId: string) => {
    const open = projectDbs.get(projectId) ?? unopened.get(projectId);
    if (!open) throw new Error(`No database for ${projectId}`);
    return open;
  };
  const window = { isDestroyed: () => false, webContents: { send: (channel: string, ...values: unknown[]) => log.push(['window', channel, ...values]) } };
  const context = {
    projectRepo: {
      list: listedNow,
      listHidden: hiddenNow,
      listIncludingHidden: () => [...listed, ...hidden],
      getById: (projectId: string) => {
        fails('project');
        return listedNow().find((entry) => entry.id === projectId);
      },
      isHidden: (projectId: string) => hiddenNow().some((entry) => entry.id === projectId),
    },
    configManager: { getEffectiveConfig: () => settings, load: () => settings },
    mcpServerHandle: world.noMcpServer ? null : { urlForProject: (projectId: string) => `http://mcp/${projectId}`, token: 'token' },
    terminalSubmit: {
      submitContent: async (sessionId: string, message: string) => { log.push(['paste', sessionId, message]); },
    },
    sessionManager: Object.assign(new EventEmitter(), {
      listSessions: () => sessions,
      getSession: (sessionId: string) => sessions.find((entry) => entry.id === sessionId),
      getSessionAgentName: (sessionId: string) => agentNames[sessionId],
      getSessionCliTarget: () => null,
      getReportedTranscriptPath: (sessionId: string) => world.transcripts?.[sessionId] ?? null,
      getRawScrollback: async (sessionId: string) => `output of ${sessionId}`,
      getUsageCache: () => {
        log.push(['usage']);
        return {};
      },
      getShell: async () => {
        at('shell');
        fails('shell');
        return 'sh';
      },
      spawn: async ({ agentParser, ...input }: Values & { agentParser: unknown }) => {
        log.push(['spawn', input]);
        at('spawn');
        fails('spawn');
        const { id: sessionId, taskId, projectId, workflowId, cwd, shell, agentSessionId, resuming, accountId } = input as unknown as Session;
        const started = liveSession(sessionId, taskId, { projectId, workflowId, cwd, shell, resuming, agentSessionId, accountId: accountId ?? undefined, transient: true, startedAt: new Date().toISOString() });
        sessions.push(started);
        agentNames[sessionId] = String(input.agentName);
        return started;
      },
      suspend: async (sessionId: string) => {
        log.push(['suspend', sessionId]);
        at('suspend');
        fails('suspend');
        const suspended = sessions.find((entry) => entry.id === sessionId);
        if (suspended) suspended.status = 'suspended';
      },
      kill: (sessionId: string) => log.push(['kill', sessionId]),
      awaitExit: async (sessionId: string) => { log.push(['await-exit', sessionId]); },
      remove: (sessionId: string) => {
        log.push(['remove', sessionId]);
        sessions.splice(sessions.findIndex((entry) => entry.id === sessionId), 1);
      },
      markIdleAuthoritative: (sessionId: string) => {
        log.push(['mark-idle', sessionId]);
        activity[sessionId] = 'idle';
      },
      awaitAgentLaunched: async () => true,
      awaitInputReady: async () => true,
      getActivityCache: () => activity,
      currentWorkSerial: (sessionId: string) => turns.workSerials?.[sessionId],
      ...sessionFacts(() => app),
      ...slotFacts(() => app),
      findLiveSessionByTaskId: (taskId: string) => sessions.find((entry) => entry.taskId === taskId && ['running', 'queued'].includes(entry.status)),
      hasLiveOrStartingSession: (taskId: string) => (world.starting ?? []).includes(taskId),
      automatedKeysBlocker: (sessionId: string) => ((world.blockedKeys ?? []).includes(sessionId) ? 'permission-prompt' : null),
    }),
    terminalSubmitScheduler: { hasPending: (taskId: string) => (world.pending?.submit ?? []).includes(taskId) },
    boardEvents: {
      emitBoardChanged: (event: unknown) => {
        log.push(['board', event]);
        if (world.boardListenerFails) throw new Error('A listener failed.');
      },
    },
    boardConfigManager: { getBoardProfiles: () => world.profiles ?? [], getDefaultBaseBranchForPath: () => config.baseBranch ?? null },
    mainWindow: window,
    mobileBridgeService: { notifyWorkflowComplete: (event: unknown) => log.push(['phone', event]), notifyWorkflowTask: notices.phone },
    desktopNotifier: { notifyWorkflowTask: notices.desktop },
  } as unknown as IpcContext;
  const found = <Item>(item: Item | null | undefined, what: string): Item => {
    if (!item) throw new Error(`The recording has no ${what}.`);
    return item;
  };
  agentRegistry.get = (name) => adapterOf(name, world, log, at, turns) as never;
  agentRegistry.getOrThrow = (name) => agentRegistry.get(name) as never;
  agentRegistry.has = (name) => agentRegistry.list().includes(name);
  agentRegistry.list = () => Object.keys(AGENTS).filter((name) => !world.agents?.[name]?.gone);
  retrievalClient.call = (async (method: string, request: unknown) => {
    log.push(['retrieval', method, request]);
    fails('index');
  }) as never;
  setAccountService({
    resolveForSpawn: async (agent: string, override: unknown, conversation: unknown, resume: unknown) => {
      log.push(['account', agent, override, conversation, resume]);
      const account = world.accounts?.[agent];
      return account ? { agent, ...account, id: override ?? account.id } : null;
    },
  } as never);
  setRemoteLaunchResolver({
    resolve: async ({ projectPath, cwd, adapter }) => {
      const found = listed.find((entry) => entry.path === projectPath);
      if (!found?.remote) return null;
      if (world.hostFails) throw new Failure(world.hostFails);
      log.push(['host', projectPath, cwd, adapter.name]);
      const { hostId, path: host } = found.remote;
      const place = { kind: 'ssh', hostId, home: '/home/dev', shellName: 'bash', localHome: '/mirror', roots: [{ local: found.path, host }], linuxCliPath: adapter.name };
      return { place, remote: { hostId, cwd: host, shellName: 'bash' } } as never;
    },
    resolveShell: async () => null,
  });
  const app: App = {
    context,
    log,
    db,
    sessions,
    activity,
    turns,
    controller: new AbortController(),
    at,
    fails,
    set: ({ activity: states = {}, status = {}, ...changes }) => {
      Object.assign(turns, changes);
      Object.assign(activity, states);
      for (const entry of sessions) entry.status = (status[entry.id] ?? entry.status) as Session['status'];
    },
    emit: (event, ...values) => { (context.sessionManager as unknown as EventEmitter).emit(event, ...values); },
    task: (projectId, taskId) => found(new TaskRepository(db(projectId)).getById(taskId), `task ${taskId}`),
    columns: (projectId) => homeColumns(db(projectId)),
    session: (sessionId) => found(sessions.find((entry) => entry.id === sessionId), `session ${sessionId}`),
  };
  const withoutFolder = new Set((world.projects ?? []).filter((entry) => entry.noFolder).map((entry) => entry.id));
  for (const entry of [...listed, ...hidden]) if (!withoutFolder.has(entry.id)) fs.mkdirSync(entry.path, { recursive: true });
  for (const folder of world.folders ?? []) fs.mkdirSync(folder, { recursive: true });
  return app;
}

/** What `workflow-agent.ts` keeps between calls. */
const AGENT_STATE = ['opening', 'openingProjects', 'userPaused', 'resumedSessions', 'grantedDirectories', 'pendingAccess', 'lastGrid', 'lastReplyAt', 'agentActivity', 'startedOverSessions'];

/** The columns of the home board. The name of this read changed when a project could have more boards. */
function homeColumns(db: Database.Database): Swimlane[] {
  const columns = new SwimlaneRepository(db) as unknown as Partial<Record<'list' | 'listHome', () => Swimlane[]>>;
  return (columns.listHome ?? columns.list)!.call(columns);
}

function prepare(world: World, app: App): void {
  projectDbs.clear();
  unopened.clear();
  for (const { id: projectId, at } of world.projects ?? [{ id: 'a' }]) {
    if (at === 'gone') continue;
    const db = new Database(':memory:');
    db.pragma('foreign_keys = ON');
    namingTheHomeBoard(() => runProjectMigrations(db));
    for (const statement of world.rows?.[projectId] ?? []) db.exec(statement);
    if (at === 'unopened') unopened.set(projectId, db);
    else projectDbs.set(projectId, at === 'closed' ? closedDatabase : at === 'shut' ? shutDatabase : db);
  }
  const { pending = {} } = world;
  for (const entries of [groupControllers, followUps, messageDeliveryControllers, inFlightSpawnProgress]) entries.clear();
  for (const taskId of pending.turnEnd ?? []) groupControllers.set(taskId, new AbortController());
  for (const taskId of pending.followUp ?? []) followUps.set(taskId, {} as never);
  for (const taskId of pending.message ?? []) messageDeliveryControllers.set(taskId, new Set([new AbortController()]));
  for (const taskId of pending.spawn ?? []) inFlightSpawnProgress.set(taskId, { label: 'Starting', updatedAt: Date.parse(NOW), owner: null });
  mainListeners.clear();
  setWorkflowChangedWindow(null);
  setWorkflowChangedWindow(() => app.context.mainWindow);
  setWorkflowRuntimeContext(world.notReady ? null : app.context);
  setWorkflowWake((workflowId) => app.log.push(['wake', workflowId ?? null]));
  setWorkflowCatchUp((resumed) => app.log.push(['catch-up', resumed]));
  const note = (reporter: object) => Object.assign(reporter, { report: (error: unknown, options: { tags: { stage: string } }) => app.log.push(['report', options.tags.stage, textOf(error)]) });
  note(workflowEngineReporter);
  note(dbReporter);
  for (const name of AGENT_STATE) (agentState as unknown as Record<string, { clear(): void }>)[name].clear();
  agentListCaches.clear();
  prepareTurns(app);
}

const openTables = () => new Map([...projectDbs, ...unopened].filter(([, db]) => db !== closedDatabase && db !== shutDatabase).map(([projectId, db]) => [projectId, tables(db)]));
const realImmediate = setImmediate;
/** Lets every promise that can settle do so. */
const settle = async () => {
  for (let turn = 0; turn < 12; turn += 1) await new Promise((resolve) => { realImmediate(resolve); });
};

function runner(methods: Methods) {
  return async (asked: World, calls: Call[]) => {
    // A world changes as it goes, and its input is what the recording keeps.
    const world = structuredClone(asked);
    mock.timers.reset();
    mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: Date.parse(NOW) });
    const log: unknown[] = [];
    const app = appOf(world, log, methods);
    prepare(world, app);
    let before = openTables();
    const recorded: unknown[] = [];
    for (const [method, ...values] of calls) {
      log.length = 0;
      const entry: Values = {};
      if (method === 'sql') {
        for (const statement of values.slice(1)) app.db(String(values[0])).exec(String(statement));
        before = openTables();
        continue;
      }
      if (method === 'set') {
        app.set(values[0] as Turns);
        continue;
      }
      try {
        if (method === 'tick') mock.timers.tick(Number(values[0]));
        else {
          const answer = await methods[method](app, ...(values as never[]));
          if (answer !== undefined && answer !== null) entry.answer = answer;
        }
      } catch (error) {
        const isOurs = !(error instanceof Error) || (error instanceof TypeError && error.message !== CLOSED) || error instanceof ReferenceError || /^The recording/.test(error.message);
        if (isOurs) throw error;
        entry.threw = [nameOf(error), textOf(error)];
      }
      await settle();
      if (log.length > 0) entry.events = [...log];
      const after = openTables();
      for (const [projectId, was] of after) {
        const changed = changes(before.get(projectId) ?? new Map(), was);
        if (Object.keys(changed).length > 0) entry.changed = { ...(entry.changed as Values), [projectId]: changed };
      }
      before = after;
      recorded.push(sorted(JSON.parse(JSON.stringify(sorted(entry)))));
    }
    // A timer that outlives the clock it was made on would break the next list.
    setWorkflowChangedWindow(null);
    endTurns();
    endEngine();
    if (app.missing) throw new Error(app.missing + JSON.stringify(calls));
    projectDbs.clear();
    return recorded;
  };
}

/** A recording of lists of calls, each in a world of its own. */
export const scenarios = (methods: Methods, inputs: Array<[World, Call[]]>) => ({ call: runner(methods), inputs, now: NOW, files: {} });
