// Runs a list of calls on the original with a made-up app around it: real tables in memory, and a list of what the
// calls asked of everything else. `src/tests/app.rs` has the same for the port.
import { mock } from 'node:test';
import Database from 'better-sqlite3';
import { agentRegistry } from '../../../../src/main/agent/agent-registry';
import { followUps, groupControllers, messageDeliveryControllers } from '../../../../src/main/automations/turn-end/turn-end-passes';
import { projectDbs } from '../../../../src/main/db/database';
import { dbReporter } from '../../../../src/main/db/db-report';
import { runProjectMigrations } from '../../../../src/main/db/migrations';
import { SwimlaneRepository } from '../../../../src/main/db/repositories/swimlane-repository';
import { TaskRepository } from '../../../../src/main/db/repositories/task-repository';
import type { IpcContext } from '../../../../src/main/ipc/ipc-context';
import { inFlightSpawnProgress } from '../../../../src/main/transition-engine/spawn-progress';
import { setWorkflowCatchUp } from '../../../../src/main/workflows/workflow-catch-up';
import { mainListeners, setWorkflowChangedWindow } from '../../../../src/main/workflows/workflow-changed';
import { workflowEngineReporter } from '../../../../src/main/workflows/workflow-report';
import { setWorkflowRuntimeContext } from '../../../../src/main/workflows/workflow-runtime';
import { setWorkflowWake } from '../../../../src/main/workflows/workflow-wake';
import type { BoardProfile, Project, Session, Swimlane, Task } from '../../../../src/shared/types';

export const NOW = '2026-12-23T09:08:07.654Z';

/** The id of the nth row. Each project in turn starts with seven columns: the first has 1 to 7, the second 8 to 14. */
export const id = (count: number) => `00000000-0000-4000-8000-${String(count).padStart(12, '0')}`;
export const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTING, MERGE, DONE] = [1, 2, 3, 4, 5, 6, 7].map(id);
export const [B_TO_DO, B_PLANNING, B_EXECUTING, , , , B_DONE] = [8, 9, 10, 11, 12, 13, 14].map(id);

type Values = Record<string, unknown>;

/** What is about to reach the agents of these tasks. */
interface Pending { turnEnd?: string[]; followUp?: string[]; message?: string[]; submit?: string[]; spawn?: string[] }

export interface World {
  /** `at` is where the project's database is: closed, gone, or open when it is left out. */
  projects?: Array<{ id: string; at?: 'closed' | 'gone'; hidden?: boolean }>;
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
}

/** A method and its arguments. `sql` and `tick` prepare what follows, and record only what they caused. */
export type Call = [method: string, ...values: unknown[]];

export interface App {
  context: IpcContext;
  log: unknown[];
  db(projectId: string): Database.Database;
  task(projectId: string, taskId: string): Task;
  columns(projectId: string): Swimlane[];
  session(sessionId: string): Session;
}
export type Methods = Record<string, (app: App, ...values: never[]) => unknown>;

const AGENTS: Record<string, unknown> = {
  planner: { displayName: 'Planner', supportsPlanAutoApproval: true },
  writer: { displayName: 'Writer', supportsPlanAutoApproval: false },
};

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
    return [name, new Map(rows.map(({ row_number, ...columns }) => [row_number, columns]))];
  }));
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
const REFUSALS = ['WorkflowRequestError', 'RefusalError', 'StaleWorkflowRevisionError', 'SqliteError'];
const nameOf = (error: Error) => (REFUSALS.includes(error.name) ? error.name : 'Error');

/** A closed database fails with an error that is not SQLite's, whatever is asked of it. */
const closedDatabase = new Proxy({}, { get: () => { throw new Error(CLOSED); } }) as Database.Database;

function appOf(world: World, log: unknown[]): App {
  const projects = world.projects ?? [{ id: 'a' }];
  const listed = projects.filter(({ id: projectId, hidden }) => !hidden && !(world.unlisted ?? []).includes(projectId)).map((entry) => project(entry.id));
  const hidden = projects.filter((entry) => entry.hidden).map((entry) => project(entry.id));
  const sessions = world.sessions ?? [];
  const db = (projectId: string) => {
    const open = projectDbs.get(projectId);
    if (!open) throw new Error(`No database for ${projectId}`);
    return open;
  };
  const window = { isDestroyed: () => false, webContents: { send: (channel: string, ...values: unknown[]) => log.push(['window', channel, ...values]) } };
  const context = {
    projectRepo: {
      list: () => listed,
      listHidden: () => hidden,
      getById: (projectId: string) => listed.find((entry) => entry.id === projectId),
      isHidden: (projectId: string) => hidden.some((entry) => entry.id === projectId),
    },
    sessionManager: {
      listSessions: () => sessions,
      getActivityCache: () => world.activity ?? {},
      currentWorkSerial: (sessionId: string) => world.workSerials?.[sessionId],
      findLiveSessionByTaskId: (taskId: string) => sessions.find((entry) => entry.taskId === taskId && ['running', 'queued'].includes(entry.status)),
      hasLiveOrStartingSession: (taskId: string) => (world.starting ?? []).includes(taskId),
      automatedKeysBlocker: (sessionId: string) => ((world.blockedKeys ?? []).includes(sessionId) ? 'permission-prompt' : null),
    },
    terminalSubmitScheduler: { hasPending: (taskId: string) => (world.pending?.submit ?? []).includes(taskId) },
    boardEvents: {
      emitBoardChanged: (event: unknown) => {
        log.push(['board', event]);
        if (world.boardListenerFails) throw new Error('A listener failed.');
      },
    },
    boardConfigManager: { getBoardProfiles: () => world.profiles ?? [] },
    mainWindow: window,
    mobileBridgeService: { notifyWorkflowComplete: (event: unknown) => log.push(['phone', event]) },
  } as unknown as IpcContext;
  const found = <Item>(item: Item | null | undefined, what: string): Item => {
    if (!item) throw new Error(`The recording has no ${what}.`);
    return item;
  };
  return {
    context,
    log,
    db,
    task: (projectId, taskId) => found(new TaskRepository(db(projectId)).getById(taskId), `task ${taskId}`),
    columns: (projectId) => new SwimlaneRepository(db(projectId)).list(),
    session: (sessionId) => found(sessions.find((entry) => entry.id === sessionId), `session ${sessionId}`),
  };
}

function prepare(world: World, app: App): void {
  projectDbs.clear();
  for (const { id: projectId, at } of world.projects ?? [{ id: 'a' }]) {
    if (at === 'gone') continue;
    const db = new Database(':memory:');
    db.pragma('foreign_keys = ON');
    runProjectMigrations(db);
    for (const statement of world.rows?.[projectId] ?? []) db.exec(statement);
    projectDbs.set(projectId, at === 'closed' ? closedDatabase : db);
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
  agentRegistry.get = (name) => AGENTS[name] as never;
}

const openTables = () => new Map([...projectDbs].filter(([, db]) => db !== closedDatabase).map(([projectId, db]) => [projectId, tables(db)]));
const realImmediate = setImmediate;
/** Lets every promise that can settle do so. */
const settle = async () => {
  for (let turn = 0; turn < 5; turn += 1) await new Promise((resolve) => { realImmediate(resolve); });
};

function runner(methods: Methods) {
  return async (world: World, calls: Call[]) => {
    mock.timers.reset();
    mock.timers.enable({ apis: ['Date', 'setTimeout', 'setInterval'], now: Date.parse(NOW) });
    const log: unknown[] = [];
    const app = appOf(world, log);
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
      try {
        if (method === 'tick') mock.timers.tick(Number(values[0]));
        else {
          const answer = await methods[method](app, ...(values as never[]));
          if (answer !== undefined && answer !== null) entry.answer = answer;
        }
      } catch (error) {
        const isOurs = !(error instanceof Error) || error instanceof TypeError || error instanceof ReferenceError || /^The recording/.test(error.message);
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
    projectDbs.clear();
    return recorded;
  };
}

/** A recording of lists of calls, each in a world of its own. */
export const scenarios = (methods: Methods, inputs: Array<[World, Call[]]>) => ({ call: runner(methods), inputs, now: NOW, files: {} });
