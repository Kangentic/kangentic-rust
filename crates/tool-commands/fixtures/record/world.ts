// Runs a list of commands of the original with a made-up app around it: real tables in memory, and a list of what the
// commands asked of everything else. `src/tests/world.rs` has the same for the port.
import Database from 'better-sqlite3';
import { commandHandlers } from '../../../../src/main/agent/commands';
import type { CommandContext, CommandResponse, TaskKnowledgeRead, TaskRunningWork } from '../../../../src/main/agent/commands/types';
import { projectDbs } from '../../../../src/main/db/database';
import { runProjectMigrations } from '../../../../src/main/db/migrations';
import { RefusalError } from '../../../../src/shared/error-reporting/refusal';
import type { OwnerApproval } from '../../../../src/main/running-work-approval/owner-approval';
import { setTaskAccountSwitcher, type TaskAccountSwitchResult } from '../../../../src/main/accounts/account-task-switch';
import { setBoardPriorityLevelLookup } from '../../../../src/main/config/board-config/priority-levels';
import { agentPathsForProject } from '../../../../src/main/remote/host-paths';
import { PortForwardPlan, setPortForwardPlan } from '../../../../src/main/remote/port-forward-plan';
import type { PortForwardStatus } from '../../../../src/main/remote/protocol/messages';
import { applyBoardPromptChange, normalizeBoardPromptEntries, type BoardPromptFiles } from '../../../../src/shared/board/board-prompts';
import { englishText } from '../../../../src/shared/i18n/english';
import type { RunGroup } from '../../../../src/shared/sessions/column-run-order';
import type { AutomationRunAgainResult, BoardProfile, ProjectRemote, Swimlane, Task } from '../../../../src/shared/types';

export const NOW = '2026-12-24T09:08:07.654Z';
export const id = (number: number) => `00000000-0000-4000-8000-${String(number).padStart(12, '0')}`;
export const [TO_DO, PLANNING, EXECUTING, CODE_REVIEW, TESTING, MERGE, DONE] = [1, 2, 3, 4, 5, 6, 7].map(id);
export const [B_TO_DO, , B_EXECUTING, , , , B_DONE] = [8, 9, 10, 11, 12, 13, 14].map(id);

export type Values = Record<string, unknown>;

/** Everything a step can change, too. */
export interface World {
  /** SQL that fills the tables of a project, `a` or `b`. */
  rows?: { a?: string[]; b?: string[] };
  priorities?: Array<{ label: string; color: string }>;
  labelColors?: Record<string, string>;
  /** What the agent of a task does. None unless given. */
  states?: Record<string, 'running' | 'starting' | 'queued' | 'suspended' | 'none'>;
  groups?: Record<string, RunGroup>;
  work?: Record<string, TaskRunningWork>;
  approval?: OwnerApproval;
  knowledge?: { indexOn: false } | { indexOn: true; summariesOn: boolean; byTask: Record<string, unknown> };
  /** The folder of project a. `/a` unless given. */
  path?: string;
  remote?: ProjectRemote;
  gitlab?: string[];
  profiles?: BoardProfile[];
  prompts?: { team: unknown; local: unknown };
  /** Why a board's file cannot be written. */
  fileRefusal?: string;
  /** Why a changed column is not in the board's file. */
  notSaved?: string;
  /** What running an automation again gives. */
  run?: AutomationRunAgainResult;
  account?: TaskAccountSwitchResult;
  ports?: { range?: { rangeStart?: number; rangeEnd?: number }; leases?: Lease[]; busy?: number[] };
  /** The host of the project, when it can be reached. A text is why its ports cannot be read. */
  host?: { listening: number[] | string; forwards?: PortForwardStatus[] | string } | null;
  caller?: { callerTaskId?: string | null; callerSessionId?: string | null; callerKind?: 'agent' };
}

export interface Lease { port: number; projectId: string; taskId: string }

/** What the files in `stand-ins` answer from. */
declare global { var recordedWorld: World; }

/** A command with its arguments and what changes in the world before it. Or `sql`, with statements for project a. */
export type Step = [command: string, params?: Values, changes?: World] | ['sql', ...string[]];

const literal = (value: unknown) => (value === null ? 'NULL' : typeof value === 'number' ? String(value) : `'${String(value).replaceAll("'", "''")}'`);
export const row = (table: string, values: Values) =>
  `INSERT INTO ${table} (${Object.keys(values).join(', ')}) VALUES (${Object.values(values).map(literal).join(', ')})`;
export const task = (taskId: string, number: number, values: Values = {}) =>
  row('tasks', { id: taskId, title: `Task ${taskId}`, display_id: number, swimlane_id: TO_DO, position: number, created_at: 't', updated_at: 't', ...values });
export const session = (sessionId: string, taskId: string, values: Values = {}) =>
  row('sessions', { id: sessionId, task_id: taskId, session_type: 'claude_agent', command: 'claude', cwd: '/a', started_at: 't', ...values });
export const issueLink = (taskId: string, position: number, values: Values) =>
  row('task_issue_links', { id: `${taskId}-${position}`, task_id: taskId, tracker: 'github', issue_id: String(position), repository: 'a/b', position, created_at: 't', ...values });
export const automation = (automationId: string, columnId: string, values: Values = {}) =>
  row('column_automations', { id: automationId, swimlane_id: columnId, name: `Row ${automationId}`, type: 'move_to_column', trigger: 'turn_end', position: 0, config_json: '{"targetColumn":"Next"}', created_at: 't', updated_at: 't', ...values });

/** An automation's settings go by name, so the order of their members shows nowhere. */
const inNameOrder = (json: unknown) => JSON.stringify(Object.fromEntries(Object.entries(JSON.parse(String(json)) as Values).sort(([left], [right]) => (left < right ? -1 : 1))));

type Tables = Map<string, Map<number, Values>>;
function tables(db: Database.Database): Tables {
  const names = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'memory_chunks_fts%' ORDER BY name").all() as Array<{ name: string }>;
  return new Map(names.map(({ name }) => {
    const rows = db.prepare(`SELECT rowid AS row_number, * FROM "${name}"`).all() as Array<Values & { row_number: number }>;
    return [name, new Map(rows.map(({ row_number, ...columns }) => [row_number, name === 'column_automations' ? { ...columns, config_json: inNameOrder(columns.config_json) } : columns]))];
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

export const seen = (shown: Task) => [shown.id, shown.title, shown.swimlane_id, shown.updated_at];
export const seenColumn = (column: Swimlane) => [column.id, column.name];

/** What a group of commands adds to the context. */
export type Extend = (world: World, log: (...entry: unknown[]) => void) => Partial<CommandContext>;

const promptFiles = (world: World): BoardPromptFiles => ({ team: normalizeBoardPromptEntries(world.prompts?.team), local: normalizeBoardPromptEntries(world.prompts?.local) });

function contextOf(world: World, note: (...entry: unknown[]) => void, extend: Extend[], projectId: 'a' | 'b'): CommandContext {
  const failsWithout = <Value>(value: Value | undefined, what: string): Value => {
    if (value === undefined) throw new Error(`No ${what}.`);
    return value;
  };
  return {
    projectId,
    getProjectDb: () => failsWithout(projectDbs.get(projectId), 'database'),
    getProjectPath: () => (projectId === 'a' ? world.path : undefined) ?? `/${projectId}`,
    agentPaths: () => agentPathsForProject({ path: world.path ?? '/a', remote: world.remote }),
    hostAccess: () => {
      const { host } = world;
      if (!host) return null;
      return { listeningPorts: async () => {
        note('listening-ports');
        if (typeof host.listening === 'string') throw new Error(host.listening);
        return host.listening;
      } };
    },
    getDevServerPortRange: () => world.ports?.range ?? {},
    getBoardProfiles: () => structuredClone(world.profiles ?? []),
    setBoardProfiles: (profiles) => {
      if (world.fileRefusal) throw new RefusalError(world.fileRefusal);
      note('profiles', profiles);
      world.profiles = structuredClone(profiles).map((profile) => ({ ...profile, id: profile.id || crypto.randomUUID() }));
    },
    getBoardPromptFiles: () => promptFiles(world),
    applyBoardPromptChange: (change) => {
      note('prompt', change);
      const result = applyBoardPromptChange(promptFiles(world), change, englishText);
      if (result.ok && world.fileRefusal) throw new RefusalError(world.fileRefusal);
      if (result.ok) world.prompts = structuredClone(result.files);
      return result;
    },
    getBacklogDisplayConfig: () => ({ priorities: world.priorities ?? [], labelColors: world.labelColors ?? {} }),
    onSwimlaneUpdated: (column, previous) => {
      note('column-updated', column, previous ? seenColumn(previous) : null);
      return world.notSaved ?? null;
    },
    onSwimlaneDeleted: (column) => {
      note('column-deleted', seenColumn(column));
      return world.notSaved ?? null;
    },
    onRunAutomation: async (automationId, taskId) => {
      note('run-automation', automationId, taskId);
      return failsWithout(world.run, 'run');
    },
    readTaskAgentState: (of) => world.states?.[of.id] ?? 'none',
    readRunGroups: () => (taskId: string) => world.groups?.[taskId] ?? 'parked',
    readTaskRunningWork: async (of, owner) => {
      note('running-work', of.id, owner);
      return failsWithout(world.work?.[of.id], 'running work');
    },
    resolveOwnerApproval: async (sessionId, tasks) => {
      note('approval', sessionId, tasks);
      return failsWithout(world.approval, 'approval');
    },
    readTaskKnowledge: async (taskIds) => {
      note('knowledge', taskIds);
      const known = world.knowledge ?? { indexOn: true, summariesOn: true, byTask: {} };
      return (known.indexOn ? { ...known, byTask: new Map(Object.entries(known.byTask)) } : known) as TaskKnowledgeRead;
    },
    ...world.caller,
    ...Object.assign({}, ...extend.map((more) => more(world, note))),
  } as CommandContext;
}

/** Each command writes the members of its answer in an order of its own. Nothing shows it: every caller reads them by name. */
const inOrder = ({ success, data, error, message, ...rest }: CommandResponse) => ({ success, data, error, message, ...rest });

const isOurs = (error: unknown) => !(error instanceof Error) || error instanceof TypeError || error instanceof ReferenceError;

function runner(extend: Extend[]) {
  return async (asked: World, steps: Step[]) => {
    // A world changes as it goes, and its input is what the recording keeps.
    const world = structuredClone(asked);
    globalThis.recordedWorld = world;
    let log: unknown[] = [];
    const note = (...entry: unknown[]) => { log.push(structuredClone(entry)); };
    setTaskAccountSwitcher(async (taskId, account) => {
      note('switch-account', taskId, account);
      return world.account ?? { ok: false, reason: 'unavailable', runnable: [], current: null };
    });
    setBoardPriorityLevelLookup(() => world.priorities);
    setPortForwardPlan(new PortForwardPlan({
      leases: () => world.ports?.leases ?? [],
      projects: () => [{ id: 'a', remote: world.remote }, { id: 'b' }],
      send: async (request) => {
        note('link', request);
        if (request.op !== 'listForwards') return undefined;
        if (typeof world.host?.forwards === 'string') throw new Error(world.host.forwards);
        return world.host?.forwards ?? [];
      },
      log: (line) => { note('log', line); },
    }));
    projectDbs.clear();
    for (const projectId of ['a', 'b'] as const) {
      const db = new Database(':memory:');
      runProjectMigrations(db);
      for (const statement of world.rows?.[projectId] ?? []) db.exec(statement);
      projectDbs.set(projectId, db);
    }
    const look = () => new Map([...projectDbs].map(([projectId, db]) => [projectId, tables(db)]));
    let before = look();
    const recorded: unknown[] = [];
    for (const step of steps) {
      if (step[0] === 'sql') {
        for (const statement of step.slice(1)) projectDbs.get('a')?.exec(String(statement));
        before = look();
        continue;
      }
      const [command, params = {}, changed = {}] = step as [string, Values?, World?];
      Object.assign(world, structuredClone(changed));
      log = [];
      const entry: Values = {};
      try {
        entry.answer = inOrder(await commandHandlers[command](structuredClone(params), contextOf(world, note, extend, 'a')));
      } catch (error) {
        if (isOurs(error)) throw error;
        entry.threw = (error as Error).message;
      }
      // What a command starts and does not wait for.
      for (let turn = 0; turn < 12; turn += 1) await new Promise((resolve) => { setImmediate(resolve); });
      if (log.length > 0) entry.asked = log;
      const after = look();
      for (const [projectId, was] of after) {
        const rows = changes(before.get(projectId) ?? new Map(), was);
        if (Object.keys(rows).length > 0) entry.changed = { ...(entry.changed as Values), [projectId]: rows };
      }
      before = after;
      recorded.push(JSON.parse(JSON.stringify(entry)));
    }
    projectDbs.clear();
    return recorded;
  };
}

/** A recording of lists of commands, each in a world of its own. */
export const scenarios = (inputs: Array<[World, Step[]]>, ...extend: Extend[]) => ({ call: runner(extend), inputs, now: NOW, files: {}, platform: 'win32' });
